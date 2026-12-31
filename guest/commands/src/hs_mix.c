#include "hs_mix.h"

#include <string.h>

#define GOLDEN 0x9E3779B97F4A7C15ull
#define FNV_START 0xCBF29CE484222325ull
#define FNV_PRIME 0x100000001B3ull
#define SERIAL_ONE_IN 6u
#define NARROW_ONE_IN 4u /* rounds with fewer lanes than there may be */
#define PAUSE_MAX_MS 128u
#define ANYTIME_MAX_MS 1024u

static const char *const KIND[HS_KINDS] = {"first", "parallel", "serial", "anytime", "eventually", "finally"};

static uint64_t mixed(uint64_t z)
{
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return z ^ (z >> 31);
}

void hs_stream_open(hs_stream *s, uint64_t seed, const char *name, uint64_t number)
{
	uint64_t h = FNV_START;

	for (; *name != '\0'; name++)
		h = (h ^ (unsigned char)*name) * FNV_PRIME;
	s->state = mixed(mixed(mixed(seed + GOLDEN) ^ h) + GOLDEN * (number + 1));
}

uint64_t hs_stream_next(hs_stream *s)
{
	s->state += GOLDEN;
	return mixed(s->state);
}

uint64_t hs_stream_below(hs_stream *s, uint64_t n)
{
	uint64_t unfair, v;

	if (n == 0)
		return 0;
	unfair = (0 - n) % n; /* 2^64 mod n: that many values are drawn again */
	do
		v = hs_stream_next(s);
	while (v < unfair);
	return v % n;
}

uint32_t hs_stream_pause_ms(hs_stream *s, uint32_t max_ms)
{
	uint32_t top = 1;

	if (max_ms == 0 || hs_stream_below(s, 2) == 0)
		return 0;
	/* First how large, in doublings, then a value of that size. */
	while (top < max_ms && hs_stream_below(s, 8) != 0)
		top *= 2;
	if (top > max_ms)
		top = max_ms;
	return 1 + (uint32_t)hs_stream_below(s, top);
}

const char *hs_kind_name(hs_kind k)
{
	return k < HS_KINDS ? KIND[k] : "?";
}

int hs_kind_of(const char *word, size_t len)
{
	for (int k = 0; k < HS_KINDS; k++)
		if (strlen(KIND[k]) == len && memcmp(KIND[k], word, len) == 0)
			return k;
	return -1;
}

int hs_kind_of_file(const char *file)
{
	const char *line = strchr(file, '_');

	return line == NULL || line[1] == '\0' ? -1 : hs_kind_of(file, (size_t)(line - file));
}

/* The places of the commands of a kind that this seed uses. */
static size_t places(const hs_mix *m, hs_kind kind, int *out)
{
	size_t n = 0;

	for (size_t i = 0; i < m->count; i++)
		if (m->commands[i].kind == kind && m->in_use[i])
			out[n++] = (int)i;
	return n;
}

/* Each seed leaves some commands out, half of them on average: a mix of all of them, every time, hides what only a few do together.
 * At least one of each kind stays. */
static void leave_some_out(hs_mix *m, hs_kind kind, hs_stream *s)
{
	int all[HS_MAX_COMMANDS];
	size_t n = places(m, kind, all);
	size_t kept = n > 0 ? (size_t)hs_stream_below(s, n) : 0;

	for (size_t i = 0; i < n; i++)
		if (hs_stream_below(s, 2) == 0 && i != kept)
			m->in_use[all[i]] = 0;
}

static int pick_end(const hs_mix *m, hs_stream *s)
{
	int ev[HS_MAX_COMMANDS], fin[HS_MAX_COMMANDS];
	size_t e = places(m, HS_EVENTUALLY, ev), f = places(m, HS_FINALLY, fin);
	int first = hs_stream_below(s, 2) == 0;

	if (e == 0 && f == 0)
		return -1;
	if (f == 0 || (e > 0 && first))
		return ev[hs_stream_below(s, e)];
	return fin[hs_stream_below(s, f)];
}

int hs_mix_init(hs_mix *m, const hs_command *commands, size_t count, unsigned width, uint64_t seed)
{
	hs_stream s;

	if (count > HS_MAX_COMMANDS || width < 1 || width > HS_MAX_WIDTH)
		return -1;
	memset(m, 0, sizeof(*m));
	m->commands = commands;
	m->count = count;
	m->width = width;
	m->seed = seed;
	memset(m->in_use, 1, count);
	hs_stream_open(&s, seed, "in use", 0);
	leave_some_out(m, HS_PARALLEL, &s);
	leave_some_out(m, HS_SERIAL, &s);
	hs_stream_open(&s, seed, "end", 0);
	m->end = pick_end(m, &s);
	return 0;
}

void hs_mix_round(const hs_mix *m, uint64_t n, hs_round *out)
{
	int par[HS_MAX_COMMANDS], ser[HS_MAX_COMMANDS];
	size_t p = places(m, HS_PARALLEL, par), s = places(m, HS_SERIAL, ser);
	hs_stream r;

	memset(out, 0, sizeof(*out));
	if (p == 0 && s == 0)
		return;
	hs_stream_open(&r, m->seed, "round", n);
	out->serial = p == 0 || (s > 0 && hs_stream_below(&r, SERIAL_ONE_IN) == 0);
	out->lanes = out->serial ? 1 : m->width;
	if (!out->serial && hs_stream_below(&r, NARROW_ONE_IN) == 0)
		out->lanes = 1 + (unsigned)hs_stream_below(&r, m->width);
	for (unsigned l = 0; l < out->lanes; l++) {
		out->steps[l] = out->serial ? 1 : 1 + (unsigned)hs_stream_below(&r, HS_LANE_MAX);
		for (unsigned i = 0; i < out->steps[l]; i++) {
			out->step[l][i].command = out->serial ? ser[hs_stream_below(&r, s)] : par[hs_stream_below(&r, p)];
			out->step[l][i].pause_ms = hs_stream_pause_ms(&r, PAUSE_MAX_MS);
		}
	}
}

int hs_mix_end(const hs_mix *m, unsigned i)
{
	int all[HS_MAX_COMMANDS];
	size_t n = m->end < 0 ? 0 : places(m, m->commands[m->end].kind, all);

	for (size_t k = 0; i < n && k < n; k++)
		if (all[k] == m->end)
			return all[(k + i) % n];
	return -1;
}

int hs_mix_anytime(const hs_mix *m, uint64_t n, hs_step *out)
{
	int any[HS_MAX_COMMANDS];
	size_t a = places(m, HS_ANYTIME, any);
	hs_stream r;

	if (a == 0)
		return -1;
	hs_stream_open(&r, m->seed, "anytime", n);
	out->command = any[hs_stream_below(&r, a)];
	out->pause_ms = 1 + (uint32_t)hs_stream_below(&r, ANYTIME_MAX_MS);
	return 0;
}
