/* What hs-run was asked to do: its options, the folder of commands and the seed. */
#ifndef HS_SETUP_H
#define HS_SETUP_H

#include "hs_jobs.h"
#include "hs_mix.h"

typedef struct {
	hs_command command[HS_MAX_COMMANDS];
	size_t count;
	uint32_t for_ms, wait_ms;
	unsigned width;
	const char *dir;
	uint64_t seed;
	const char *seed_file; /* NULL when there is none */
	int every_check;       /* ask all checks of the kind that the seed chose, not one */
	int no_answer;         /* the exit code of a command that could not do its work; 0 for none */
	uint64_t unanswered;   /* how many ended with it */
	const hs_command *culprit; /* the first command whose failure counted, or NULL */
	int culprit_status;
	int with_faults; /* the machine makes faults: a script that ends because its connection was cut is right to end */
	hs_mix mix;
	hs_jobs jobs;
} hs_run;

/* Says why hs-run cannot go on, and gives -1. `word` may be NULL. */
int hs_misused(const char *what, const char *word);
/* 0, or -1 after saying why, for each of these. */
int hs_read_options(hs_run *r, int argc, char **argv);
int hs_read_dir(hs_run *r);
int hs_read_seed(hs_run *r);
/* Looks whether the machine went on from a saved moment with another seed. If so the plan is made again. 1, 0 or -1. */
int hs_look_for_new_seed(hs_run *r);

#endif
