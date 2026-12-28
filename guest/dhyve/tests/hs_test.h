/* A tiny test harness: CHECK records a failure and goes on; the test's main returns the failure count (capped). */
#ifndef HS_TEST_H
#define HS_TEST_H

#include <stdio.h>

static int hs_failures;
static int hs_checks;

#define CHECK(cond)                                                                                                    \
	do {                                                                                                           \
		hs_checks++;                                                                                           \
		if (!(cond)) {                                                                                         \
			hs_failures++;                                                                                 \
			fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);                                \
		}                                                                                                      \
	} while (0)

#define TEST_DONE(name)                                                                                                \
	do {                                                                                                           \
		printf("%s: %d checks, %d failed\n", name, hs_checks, hs_failures);                                    \
		return hs_failures == 0 ? 0 : 1;                                                                       \
	} while (0)

#endif
