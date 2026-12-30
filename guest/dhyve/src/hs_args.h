/* The data files of a target (hs/argv, hs/env, hs/cwd): NUL-terminated strings, never shell text.
 * Pure C: built for the guest and for host unit tests. */
#ifndef HS_ARGS_H
#define HS_ARGS_H

#include <stddef.h>

#define HS_ARGS_TOTAL_MAX (128u * 1024u) /* all three files together */
#define HS_ARGS_MAX_ITEMS 4096u
#define HS_ARGS_PATH_MAX 4095u

/* Split buf (n bytes, every string NUL-terminated, no empty buffer tail) into at most max pointers. The pointers
 * point into buf. Returns the count, or -1 when the last string has no NUL or there are more than max strings.
 * A zero-length buffer gives 0. */
int hs_split_nul(char *buf, size_t n, char **vec, size_t max);

/* argv: at least one string, none empty for argv[0]. Returns 0 or -1. */
int hs_check_argv(char *const *argv, size_t count);

/* env: every string has a non-empty name before the first "=". Returns 0 or -1. */
int hs_check_env(char *const *env, size_t count);

/* cwd: one absolute path, at most HS_ARGS_PATH_MAX bytes. */
int hs_check_cwd(const char *cwd);

/* The environment the program gets: the user's entries, with any HAIRSPRING_SEED and HAIRSPRING_PROC replaced,
 * then HAIRSPRING_SEED=<seed_text>, HAIRSPRING_PROC=p1, and HOME=/ when the user has none.
 * seed_text is decimal digits, or NULL for ready mode, where the program gets no seed in its environment (it reads
 * its seed from the pipe after the restore); then the user's HAIRSPRING_SEED entries are still dropped. strings is scratch for the two built strings (size HS_ENV_SCRATCH).
 * Writes pointers into out (size max, a NULL terminator included in the count of room needed).
 * Returns the number of entries, or -1 if it does not fit or seed_text is not digits. */
#define HS_ENV_SCRATCH 64
int hs_env_build(char *const *user, size_t count, const char *seed_text, char *scratch, char **out, size_t max);

#endif
