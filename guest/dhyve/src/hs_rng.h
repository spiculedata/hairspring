/* The seeded stream and the plan drawn from it (design: one SplitMix64 stream per seed).
 * Pure C, no system calls: built both for the guest (static musl) and for host unit tests. */
#ifndef HS_RNG_H
#define HS_RNG_H

#include <stddef.h>
#include <stdint.h>

typedef struct {
	uint64_t state;
} hs_rng;

void hs_rng_seed(hs_rng *rng, uint64_t seed);
uint64_t hs_rng_next(hs_rng *rng);

/* Parse 1 to 20 decimal digits. A value above 2^64 - 1 wraps modulo 2^64. Returns 0, or -1 on any other input. */
int hs_parse_seed(const char *text, uint64_t *out);

/* Switches that turn a mechanism off. They exist for tests only; the draws are made either way, so
 * switching one off never moves the values another one sees. */
#define HS_OFF_RNG 1u
#define HS_OFF_PHASE 2u
#define HS_OFF_PREEMPT 4u
#define HS_OFF_ALL (HS_OFF_RNG | HS_OFF_PHASE | HS_OFF_PREEMPT)

/* Parse "rng,phase,preempt" or "all" into a mask. Returns 0, or -1 for an unknown word. */
int hs_parse_off(const char *text, unsigned *mask);

#define HS_ENTROPY_BYTES 32
#define HS_PHASE_BRANCHES 250000u /* about one tick at HZ=1000 */
#define HS_INTERVAL_MIN_NS 100000ull
#define HS_INTERVAL_MAX_NS 20000000ull

/* First five draws: 32 entropy bytes (four draws, little-endian) and the start phase (one draw). */
typedef struct {
	unsigned char entropy[HS_ENTROPY_BYTES];
	uint64_t phase_branches; /* 0 to HS_PHASE_BRANCHES - 1 */
} hs_prelude;

void hs_plan_prelude(hs_rng *rng, hs_prelude *out);

/* One change point: four draws, always. */
typedef struct {
	uint64_t interval_ns;    /* log-uniform, HS_INTERVAL_MIN_NS to HS_INTERVAL_MAX_NS */
	uint64_t burn_branches;  /* 0 to HS_PHASE_BRANCHES - 1 */
	int demote;              /* 0 or 1, one in two */
	uint64_t victim;         /* reduced modulo the number of candidates by the caller */
} hs_point;

void hs_plan_point(hs_rng *rng, hs_point *out);

#endif
