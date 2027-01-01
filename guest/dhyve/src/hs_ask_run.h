/* Runs the one command, or reads the one file, that a restored machine was asked for (hs_ask.h). Experimental, only in an image
 * built with --branch-points. Console lines:
 *   A <text>, B <text>     what the command wrote to its standard output and standard error, framed as in hs_frame.h;
 *                          in a guest with several services with the number of the service after the letter
 *   F <base64>             the file's bytes, in order
 *   HS_ASK_END <code> <signal> <bytes> <cut 0|1> <late 0|1>   last; bytes: written before the limit, or the file's length
 *   HS_ASK_FAIL <what> <errno>                                last, instead: it was not run, or the file was not read
 * The machine ends after it, so nothing it did can reach another run. */
#ifndef HS_ASK_RUN_H
#define HS_ASK_RUN_H

#include "hsctl3_core.h"

#include <signal.h>
#include <sys/types.h>

/* What the process of a command says when it cannot start its program: the step and errno. Nothing when it can. */
typedef struct {
	char stage[24];
	int err;
} hs_ask_word;

/* What differs between the launcher of one program and the supervisor of several services. */
typedef struct {
	int nservices; /* 0: there are none, and none may be named */
	/* The pipes that have to be emptied while a command runs, at most max; returns how many. */
	int (*pipes)(int *fd, int max);
	/* Empties them without waiting. */
	void (*pump)(void);
	/* Starts the command in the place it belongs, in a session of its own and without the caller's rights: standard output to out,
	 * errors to err, an hs_ask_word to word if it fails. Its process, or -1 with errno set: ESRCH when the service does not run,
	 * EBUSY when a fault holds it still. */
	pid_t (*start)(int service, char **argv, int out, int err, int word);
	/* In a new process: goes to where the service's files are. 0, or -1 with errno set. NULL: they are here. */
	int (*enter)(int service);
	const sigset_t *mask; /* to wait with */
} hs_ask_guest;

#define HS_ASK_FDS_MAX 64

/* Reads what this machine is asked for, while the caller has the I/O ports. 0 when it is nothing. */
int hs_ask_fetch(const struct hs_ops *ops);

/* Does it, after hs_ask_fetch said that there is something. Programs go on beside a command and are stopped while a file is read.
 * When it returns everything has been said and every other process is dead; the value is what the caller ends with. */
int hs_ask_serve(const hs_ask_guest *guest);

#endif
