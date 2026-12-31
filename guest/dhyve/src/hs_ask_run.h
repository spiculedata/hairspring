/* Runs the one command, or reads the one file, that a restored machine was asked for (hs_ask.h). Experimental, only in an image
 * built with --branch-points. Console lines:
 *   A <text>, B <text>     what the command wrote to its standard output and standard error, framed as in hs_frame.h
 *   F <base64>             the file's bytes, in order
 *   HS_ASK_END <code> <signal> <bytes> <cut 0|1> <late 0|1>   last; bytes: written before the limit, or the file's length
 *   HS_ASK_FAIL <what> <errno>                                last, instead: it was not run, or the file was not read
 * The machine ends after it, so nothing it did can reach another run. */
#ifndef HS_ASK_RUN_H
#define HS_ASK_RUN_H

#include "hs_pump.h"
#include "hsctl3_core.h"

#include <signal.h>

/* The program goes on beside a command, and its output goes to the console as before (pp). It is stopped while a file is read.
 * envp and cwd are the program's, orig its signal mask. 0 when this machine was asked for nothing. Otherwise 1: everything has been
 * said, every other process is dead, and *status is what the launcher ends with. */
int hs_ask_serve(const struct hs_ops *ops, pipes *pp, char **envp, const char *cwd, const sigset_t *orig, int *status);

#endif
