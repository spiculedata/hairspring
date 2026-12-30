/* Ready mode's part of the launcher (experimental): waiting for the program to say `ready`, and what happens after the restore:
 * the fw_cfg reads, the seeded parts and the seed for whoever reads the pipe. Used by hs_launch.c. */
#ifndef HS_READY_RUN_H
#define HS_READY_RUN_H

#include "hs_args.h"
#include "hs_console.h"
#include "hs_pump.h"
#include "hs_ready.h"
#include "hs_rng.h"

#include <signal.h>
#include <sys/types.h>

#define RC_FWCFG 3 /* an fw_cfg read failed or the seed field is not 20 digits: the status init always gave */

typedef struct {
	hs_ready_pipes rp;
	int offered; /* the seed has gone to a reader */
} ready_state;

/* The count of memory kills as it was when the program started. before is -1 when the guest has no such counter. */
typedef struct {
	int vmstat;
	long long before;
} oom_watch;

/* Stops a ready-mode run that has gone wrong: what it left behind is killed. What the program said is already on the console. */
int ready_fail(const char *stage, int err);

/* Waits until the program writes `ready`; what it prints goes to the console as it comes. 0 when it has, and the machine may be
 * saved. Otherwise the failure line is printed and the status to return is given: the program was killed for memory or ended
 * before the save, wrote nonsense or `ready` twice, or opened the seed pipe to read it before it said it was ready (the seed does
 * not exist yet). *reaped is set when the program had already ended. */
int wait_ready(ready_state *rs, pipes *pp, sink *out, pid_t pid, const sigset_t *orig, int *status, int *reaped,
	       const oom_watch *oom);

/* The seeded parts, switched on at the restore: the fw_cfg reads (HS_JOB is printed), the random stream, then the start phase.
 * seedtxt gets the seed as decimal text. 0, or a failure status with the failure line printed. */
int after_restore(unsigned off, hs_rng *rng, char *seedtxt);

/* After the restore, each time round: a second `ready` or nonsense on the pipe is an error, and the seed goes to a reader that
 * is waiting for it (once; a program that wants it in several places keeps it). */
int ready_service(ready_state *rs, const char *seedtxt);

#endif
