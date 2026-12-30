/* Reading the program's output and error pipes. */
#ifndef HS_PUMP_H
#define HS_PUMP_H

#include "hs_frame.h"

#include <signal.h>

#define POLL_TICK_NS 100000000L /* longest sleep in the main loop */

typedef struct {
	int fd[2];
	int extra_fd; /* polled for waking only, never read here (ready mode's pipe); -1 for none */
	hs_lines lines[2];
} pipes;

/* Waits up to ns for either pipe (or extra_fd), reads what is there. Returns 1 when any data was read. */
int wait_and_pump(pipes *p, long long ns, const sigset_t *mask);

/* After the kill: reads until both pipes have ended. 1 when a pipe is still open after the quiet wait: the output may be
 * incomplete, and the caller says so with HS_CUT. */
int drain(pipes *p, const sigset_t *mask);

#endif
