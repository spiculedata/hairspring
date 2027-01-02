/* Carries out a schedule of faults in a Compose guest (experimental). The host draws the schedule from the seed, hs_fault_run.c says
 * what is due, and here it is done, all of it from the supervisor's one loop and at moments of the guest's own clock.
 *
 *   restart   `stop` on:<nr>    every process of the service is killed, with an init its program first
 *             `start` off:<nr>  it is started again, with the files it had changed
 *   pause     `pause` on:<nr>, `resume` off:<nr>     its processes are frozen, and its health checks wait
 *   cut       `cut` on:<nr>, `heal` off:<nr>         every packet between the service and one network is dropped, also when it is
 *                                                      started again meanwhile
 *   kill      `stop` on:<nr>    a restart that never ends
 *   delay     `delay` on:<nr>, `delay` off:<nr>      packets on their way to the service come later
 *   loss      `loss` on:<nr>, `loss` off:<nr>        some of them do not come
 *   clock     `clock` on:<nr>, `clock` off:<nr>      the machine's wall clock is set wrong, and right again
 *   partition `partition` on:<nr>, `partition` off:<nr>   nothing passes between two groups of services, also when one of them is
 *                                                      started again meanwhile
 * These are the kinds and details of the HS_EVENT lines. A fault of a service that has ended by itself is left out: skip:<nr>, with the
 * word of its beginning. One that was still ending when its restart came counts as ended by itself. `go` is the start of the window, `over` its
 * end; in between, `quiet` and `go` are what the test asked for. `branch`: a new seed's schedule was taken. A fault that cannot be carried out stops the run: that is
 * never the user's program. */
#ifndef HS_FAULT_DO_H
#define HS_FAULT_DO_H

#include "hs_plan.h"

#include <stdint.h>
#include <sys/types.h>

/* What the supervisor does for it. Those that give a status give 0, or the status to leave with, the failure being on the console. */
typedef struct {
	long long (*now)(void);
	void (*event)(const char *kind, const char *target, const char *detail);
	int (*gone)(int service); /* 1 when it has ended by itself; not when the supervisor has stopped it */
	/* These two print the event themselves. `stop` prints none when the service was just ending by itself: it is then `gone`. */
	int (*stop)(int service, const char *detail);
	int (*start)(int service, const char *detail);
	int (*cable)(int service, int network, int up); /* holds for a service that is stopped now, too */
	int (*shape)(int service, int network, uint32_t delay_us, uint32_t permille, uint64_t seed); /* so does this; 0 and 0 ends it */
	int (*clock)(int step_ms);  /* the wall clock is this far from the right time from now on; 0: right again */
	int (*may_clock)(int step_ms); /* 1 when it can be set that far: the kernel allows no time before the machine's start */
	int (*split)(uint32_t first, uint32_t second); /* nothing passes between these two groups, one bit for each service; 0 and 0 ends it */
	uint64_t (*given)(void); /* the number of the seed that the machine is given now (hs_branch_given); always the same without branch points */
	int (*hold)(int service, int on); /* no health checks while it is on */
	int (*settled)(void); /* 1 when no service that was started again is still waited for: each is healthy, given up on or ended */
	int (*fail)(const char *stage, int number);
	int (*fail_for)(int service, const char *what, const char *stage, int number);
} hs_fault_hands;

/* Before the save. A target with faults has the word `schedule` in this file of its archive, so that a schedule that is not there after
 * the restore is an error and never a trial without faults. 0 also without the file; -1 with errno when it is not right. */
int hs_fault_do_marked(const char *path);
int hs_fault_do_is_marked(void);

/* After the restore: what is read before the save would be the same for every seed. Reads and checks this trial's schedule, again when
 * the machine was saved in the middle of that and given another one, whose seed the first look then takes. 0, or the status to leave with. Without the mark this and all below do nothing. */
int hs_fault_do_read(const hs_plan *plan, const hs_fault_hands *hands);

/* When the machine was given a new seed (hs_branch.h), with the I/O ports open: reads that seed's schedule and puts it aside.
 * hs_fault_do_next takes it as soon as nothing of the old one is due: what has begun stays until its end, and the rest comes from the
 * new one (hs_faults_branch). The event `branch` says `seed:<seed>,at:<ns into the window>`, `at:-` before the window.
 * hs_fault_do_leave, when the test has ended: a schedule that is still put aside is said to be `at:end`. So each new seed has its
 * event, unless the machine was saved again before it or stopped from outside.
 * number: that of the seed that is taken. When the machine was saved after the look and is given another one by now, nothing is put aside:
 * the next look brings that one. */
int hs_fault_do_renew(const char *seed, uint64_t number);
void hs_fault_do_leave(void);

void hs_fault_do_go(void); /* the test starts: the window begins, unless it waits for the test to say so */

/* Before the save, when the box of the test service is there and its program has not started: opens the two pipes in it (hs_box.h).
 * test is its first process. 0, or the status to leave with. */
int hs_fault_do_open(pid_t test, const hs_fault_hands *hands);
int hs_fault_do_fd(void);     /* becomes readable when the test asks for something; -1: there is none */
void hs_fault_do_close(void); /* nothing more is taken from the test */

/* Does the next thing that is due, if any, or the next that the test asks for: *did is then 1. 0, or the status to leave with.
 * `quiet`: every active fault but a kill ends now, and the window's clock stands still until `go`. Its answer, the line `quiet` in the
 * other pipe, comes when that is done and `settled` says so. Any other line stops the run. */
int hs_fault_do_next(int *did);

/* 1 and the moment of the next thing to do, or 0. */
int hs_fault_do_deadline(int64_t *when);

#endif
