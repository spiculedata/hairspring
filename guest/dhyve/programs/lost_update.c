/* The planted lost-update program for the seed-exploration test. Two threads each add one to a shared counter
 * ITERATIONS times: some work on their own (outside the window), then a read, a short wait inside the window, and a write
 * back. If the threads are switched inside the window, an update is lost. The window is a small part of each turn, so a
 * switch at an arbitrary moment (the machine's own timer, with seeded behaviour all off) usually falls outside it
 * and the run usually passes (not always: 1 of 12 plain runs under QEMU lost updates), while a switch put there on
 * purpose can fall inside it and the run fails. It never reads
 * HAIRSPRING_SEED, the clock or an address: the only input is the fixed mode below.
 *   lost-update [iterations [window [outside]]]    default 400, 64 and 6000, the fixed mode used by the tests
 * Prints "counter=<n> expected=<m>" and exits 1 when updates were lost, 0 otherwise. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>

#define DEFAULT_ITERATIONS 400u
#define DEFAULT_WINDOW 64u
#define DEFAULT_OUTSIDE 6000u

static volatile unsigned long g_counter;
static unsigned g_iterations = DEFAULT_ITERATIONS;
static unsigned g_window = DEFAULT_WINDOW;
static unsigned g_outside = DEFAULT_OUTSIDE;

static void spin(unsigned n)
{
	volatile unsigned w;

	for (w = 0; w < n; w++) {
	}
}

static void *worker(void *arg)
{
	unsigned i;

	(void)arg;
	for (i = 0; i < g_iterations; i++) {
		unsigned long seen;

		spin(g_outside); /* the thread's own work: a switch here loses nothing */
		seen = g_counter;
		spin(g_window); /* the window between the read and the write back */
		g_counter = seen + 1;
	}
	return NULL;
}

static unsigned parse(const char *s, unsigned fallback)
{
	char *end;
	unsigned long v = strtoul(s, &end, 10);

	if (*s == '\0' || *end != '\0' || v == 0 || v > 1000000ul)
		return fallback;
	return (unsigned)v;
}

int main(int argc, char **argv)
{
	pthread_t a;
	pthread_t b;
	unsigned long expected;

	if (argc > 1)
		g_iterations = parse(argv[1], DEFAULT_ITERATIONS);
	if (argc > 2)
		g_window = parse(argv[2], DEFAULT_WINDOW);
	if (argc > 3)
		g_outside = parse(argv[3], DEFAULT_OUTSIDE);
	if (pthread_create(&a, NULL, worker, NULL) != 0 || pthread_create(&b, NULL, worker, NULL) != 0) {
		fputs("lost-update: cannot start threads\n", stderr);
		return 2;
	}
	if (pthread_join(a, NULL) != 0 || pthread_join(b, NULL) != 0) {
		fputs("lost-update: join failed\n", stderr);
		return 2;
	}
	expected = 2ul * g_iterations;
	printf("counter=%lu expected=%lu\n", g_counter, expected);
	return g_counter == expected ? 0 : 1;
}
