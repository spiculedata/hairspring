#include "hs_rng.h"

#include <string.h>

#define GOLDEN 0x9E3779B97F4A7C15ull
#define MIX1 0xBF58476D1CE4E5B9ull
#define MIX2 0x94D049BB133111EBull
#define INTERVAL_STEPS 490u /* 64 steps per doubling, 7.64 doublings from 0.1 ms to 20 ms */
#define STEPS_PER_DOUBLING 64u

/* round(2^(i/64) * 65536), i = 0..63. Integer arithmetic only, so every platform draws the same interval. */
static const uint32_t POW2_FRAC[STEPS_PER_DOUBLING] = {
	65536,  66250,  66971,  67700,  68438,  69183,  69936,  70698,  71468,  72246,  73032,  73828,  74632,
	75444,  76266,  77096,  77936,  78785,  79642,  80510,  81386,  82273,  83169,  84074,  84990,  85915,
	86851,  87796,  88752,  89719,  90696,  91684,  92682,  93691,  94711,  95743,  96785,  97839,  98905,
	99982,  101070, 102171, 103283, 104408, 105545, 106694, 107856, 109031, 110218, 111418, 112631, 113858,
	115098, 116351, 117618, 118899, 120194, 121502, 122825, 124163, 125515, 126882, 128263, 129660};

void hs_rng_seed(hs_rng *rng, uint64_t seed)
{
	rng->state = seed;
}

uint64_t hs_rng_next(hs_rng *rng)
{
	uint64_t z;

	rng->state += GOLDEN;
	z = rng->state;
	z = (z ^ (z >> 30)) * MIX1;
	z = (z ^ (z >> 27)) * MIX2;
	return z ^ (z >> 31);
}

int hs_parse_seed(const char *text, uint64_t *out)
{
	size_t n = 0;
	uint64_t v = 0;

	if (text == NULL || out == NULL)
		return -1;
	for (; text[n] != '\0'; n++) {
		if (text[n] < '0' || text[n] > '9' || n >= 20)
			return -1;
		v = v * 10u + (uint64_t)(text[n] - '0');
	}
	if (n == 0)
		return -1;
	*out = v;
	return 0;
}

int hs_parse_off(const char *text, unsigned *mask)
{
	unsigned m = 0;
	const char *p = text;

	if (text == NULL || mask == NULL)
		return -1;
	while (*p != '\0') {
		size_t len = strcspn(p, ",");
		if (len == 3 && strncmp(p, "all", 3) == 0)
			m |= HS_OFF_ALL;
		else if (len == 3 && strncmp(p, "rng", 3) == 0)
			m |= HS_OFF_RNG;
		else if (len == 5 && strncmp(p, "phase", 5) == 0)
			m |= HS_OFF_PHASE;
		else if (len == 7 && strncmp(p, "preempt", 7) == 0)
			m |= HS_OFF_PREEMPT;
		else
			return -1;
		p += len;
		if (*p == ',')
			p++;
	}
	*mask = m;
	return 0;
}

void hs_plan_prelude(hs_rng *rng, hs_prelude *out)
{
	size_t i;
	size_t j;

	for (i = 0; i < HS_ENTROPY_BYTES / 8; i++) {
		uint64_t v = hs_rng_next(rng);
		for (j = 0; j < 8; j++)
			out->entropy[i * 8 + j] = (unsigned char)(v >> (8 * j));
	}
	out->phase_branches = hs_rng_next(rng) % HS_PHASE_BRANCHES;
}

void hs_plan_point(hs_rng *rng, hs_point *out)
{
	uint64_t step = hs_rng_next(rng) % INTERVAL_STEPS;
	uint64_t whole = step / STEPS_PER_DOUBLING;
	uint64_t frac = step % STEPS_PER_DOUBLING;

	out->interval_ns = ((HS_INTERVAL_MIN_NS << whole) * POW2_FRAC[frac]) >> 16;
	out->burn_branches = hs_rng_next(rng) % HS_PHASE_BRANCHES;
	out->demote = (int)(hs_rng_next(rng) >> 63);
	out->victim = hs_rng_next(rng);
}
