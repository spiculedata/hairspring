#include "hs_faults.h"

#include <string.h>

#define MS 1000000ull
#define WINDOW_MIN (100u * MS)
#define WINDOW_MAX (600000u * MS)
#define LENGTH_MIN (1u * MS)
#define LENGTH_MAX (1024u * MS)
#define DELAY_MIN 1000u
#define DELAY_MAX 256000u
#define LOSS_MIN 10u
#define LOSS_MAX 500u
#define CLOCK_MIN 100u
#define CLOCK_MAX 3600000u
#define SERVICES 32u
#define NETWORKS 16u

static const char *const NAMES[] = {"kill", "restart", "pause", "cut", "delay", "loss", "clock", "partition"};
#define KINDS (sizeof(NAMES) / sizeof(NAMES[0]))

/* What is left to read of one line. */
typedef struct {
	const char *p;
	const char *end;
} cursor;

const char *hs_fault_name(hs_fault_kind kind)
{
	return (size_t)kind < KINDS ? NAMES[kind] : "?";
}

/* The next word: up to a space or the end of the line. An empty word, and a space with nothing after it, are wrong. */
static int word(cursor *c, const char **w, size_t *n)
{
	const char *p = c->p;

	while (p < c->end && *p != ' ')
		p++;
	*w = c->p;
	*n = (size_t)(p - c->p);
	if (*n == 0)
		return -1;
	c->p = p;
	if (p < c->end) {
		c->p = p + 1;
		if (c->p == c->end)
			return -1;
	}
	return 0;
}

static int is(const char *w, size_t n, const char *want)
{
	return n == strlen(want) && memcmp(w, want, n) == 0;
}

static int literal(cursor *c, const char *want)
{
	const char *w;
	size_t n;

	return word(c, &w, &n) == 0 && is(w, n, want) ? 0 : -1;
}

/* Digits only, no zero in front, no more than 64 bits. */
static int parse_number(const char *w, size_t n, uint64_t max, uint64_t *out)
{
	uint64_t v = 0;
	size_t i;

	if (n == 0 || (n > 1 && w[0] == '0'))
		return -1;
	for (i = 0; i < n; i++) {
		uint64_t d;

		if (w[i] < '0' || w[i] > '9')
			return -1;
		d = (uint64_t)(w[i] - '0');
		if (v > (UINT64_MAX - d) / 10u)
			return -1;
		v = v * 10u + d;
	}
	if (v > max)
		return -1;
	*out = v;
	return 0;
}

static int number(cursor *c, uint64_t max, uint64_t *out)
{
	const char *w;
	size_t n;

	return word(c, &w, &n) == 0 ? parse_number(w, n, max, out) : -1;
}

static int read_kind(cursor *c, hs_fault_kind *out)
{
	const char *w;
	size_t n;
	size_t i;

	if (word(c, &w, &n) != 0)
		return -1;
	for (i = 0; i < KINDS; i++) {
		if (is(w, n, NAMES[i])) {
			*out = (hs_fault_kind)i;
			return 0;
		}
	}
	return -1;
}

/* A number up to max where there has to be one, else `-`, which is -1. */
static int read_index(cursor *c, int is_there, uint64_t max, int *out)
{
	uint64_t v;

	if (!is_there) {
		*out = -1;
		return literal(c, "-");
	}
	if (number(c, max, &v) != 0)
		return -1;
	*out = (int)v;
	return 0;
}

/* The two groups: nobody in both, somebody in each, and the lowest service in the first. */
static int read_groups(cursor *c, uint32_t group[2])
{
	uint64_t a;
	uint64_t b;
	uint64_t all;

	if (number(c, UINT32_MAX, &a) != 0 || number(c, UINT32_MAX, &b) != 0 || a == 0 || b == 0 || (a & b) != 0)
		return -1;
	all = a | b;
	if ((a & (all & (~all + 1))) == 0)
		return -1;
	group[0] = (uint32_t)a;
	group[1] = (uint32_t)b;
	return 0;
}

/* Whom it is done to: two words. */
static int read_target(cursor *c, hs_fault *f)
{
	int on_link = f->kind == HS_CUT || f->kind == HS_DELAY || f->kind == HS_LOSS;

	f->service = -1;
	f->network = -1;
	f->group[0] = 0;
	f->group[1] = 0;
	if (f->kind == HS_PARTITION)
		return read_groups(c, f->group);
	return read_index(c, f->kind != HS_CLOCK, SERVICES - 1, &f->service) != 0 ? -1 : read_index(c, on_link, NETWORKS - 1, &f->network);
}

static int read_amount(cursor *c, int may_be_negative, int32_t *out)
{
	const char *w;
	size_t n;
	uint64_t v;
	int minus;

	if (word(c, &w, &n) != 0)
		return -1;
	minus = may_be_negative && w[0] == '-';
	if (parse_number(w + minus, n - (size_t)minus, INT32_MAX, &v) != 0)
		return -1;
	*out = minus ? -(int32_t)v : (int32_t)v;
	return 0;
}

