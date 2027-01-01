/* 1b: seeded preemption and demotion of the program's threads. Linux only.
 * The launcher parent runs SCHED_FIFO; at each change point it puts back every thread it demoted, then with the
 * plan's coin demotes one live user thread to SCHED_IDLE until the next point. */
#ifndef HS_PREEMPT_H
#define HS_PREEMPT_H

#include "hs_rng.h"

/* Make the calling thread SCHED_FIFO at priority 1. Returns 0, or -1 with errno set. */
int hs_preempt_enter(void);

/* Put the calling thread back to the ordinary policy (SCHED_OTHER). For the program's own process after a fork, in ready
 * mode, where the launcher is real-time from the start and a child would otherwise inherit that. 0, or -1 with errno set. */
int hs_preempt_leave(void);

/* Apply one change point. User threads are every task except PID 1, kernel threads and the caller. Returns 0, or -1
 * with errno set (a thread that has already gone is not an error). */
int hs_preempt_point(const hs_point *point);

#ifdef HS_PREEMPT_SKIP
#include <stddef.h>
#include <sys/types.h>
/* Processes that are never picked: helpers of ours that are not the program's. The list stays the caller's and is read at every
 * change point. */
void hs_preempt_skip(const pid_t *pids, size_t n);
/* Ends the present hold early, before the caller waits for a process to end: a thread that is held back hardly runs, and a killed
 * one must run to end. 0, or -1 with errno set. */
int hs_preempt_release(void);
#endif

#endif
