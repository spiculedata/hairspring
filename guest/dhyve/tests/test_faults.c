/* The fault schedule's reader, its branches and its clock. Usage: test_faults FIXTURES, or test_faults --echo, which answers
 * each record on stdin (a 4-byte length, low byte first, then the bytes) with `ok` and the schedule written again, or `no`:
 * crates/hairspring-core/tests/faults_guest.rs compares the host's reader with this one that way. */
#include "../src/hs_fault_run.h"
#include "../src/hs_faults.h"
#include "hs_test.h"

#include <inttypes.h>
#include <stdlib.h>
#include <string.h>

#define MS 1000000ull
#define NAME_MAX_ 80
#define BLOCKS_MAX 64

/* The one way to write a schedule, from its parts. */
static void write_text(const hs_faults *s, char *out, size_t cap)
{
	size_t n = (size_t)snprintf(out, cap, "hs-faults 1\nrun %" PRIu64 " %s\n", s->window_ns, s->asked ? "asked" : "test");
	size_t i;

	for (i = 0; i < s->n; i++) {
		const hs_fault *f = &s->f[i];
		char net[16] = "-";
		char service[16] = "-";

		if (f->kind == HS_PARTITION) {
			snprintf(service, sizeof(service), "%" PRIu32, f->group[0]);
			snprintf(net, sizeof(net), "%" PRIu32, f->group[1]);
		}
		if (f->network >= 0)
			snprintf(net, sizeof(net), "%d", f->network);
		if (f->service >= 0)
			snprintf(service, sizeof(service), "%d", f->service);
		n += (size_t)snprintf(out + n, cap - n, "fault %d %s %s %s %" PRIu64 " %" PRIu64 " %" PRId32 " %" PRIu64 "\n", f->number,
				      hs_fault_name(f->kind), service, net, f->start_ns, f->length_ns, f->amount, f->seed);
	}
	snprintf(out + n, cap - n, "end %zu\n", s->n);
}

static int echo(void)
{
	static char buf[70000];
	static hs_faults s;
	char out[HS_FAULTS_FIELD + 1];
	unsigned char len4[4];

	while (fread(len4, 1, 4, stdin) == 4) {
		size_t len = len4[0] | (size_t)len4[1] << 8 | (size_t)len4[2] << 16 | (size_t)len4[3] << 24;

		if (len > sizeof(buf) || fread(buf, 1, len, stdin) != len)
			return 2;
		if (hs_faults_read(buf, len, &s) != 0) {
			puts("no");
			continue;
		}
		write_text(&s, out, sizeof(out));
		printf("ok\n%s", out);
	}
	return 0;
}

/* ---- fixtures ---- */

typedef struct {
	char mark[3];
	char words[NAME_MAX_];
	char text[HS_FAULTS_FIELD + 1];
} block;

static block g_blocks[BLOCKS_MAX * 2];
static size_t g_n;

static int load(const char *path)
{
	char line[512];
	FILE *f = fopen(path, "r");

	if (f == NULL)
		return -1;
	while (fgets(line, sizeof(line), f) != NULL) {
		size_t len = strlen(line);
		block *b;

		if (strncmp(line, "== ", 3) == 0 || strncmp(line, ">> ", 3) == 0 || strncmp(line, "!! ", 3) == 0) {
			if (g_n == sizeof(g_blocks) / sizeof(g_blocks[0]))
				return -1;
			len = strcspn(line, "\n");
			line[len] = '\0';
			if (len - 3 >= sizeof(g_blocks[0].words))
				return -1; /* never cut short: two headings could become the same */
			b = &g_blocks[g_n++];
			memcpy(b->mark, line, 2);
			memcpy(b->words, line + 3, len - 3 + 1);
			continue;
		}
		if (g_n == 0)
			continue; /* the comment at the top */
		if (len >= 2 && strcmp(line + len - 2, "\\\n") == 0)
			line[len - 2] = '\0';
		b = &g_blocks[g_n - 1];
		strncat(b->text, line, sizeof(b->text) - 1 - strlen(b->text));
	}
	fclose(f);
	return 0;
}

static const char *known(const char *setup, const char *seed)
{
	char name[NAME_MAX_];
	size_t i;

	snprintf(name, sizeof(name), "%.40s %.24s", setup, seed);
	for (i = 0; i < g_n; i++)
		if (strcmp(g_blocks[i].mark, "==") == 0 && strcmp(g_blocks[i].words, name) == 0)
			return g_blocks[i].text;
	return "";
}