static int in_range(const hs_fault *f, uint64_t window_ns)
{
	uint32_t size = (uint32_t)(f->amount < 0 ? -f->amount : f->amount); /* only a clock's can be below 0 */

	if (f->kind == HS_KILL ? f->length_ns != 0 : f->length_ns < LENGTH_MIN || f->length_ns > LENGTH_MAX)
		return 0;
	if (f->start_ns > window_ns || f->length_ns > window_ns - f->start_ns)
		return 0;
	if (f->kind == HS_DELAY)
		return size >= DELAY_MIN && size <= DELAY_MAX && f->seed == 0;
	if (f->kind == HS_LOSS)
		return size >= LOSS_MIN && size <= LOSS_MAX;
	if (f->kind == HS_CLOCK)
		return size >= CLOCK_MIN && size <= CLOCK_MAX && f->seed == 0;
	return f->amount == 0 && f->seed == 0;
}

/* The rest of a line after `fault`. */
static int read_fault(cursor *c, uint64_t window_ns, hs_fault *f)
{
	uint64_t nr;

	if (number(c, HS_FAULT_NUMBER_MAX, &nr) != 0 || nr == 0 || read_kind(c, &f->kind) != 0)
		return -1;
	if (read_target(c, f) != 0 || number(c, UINT64_MAX, &f->start_ns) != 0 || number(c, UINT64_MAX, &f->length_ns) != 0 ||
	    read_amount(c, f->kind == HS_CLOCK, &f->amount) != 0 || number(c, UINT64_MAX, &f->seed) != 0 || c->p != c->end)
		return -1;
	f->number = (int)nr;
	return in_range(f, window_ns) ? 0 : -1;
}

/* a starts before b is over (a kill is never over). */
static int starts_in(const hs_fault *a, const hs_fault *b)
{
	return b->kind == HS_KILL || a->start_ns <= b->start_ns + b->length_ns;
}

/* Both would touch the same target at the same time, or both are kills. Two partitions are on the same one whatever their groups. */
static int clash(const hs_fault *a, const hs_fault *b)
{
	int kills = (a->kind == HS_KILL) + (b->kind == HS_KILL);

	if (kills == 2)
		return 1;
	if ((a->kind == HS_PARTITION) != (b->kind == HS_PARTITION))
		return 0;
	if (a->service != b->service || (a->network != b->network && kills == 0))
		return 0;
	return starts_in(a, b) && starts_in(b, a);
}

static int clashes_with_any(const hs_faults *s, const hs_fault *f)
{
	size_t i;

	for (i = 0; i < s->n; i++)
		if (clash(&s->f[i], f))
			return 1;
	return 0;
}

static int read_run(cursor *c, hs_faults *out)
{
	const char *w;
	size_t n;

	if (literal(c, "run") != 0 || number(c, WINDOW_MAX, &out->window_ns) != 0 || out->window_ns < WINDOW_MIN ||
	    word(c, &w, &n) != 0 || c->p != c->end)
		return -1;
	out->asked = is(w, n, "asked");
	return out->asked || is(w, n, "test") ? 0 : -1;
}

/* One line after the first two. 0 to go on, 1 when it was the right last line, -1 when it is wrong. */
static int read_line(cursor *c, hs_faults *out)
{
	const char *w;
	size_t n;
	hs_fault f;
	uint64_t count;

	if (word(c, &w, &n) != 0)
		return -1;
	if (is(w, n, "end"))
		return number(c, HS_FAULTS_MAX, &count) == 0 && count == out->n && c->p == c->end ? 1 : -1;
	if (!is(w, n, "fault") || out->n == HS_FAULTS_MAX || read_fault(c, out->window_ns, &f) != 0)
		return -1;
	if (out->n > 0 && (out->f[out->n - 1].number >= f.number || out->f[out->n - 1].start_ns > f.start_ns))
		return -1;
	if (clashes_with_any(out, &f))
		return -1;
	out->f[out->n++] = f;
	return 0;
}

int hs_faults_read(const char *text, size_t len, hs_faults *out)
{
	const char *end = text + len;
	int line = 1;

	memset(out, 0, sizeof(*out));
	if (len > HS_FAULTS_FIELD)
		return 1;
	for (;; line++) {
		cursor c;
		const char *nl = len > 0 ? memchr(text, '\n', len) : NULL;
		int rc;

		if (nl == NULL)
			return line;
		c.p = text;
		c.end = nl;
		if (line == 1)
			rc = is(text, (size_t)(nl - text), "hs-faults 1") ? 0 : -1;
		else
			rc = line == 2 ? read_run(&c, out) : read_line(&c, out);
		if (rc < 0)
			return line;
		text = nl + 1;
		len = (size_t)(end - text);
		if (rc == 1)
			break;
	}
	for (; text < end; text++)
		if (*text != ' ')
			return line + 1;
	return 0;
}

int hs_faults_branch(const hs_faults *old, int begun, uint64_t at_ns, const hs_faults *next, hs_faults *out)
{
	size_t i;
	int last = 0;

	if (old->window_ns != next->window_ns || old->asked != next->asked)
		return -1;
	*out = *old;
	out->n = 0;
	for (i = 0; begun && i < old->n && old->f[i].start_ns <= at_ns; i++) {
		out->f[out->n++] = old->f[i];
		last = old->f[i].number;
	}
	for (i = 0; i < next->n && out->n < HS_FAULTS_MAX; i++) {
		hs_fault f = next->f[i];

		if (begun && f.start_ns <= at_ns)
			continue;
		f.number += last;
		if (f.number <= HS_FAULT_NUMBER_MAX && !clashes_with_any(out, &f))
			out->f[out->n++] = f;
	}
	return 0;
}
