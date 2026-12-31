/* What hs_mix decides: known answers for a seed, and the rules that hold for every seed. */
#include "../../dhyve/tests/hs_test.h"
#include "../src/hs_mix.h"

#include <string.h>

static const hs_command LIST[] = {
	{HS_FIRST, "setup", 0},    {HS_PARALLEL, "add", 0},      {HS_PARALLEL, "take", 0},  {HS_PARALLEL, "list", 0},
	{HS_SERIAL, "backup", 0},  {HS_ANYTIME, "total", 0},     {HS_EVENTUALLY, "up", 0},  {HS_FINALLY, "sum", 0},
	{HS_FINALLY, "books", 0},
};
#define COUNT (sizeof(LIST) / sizeof(LIST[0]))
#define SEEDS 2000u
/* Worked out from the description by another program, not copied from this one's output. */
#define KNOWN_STREAM 6202092013900934049ull
#define KNOWN_1 859597198824075453ull
#define KNOWN_2 1253472947786503680ull

static uint64_t fingerprint(uint64_t seed)
{
	hs_stream s;
	hs_mix m;
	hs_round r;
	hs_step a;
	uint64_t h = 0;

	(void)hs_mix_init(&m, LIST, COUNT, 4, seed);
	for (uint64_t n = 0; n < 50; n++) {
		hs_mix_round(&m, n, &r);
		(void)hs_mix_anytime(&m, n, &a);
		h = h * 31 + (uint64_t)a.command * 5000 + a.pause_ms;
		for (unsigned l = 0; l < r.lanes; l++)
			for (unsigned i = 0; i < r.steps[l]; i++)
				h = h * 31 + (uint64_t)r.step[l][i].command * 1000 + r.step[l][i].pause_ms;
	}
	hs_stream_open(&s, h, "", (uint64_t)m.end);
	return hs_stream_next(&s);
}

static void known_answers(void)
{
	hs_stream s;

	hs_stream_open(&s, 7, "add", 0);
	CHECK(hs_stream_next(&s) == KNOWN_STREAM);
	CHECK(fingerprint(1) == KNOWN_1);
	CHECK(fingerprint(2) == KNOWN_2);
	CHECK(fingerprint(1) != fingerprint(2));
}

static void rules(void)
{
	unsigned used[COUNT] = {0}, ends[COUNT] = {0}, widths[5] = {0}, serial = 0, rounds = 0;

	for (uint64_t seed = 0; seed < SEEDS; seed++) {
		hs_mix m;
		hs_round r;

		CHECK(hs_mix_init(&m, LIST, COUNT, 4, seed) == 0);
		CHECK(m.end >= 6);
		ends[m.end]++;
		for (size_t i = 0; i < COUNT; i++)
			used[i] += m.in_use[i];
		CHECK(m.in_use[1] + m.in_use[2] + m.in_use[3] >= 1);
		CHECK(m.in_use[0] && m.in_use[4] && m.in_use[5]);
		for (uint64_t n = 0; n < 10; n++) {
			hs_mix_round(&m, n, &r);
			rounds++;
			serial += r.serial != 0;
			CHECK(r.lanes >= 1 && r.lanes <= 4);
			CHECK(!r.serial || (r.lanes == 1 && r.steps[0] == 1));
			widths[r.serial ? 0 : r.lanes]++;
			for (unsigned l = 0; l < r.lanes; l++)
				for (unsigned i = 0; i < r.steps[l]; i++) {
					int c = r.step[l][i].command;
					CHECK(m.in_use[c] && LIST[c].kind == (r.serial ? HS_SERIAL : HS_PARALLEL));
					CHECK(r.step[l][i].pause_ms <= 128);
				}
		}
	}
	for (size_t i = 1; i <= 3; i++)
		CHECK(used[i] > SEEDS / 2 && used[i] < SEEDS * 8 / 10);
	CHECK(ends[6] > SEEDS * 4 / 10 && ends[6] < SEEDS * 6 / 10);
	CHECK(ends[7] > SEEDS / 5 && ends[8] > SEEDS / 5);
	/* Most rounds are as wide as they may be: what only happens side by side needs others beside it. */
	CHECK(serial > rounds / 8 && serial < rounds / 5);
	CHECK(widths[4] > rounds / 2);
	for (int w = 1; w <= 3; w++)
		CHECK(widths[w] > rounds / 30);
}