static void test_fixtures(void)
{
	static hs_faults a, b, c;
	char out[HS_FAULTS_FIELD + 1];
	unsigned plans = 0, branches = 0, refused = 0;
	size_t i;

	for (i = 0; i < g_n; i++) {
		const block *k = &g_blocks[i];
		char w[4][32];

		if (strcmp(k->mark, "!!") == 0) {
			refused++;
			if (hs_faults_read(k->text, strlen(k->text), &a) == 0)
				fprintf(stderr, "taken: %s\n", k->words);
			CHECK(hs_faults_read(k->text, strlen(k->text), &a) != 0);
			continue;
		}
		if (strcmp(k->mark, "==") == 0) {
			plans++;
			CHECK(hs_faults_read(k->text, strlen(k->text), &a) == 0);
			write_text(&a, out, sizeof(out));
			CHECK(strcmp(out, k->text) == 0);
			continue;
		}
		branches++;
		CHECK(sscanf(k->words, "%31s %31s %31s %31s", w[0], w[1], w[2], w[3]) == 4);
		CHECK(hs_faults_read(known(w[0], w[1]), strlen(known(w[0], w[1])), &a) == 0);
		CHECK(hs_faults_read(known(w[0], w[2]), strlen(known(w[0], w[2])), &b) == 0);
		CHECK(hs_faults_branch(&a, strcmp(w[3], "-") != 0, strtoull(w[3], NULL, 10), &b, &c) == 0);
		write_text(&c, out, sizeof(out));
		if (strcmp(out, k->text) != 0)
			fprintf(stderr, "%s\n%s", k->words, out);
		CHECK(strcmp(out, k->text) == 0);
	}
	CHECK(plans == 26 && branches == 9 && refused == 63);
}

static void test_field(void)
{
	static hs_faults s;
	static hs_faults other;
	char field[HS_FAULTS_FIELD + 1];
	const char *text = known("shop-medium", "1");
	size_t len = strlen(text);

	memset(field, ' ', sizeof(field));
	memcpy(field, text, len);
	CHECK(hs_faults_read(field, HS_FAULTS_FIELD, &s) == 0 && s.n == 4);
	CHECK(hs_faults_read(field, HS_FAULTS_FIELD + 1, &s) != 0);
	field[HS_FAULTS_FIELD - 1] = 'x';
	CHECK(hs_faults_read(field, HS_FAULTS_FIELD, &s) != 0);
	field[HS_FAULTS_FIELD - 1] = '\0';
	CHECK(hs_faults_read(field, HS_FAULTS_FIELD, &s) != 0);
	CHECK(hs_faults_read(text, 0, &s) == 1);
	CHECK(hs_faults_read("hs-faults 1\r\n", 13, &s) == 1);
	/* two windows that are not the same can't be joined */
	CHECK(hs_faults_read(text, len, &s) == 0);
	CHECK(hs_faults_read(known("shop-high-kill", "1"), strlen(known("shop-high-kill", "1")), &other) == 0);
	CHECK(hs_faults_branch(&s, 1, 5, &other, &s) == -1);
}

/* ---- the clock ---- */

static hs_fault_run g_run;

static void begin_run(const char *body)
{
	static hs_faults s;

	CHECK(hs_faults_read(body, strlen(body), &s) == 0);
	hs_fault_run_init(&g_run, &s);
}

/* What happens at `now`, as text: `+1` fault 1 begins, `-1` it ends, `~1` it ends because the test asked, `.` the end. */
static const char *at(int64_t now)
{
	static char out[128];
	hs_fault_act act;
	size_t n = 0;

	out[0] = '\0';
	while (hs_fault_next(&g_run, now, &act) == 1) {
		static const char *const MARK[] = {"+", "-", "~", "."};

		n += (size_t)snprintf(out + n, sizeof(out) - n, "%s", MARK[act.what]);
		if (act.what != HS_FAULT_OVER)
			n += (size_t)snprintf(out + n, sizeof(out) - n, "%d", act.fault->number);
	}
	return out;
}

#define TWO                                                                                                            \
	"fault 1 pause 0 - 10000000 5000000 0 0\n"                                                                     \
	"fault 2 cut 1 0 12000000 20000000 0 0\n"                                                                      \
	"end 2\n"

