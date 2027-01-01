/* A command for a machine that was started again from a saved point (experimental, only in an image built with --branch-points).
 * The host gives the fw_cfg field opt/hs/ask, and with it a new number in opt/hs/look, only to the one machine that is to run the
 * command. The field is HS_ASK_BYTES bytes: the lines below, in this order, then spaces.
 *
 *   hs-ask 1
 *   service <n>            only in a guest with several services: in which one
 *   run                    then one `arg <word>` for each argument, the first one the program
 *   copy <word>            or this: one file to read out, and no `arg`
 *   time <ms>              how long it may take, in the guest's time
 *   output <bytes>         how much it may write (run), or how big the file may be (copy)
 *   end
 *
 * A word is written with %XX for every byte outside [A-Za-z0-9._/:=,@+-]. Anything else than exactly this is refused. */
#ifndef HS_ASK_H
#define HS_ASK_H

#include "hsctl3_core.h"

#include <stddef.h>

#define HS_ASK_BYTES 8192
#define HS_ASK_ARGS_MAX 64
#define HS_ASK_SERVICES 32
#define HS_ASK_TIME_MAX_MS 10000
#define HS_ASK_OUTPUT_MAX (256u * 1024u)
#define HS_ASK_FILE_MAX (1024u * 1024u)
#define HS_ASK_B64_RAW 1500 /* bytes of a file in one line */
#define HS_ASK_B64_MAX (HS_ASK_B64_RAW / 3 * 4 + 1)

typedef struct {
	int service;                     /* -1 when none is named */
	char *path;                      /* the file to read out; NULL for a command */
	char *argv[HS_ASK_ARGS_MAX + 1]; /* ends with NULL */
	int argc;
	unsigned time_ms;
	size_t limit;
} hs_ask;

/* Reads the field into buf (HS_ASK_BYTES bytes and a NUL). 1, 0 when the machine was given none, -1 when it is not that long. */
int hs_ask_read(const struct hs_ops *ops, char *buf);

/* Takes buf apart in place. 0, or -1 when it is not exactly the form above. */
int hs_ask_parse(char *buf, hs_ask *ask);

/* Up to HS_ASK_B64_RAW bytes as base64 text with a NUL. */
void hs_ask_base64(const unsigned char *raw, size_t n, char *out);

#endif
