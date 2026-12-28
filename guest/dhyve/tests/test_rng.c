#include "../src/hs_rng.h"
#include "hs_test.h"

#include <math.h>
#include <string.h>

/* Golden values come from an independent Python transcription of the same plan (see tests/README in the folder). */
static void golden(uint64_t seed, const char *ent8hex, uint64_t phase, uint64_t iv0, uint64_t bu0, int d0, uint64_t v0,
		   uint64_t iv1, uint64_t bu1, int d1, uint64_t v1)
{
	hs_rng r;
	hs_prelude pre;
	hs_point p;
	char hex[17];
	size_t i;

	hs_rng_seed(&r, seed);
	hs_plan_prelude(&r, &pre);
	for (i = 0; i < 8; i++)
		snprintf(hex + 2 * i, 3, "%02x", pre.entropy[i]);
	CHECK(strcmp(hex, ent8hex) == 0);
	CHECK(pre.phase_branches == phase);
	hs_plan_point(&r, &p);
	CHECK(p.interval_ns == iv0 && p.burn_branches == bu0 && p.demote == d0 && p.victim == v0);
	hs_plan_point(&r, &p);
	CHECK(p.interval_ns == iv1 && p.burn_branches == bu1 && p.demote == d1 && p.victim == v1);
}

int main(void)
{
	hs_rng r;
	uint64_t v;
	unsigned m;
	size_t i;

	/* SplitMix64 reference vector for seed 0 (published values) */
	hs_rng_seed(&r, 0);
	CHECK(hs_rng_next(&r) == 0xE220A8397B1DCDAFull);
	CHECK(hs_rng_next(&r) == 0x6E789E6AA1B965F4ull);
	CHECK(hs_rng_next(&r) == 0x06C45D188009454Full);

	golden(0, "afcd1d7b39a820e2", 94747, 630389, 56913, 1, 4532161160992623299ull, 154220, 190201, 1,
	       9665182471527586683ull);
	golden(1, "c15c0289ec2d0a91", 218761, 3888769, 117045, 1, 5266705631892356520ull, 191520, 126737, 1,
	       8392123148533390784ull);
	golden(42, "956eeb2f2632d7bd", 213250, 644195, 124925, 1, 6270620877612482005ull, 7947851, 44207, 0,
	       9470486766231111398ull);
	golden(18446744073709551615ull, "202c651b7771d9e4", 84606, 225305, 130965, 0, 14194966728679492740ull, 800000,
	       44389, 1, 128728123335686875ull);

	/* same seed, same stream; different seeds differ */
	{
		hs_rng a, b, c;
		hs_prelude pa, pb, pc;

		hs_rng_seed(&a, 7);
		hs_rng_seed(&b, 7);
		hs_rng_seed(&c, 8);
		hs_plan_prelude(&a, &pa);
		hs_plan_prelude(&b, &pb);
		hs_plan_prelude(&c, &pc);
		CHECK(memcmp(pa.entropy, pb.entropy, HS_ENTROPY_BYTES) == 0 && pa.phase_branches == pb.phase_branches);
		CHECK(memcmp(pa.entropy, pc.entropy, HS_ENTROPY_BYTES) != 0);
	}

	/* ranges and log-uniform shape over many points */
	{
		hs_point p;
		unsigned lo_third = 0, mid_third = 0, hi_third = 0, demotes = 0;
		const unsigned N = 30000;

		hs_rng_seed(&r, 99);
		for (i = 0; i < N; i++) {
			hs_plan_point(&r, &p);
			CHECK(p.interval_ns >= HS_INTERVAL_MIN_NS && p.interval_ns <= HS_INTERVAL_MAX_NS);
			CHECK(p.burn_branches < HS_PHASE_BRANCHES);
			/* thirds of the log range: 0.1 to 0.58 ms, 0.58 to 3.4 ms, 3.4 to 20 ms */
			if (p.interval_ns < 584804)
				lo_third++;
			else if (p.interval_ns < 3419952)
				mid_third++;
			else
				hi_third++;
			demotes += (unsigned)p.demote;
		}
		CHECK(lo_third > N / 3 - N / 20 && lo_third < N / 3 + N / 20);
		CHECK(mid_third > N / 3 - N / 20 && mid_third < N / 3 + N / 20);
		CHECK(hi_third > N / 3 - N / 20 && hi_third < N / 3 + N / 20);
		CHECK(demotes > N / 2 - N / 20 && demotes < N / 2 + N / 20);
	}

	/* bounds of the interval formula (the test may use floating point; the guest does not) */
	{
		/* bounds of the formula: step 0 gives 100000, step 489 gives about 19.96 ms */
		double top = 100000.0 * pow(2.0, 489.0 / 64.0);
		CHECK(top <= 20000000.0 && top > 19900000.0);
	}

	/* seed parsing */
	CHECK(hs_parse_seed("0", &v) == 0 && v == 0);
	CHECK(hs_parse_seed("00000000000000000042", &v) == 0 && v == 42);
	CHECK(hs_parse_seed("18446744073709551615", &v) == 0 && v == 18446744073709551615ull);
	CHECK(hs_parse_seed("18446744073709551616", &v) == 0 && v == 0); /* wraps */
	CHECK(hs_parse_seed("", &v) == -1);
	CHECK(hs_parse_seed("12a", &v) == -1);
	CHECK(hs_parse_seed("-1", &v) == -1);
	CHECK(hs_parse_seed("000000000000000000001", &v) == -1); /* 21 digits */

	/* off switch parsing */
	CHECK(hs_parse_off("all", &m) == 0 && m == HS_OFF_ALL);
	CHECK(hs_parse_off("rng,phase", &m) == 0 && m == (HS_OFF_RNG | HS_OFF_PHASE));
	CHECK(hs_parse_off("preempt", &m) == 0 && m == HS_OFF_PREEMPT);
	CHECK(hs_parse_off("rng,bogus", &m) == -1);
	CHECK(hs_parse_off("rng,", &m) == 0 && m == HS_OFF_RNG);

	TEST_DONE("test_rng");
}