static void test_clock(void)
{
	const int64_t T = 7000000000ll; /* the guest's clock when the trial starts */
	int64_t when = 0;

	begin_run("hs-faults 1\nrun 100000000 test\n" TWO);
	CHECK(strcmp(at(T), "") == 0 && hs_fault_deadline(&g_run, &when) == 0); /* it has not been told to go */
	CHECK(hs_fault_go(&g_run, T) == 0);
	CHECK(hs_fault_go(&g_run, T + 5) == 0); /* a second one changes nothing */
	CHECK(hs_fault_deadline(&g_run, &when) == 1 && when == T + (int64_t)(10 * MS));
	CHECK(strcmp(at(when - 1), "") == 0);
	CHECK(strcmp(at(when), "+1") == 0);
	CHECK(hs_fault_deadline(&g_run, &when) == 1 && when == T + (int64_t)(12 * MS));
	CHECK(strcmp(at(when), "+2") == 0);
	CHECK(hs_fault_deadline(&g_run, &when) == 1 && when == T + (int64_t)(15 * MS));
	CHECK(strcmp(at(when), "-1") == 0);
	CHECK(strcmp(at(T + (int64_t)(32 * MS)), "-2") == 0);
	CHECK(hs_fault_deadline(&g_run, &when) == 1 && when == T + (int64_t)(100 * MS));
	CHECK(strcmp(at(when), ".") == 0);
	CHECK(hs_fault_deadline(&g_run, &when) == 0 && strcmp(at(when + 1), "") == 0);

	/* woken late: everything that was due, in the order of the schedule */
	begin_run("hs-faults 1\nrun 100000000 test\n" TWO);
	CHECK(hs_fault_go(&g_run, T) == 0);
	CHECK(strcmp(at(T + (int64_t)(500 * MS)), "+1+2-1-2.") == 0);
}

static void test_quiet(void)
{
	const int64_t T = 1000;
	int64_t when = 0;

	begin_run("hs-faults 1\nrun 100000000 asked\n" TWO);
	CHECK(hs_fault_quiet(&g_run, T) == 0); /* before the first go: nothing to stop */
	CHECK(hs_fault_go(&g_run, T) == 0);
	CHECK(hs_fault_quiet(&g_run, T + (int64_t)(11 * MS)) == -1); /* what is due comes first */
	CHECK(strcmp(at(T + (int64_t)(11 * MS)), "+1") == 0);
	CHECK(hs_fault_quiet(&g_run, T + (int64_t)(11 * MS)) == 0);
	CHECK(strcmp(at(T + (int64_t)(11 * MS)), "~1") == 0);
	CHECK(hs_fault_deadline(&g_run, &when) == 0);
	CHECK(strcmp(at(T + (int64_t)(900 * MS)), "") == 0);
	/* the window goes on from where it stood: fault 2 is 1 ms away */
	CHECK(hs_fault_go(&g_run, T + (int64_t)(900 * MS)) == 0);
	CHECK(hs_fault_deadline(&g_run, &when) == 1 && when == T + (int64_t)(901 * MS));
	CHECK(strcmp(at(when), "+2") == 0);
	CHECK(strcmp(at(when + (int64_t)(88 * MS)), "-2.") == 0);

	/* a kill has no end, and the test can't undo it */
	begin_run("hs-faults 1\nrun 100000000 test\nfault 1 kill 0 - 0 0 0 0\nend 1\n");
	CHECK(hs_fault_go(&g_run, T) == 0);
	CHECK(strcmp(at(T), "+1") == 0);
	CHECK(hs_fault_quiet(&g_run, T) == 0 && strcmp(at(T), "") == 0);
	CHECK(hs_fault_go(&g_run, T) == 0 && strcmp(at(T + (int64_t)(100 * MS)), ".") == 0);
}

