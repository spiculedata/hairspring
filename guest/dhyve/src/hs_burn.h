/* Burn about n conditional branches: one loop back-edge per count. Used for the start phase and the change points.
 * The loop is volatile so the compiler cannot remove it. The ratio of branches to loop counts is not measured here. */
#ifndef HS_BURN_H
#define HS_BURN_H

#include <stdint.h>

static inline void hs_burn(uint64_t n)
{
	volatile uint64_t i;

	for (i = 0; i < n; i++) {
	}
}

#endif