/* All checks of the kind that the seed chose, each once, from the one it chose. */
static void every_end(void)
{
	unsigned begins[COUNT] = {0};

	for (uint64_t seed = 0; seed < 200; seed++) {
		hs_mix m;
		int a, b;

		CHECK(hs_mix_init(&m, LIST, COUNT, 4, seed) == 0);
		a = hs_mix_end(&m, 0);
		b = hs_mix_end(&m, 1);
		CHECK(a == m.end);
		CHECK(a == 6 ? b == -1 : (a + b == 15 && hs_mix_end(&m, 2) == -1));
		begins[a]++;
	}
	CHECK(begins[7] > 25 && begins[8] > 25);
}

static void small_lists(void)
{
	const hs_command only[] = {{HS_ANYTIME, "a", 0}};
	hs_mix m;
	hs_round r;
	hs_step a;

	CHECK(hs_mix_init(&m, only, 1, 1, 3) == 0 && m.end == -1 && hs_mix_end(&m, 0) == -1);
	hs_mix_round(&m, 0, &r);
	CHECK(r.lanes == 0);
	CHECK(hs_mix_anytime(&m, 0, &a) == 0 && a.command == 0 && a.pause_ms >= 1);
	CHECK(hs_mix_init(&m, only, 0, 1, 3) == 0 && hs_mix_anytime(&m, 0, &a) == -1);
	CHECK(hs_mix_init(&m, only, 1, 0, 3) == -1 && hs_mix_init(&m, only, 1, HS_MAX_WIDTH + 1, 3) == -1);
	CHECK(hs_mix_init(&m, only, HS_MAX_COMMANDS + 1, 1, 3) == -1);
}

/* One more draw in one stream moves no other, and a value is as likely as the next. */
static void streams(void)
{
	hs_stream a, b, c;
	unsigned hits[6] = {0}, none = 0;

	hs_stream_open(&a, 1, "x", 0);
	hs_stream_open(&b, 1, "x", 1);
	hs_stream_open(&c, 1, "y", 0);
	uint64_t va = hs_stream_next(&a), vb = hs_stream_next(&b), vc = hs_stream_next(&c);
	CHECK(va != vb && va != vc && vb != vc);
	for (int i = 0; i < 60000; i++)
		hits[hs_stream_below(&a, 6)]++;
	for (int i = 0; i < 6; i++)
		CHECK(hits[i] > 9600 && hits[i] < 10400);
	for (int i = 0; i < 10000; i++) {
		uint32_t p = hs_stream_pause_ms(&a, 100);
		CHECK(p <= 100);
		none += p == 0;
	}
	CHECK(none > 4800 && none < 5200);
	CHECK(hs_stream_below(&a, 0) == 0 && hs_stream_below(&a, 1) == 0 && hs_stream_pause_ms(&a, 0) == 0);
}

static void kinds(void)
{
	CHECK(hs_kind_of_file("parallel_smoke.sh") == HS_PARALLEL);
	CHECK(hs_kind_of_file("eventually_healthy") == HS_EVENTUALLY);
	CHECK(hs_kind_of_file("helper.sh") == -1 && hs_kind_of_file("parallel_") == -1 && hs_kind_of_file("para_x") == -1);
	CHECK(strcmp(hs_kind_name(HS_ANYTIME), "anytime") == 0);
}

int main(void)
{
	known_answers();
	rules();
	every_end();
	small_lists();
	streams();
	kinds();
	TEST_DONE("mix");
}