static void test_take(void)
{
	static hs_faults n;
	const char *body = "hs-faults 1\nrun 100000000 test\nfault 1 pause 2 - 11000000 1000000 0 0\n"
			   "fault 2 loss 1 0 40000000 1000000 10 7\nend 2\n";
	const int64_t T = 0;
	int begun = 0;
	uint64_t where = 0;

	CHECK(hs_faults_read(body, strlen(body), &n) == 0);
	/* fault 1 has begun and is active; 2 has not. The new seed's fault 1 lies in the past. */
	begin_run("hs-faults 1\nrun 100000000 test\n" TWO);
	CHECK(hs_fault_go(&g_run, T) == 0);
	CHECK(hs_fault_take(&g_run, T + (int64_t)(11 * MS), &n, &begun, &where) == -1); /* what is due comes first */
	CHECK(strcmp(at(T + (int64_t)(11 * MS)), "+1") == 0);
	CHECK(hs_fault_take(&g_run, T + (int64_t)(11 * MS), &n, &begun, &where) == 0);
	CHECK(begun == 1 && where == 11 * MS);
	CHECK(strcmp(at(T + (int64_t)(39 * MS)), "-1") == 0); /* it keeps its end */
	CHECK(strcmp(at(T + (int64_t)(100 * MS)), "+3-3.") == 0);

	/* before the window has begun everything is the new seed's */
	begin_run("hs-faults 1\nrun 100000000 test\n" TWO);
	CHECK(hs_fault_take(&g_run, T, &n, &begun, &where) == 0 && begun == 0);
	CHECK(hs_fault_go(&g_run, T) == 0 && strcmp(at(T + (int64_t)(100 * MS)), "+1-1+2-2.") == 0);

	/* in a time without faults: the clock stands still, what had begun is over, and the rest is the new seed's */
	begin_run("hs-faults 1\nrun 100000000 test\n" TWO);
	CHECK(hs_fault_go(&g_run, T) == 0 && strcmp(at(T + (int64_t)(11 * MS)), "+1") == 0);
	CHECK(hs_fault_quiet(&g_run, T + (int64_t)(11 * MS)) == 0);
	CHECK(hs_fault_take(&g_run, T + (int64_t)(11 * MS), &n, &begun, &where) == -1);
	CHECK(strcmp(at(T + (int64_t)(11 * MS)), "~1") == 0);
	CHECK(hs_fault_take(&g_run, T + (int64_t)(500 * MS), &n, &begun, &where) == 0);
	CHECK(begun == 1 && where == 11 * MS && strcmp(at(T + (int64_t)(800 * MS)), "") == 0);
	CHECK(hs_fault_go(&g_run, T + (int64_t)(900 * MS)) == 0);
	CHECK(strcmp(at(T + (int64_t)(989 * MS)), "+3-3.") == 0);

	/* another window is refused and nothing changes */
	n.asked = 1;
	CHECK(hs_fault_take(&g_run, T, &n, &begun, &where) == -1);
}

/* The word that the last byte of text gives; -1 when an earlier one gave something. */
static int asks(const char *text)
{
	hs_ask a = {{0}, 0};
	hs_ask_word w = HS_ASK_NOTHING;

	for (; *text != '\0'; text++) {
		if (w != HS_ASK_NOTHING)
			return -1;
		w = hs_ask_feed(&a, *text);
	}
	return (int)w;
}

static void test_ask(void)
{
	static const char *const WRONG[] = {"\n", "quiet \n", " quiet\n", "Quiet\n", "quie\n", "quiets\n", "quiet\r\n", "g\n", "goo\n", "12345678901234567"};
	hs_ask a = {{0}, 0};
	const char *two = "quiet\ngo\n";
	int seen = 0;
	size_t i;

	CHECK(asks("quiet\n") == HS_ASK_QUIET && asks("go\n") == HS_ASK_GO);
	CHECK(asks("quiet") == HS_ASK_NOTHING && asks("1234567890123456") == HS_ASK_NOTHING);
	for (i = 0; i < sizeof(WRONG) / sizeof(WRONG[0]); i++)
		CHECK(asks(WRONG[i]) == HS_ASK_WRONG);
	for (; *two != '\0'; two++) /* one line after the other */
		seen = seen * 10 + (int)hs_ask_feed(&a, *two);
	CHECK(seen == 1002);
}

int main(int argc, char **argv)
{
	if (argc == 2 && strcmp(argv[1], "--echo") == 0)
		return echo();
	if (argc != 2 || load(argv[1]) != 0) {
		fprintf(stderr, "usage: test_faults FIXTURES | --echo\n");
		return 2;
	}
	test_fixtures();
	test_field();
	test_clock();
	test_quiet();
	test_take();
	test_ask();
	TEST_DONE("test_faults");
}
