/* When each fault of a schedule begins and ends, on a clock that stands still while the test wants no faults. It only says what
 * is due; the supervisor carries it out. Pure C, no system calls: `now` is the guest's monotonic clock, given by the caller.
 * Experimental. */
#ifndef HS_FAULT_RUN_H
#define HS_FAULT_RUN_H

#include "hs_faults.h"

typedef enum {
	HS_FAULT_BEGIN,
	HS_FAULT_END,       /* its time is up */
	HS_FAULT_END_ASKED, /* the test asked for no faults */
	HS_FAULT_OVER       /* the window is over: no fault is active, and none will come (fault is NULL) */
} hs_fault_what;

typedef struct {
	hs_fault_what what;
	const hs_fault *fault;
} hs_fault_act;

typedef struct {
	hs_faults plan;
	int begun;          /* the window has begun */
	int running;        /* its clock is going */
	int over;
	uint64_t stood_ns;  /* how far into the window the clock was when it last stood still */
	int64_t since;      /* `now` when it was started again */
	unsigned char state[HS_FAULTS_MAX];
} hs_fault_run;

/* What a test writes to ask for a time without faults, or for them again: one line. */
typedef enum { HS_ASK_NOTHING, HS_ASK_QUIET, HS_ASK_GO, HS_ASK_WRONG } hs_ask_word;

typedef struct {
	char text[16];
	size_t n;
} hs_ask;

/* Takes one more byte. HS_ASK_NOTHING until a line is whole; HS_ASK_WRONG for any line but the two, and for one that is too long. */
hs_ask_word hs_ask_feed(hs_ask *a, char c);

void hs_fault_run_init(hs_fault_run *r, const hs_faults *plan);

/* The next thing due at now, in the order of the schedule: 1 with act filled in, or 0. Call it until it says 0. */
int hs_fault_next(hs_fault_run *r, int64_t now, hs_fault_act *act);

/* 1 and the moment something is next due, or 0 when nothing is until the caller says go. */
int hs_fault_deadline(const hs_fault_run *r, int64_t *when);

/* The three below may only follow a hs_fault_next that said 0 at the same now; -1 if something is still due.
 * go: the window begins, or goes on from where it stood. quiet: it stands still, and every active fault but a kill ends (ask
 * hs_fault_next). take: the trial goes on with a new seed's schedule; begun and at_ns are what hs_faults_branch was given, for
 * the event line. -1 also when the new schedule has another window: nothing is changed then. */
int hs_fault_go(hs_fault_run *r, int64_t now);
int hs_fault_quiet(hs_fault_run *r, int64_t now);
int hs_fault_take(hs_fault_run *r, int64_t now, const hs_faults *next, int *begun, uint64_t *at_ns);

#endif
