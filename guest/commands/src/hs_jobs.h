/* Starting and ending the commands of hs-run. Each runs in a process group of its own, so that it ends with all it started. */
#ifndef HS_JOBS_H
#define HS_JOBS_H

#include "hs_mix.h"

#include <signal.h>
#include <stdint.h>
#include <sys/types.h>

#define HS_MAX_JOBS (HS_MAX_WIDTH + 1) /* the lanes, and one `anytime` command */

#define HS_CHOICES_PATH 256

typedef struct {
	pid_t pid; /* 0: free */
	const hs_command *command;
	uint64_t start; /* which start of this run it is, as decided from the seed */
	int killed;
	int ended;
	int status; /* as from waitpid, once it has ended */
	char choices[HS_CHOICES_PATH]; /* the file in which hs-choose counts; empty when there is none */
} hs_job;

typedef struct {
	hs_job job[HS_MAX_JOBS];
	sigset_t waiting; /* the signals that may come while it waits */
	int64_t began_ns;
	const char *number_in; /* a variable that is to have the number of the start too, or NULL */
} hs_jobs;

int64_t hs_now_ns(void);
/* One line on stdout, written at once, with the time since the start. */
void hs_say(const hs_jobs *j, const char *format, ...) __attribute__((format(printf, 2, 3)));

int hs_jobs_open(hs_jobs *j);
/* Starts a command in a free place. 0, or -1. */
int hs_jobs_start(hs_jobs *j, unsigned place, const hs_command *c, uint64_t start);
/* Waits until a command ends, a signal to stop comes or the time is over, and notes what has ended. */
void hs_jobs_wait(hs_jobs *j, int64_t until_ns);
/* Whether hs-run itself was told to stop. */
int hs_jobs_told_to_stop(void);
unsigned hs_jobs_running(const hs_jobs *j);
/* Kills all that still runs and waits for it. A command that had ended by itself is noted as that. */
void hs_jobs_kill(hs_jobs *j);
/* How a command ended, for people: `exit code 3`, `signal 11`. */
const char *hs_ending(int status, char *text, size_t len);

#endif
