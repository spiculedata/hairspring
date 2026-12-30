/* The fw_cfg fields a restore reads, in the order init.sh read them: job, plan, override, trigger, seed. Pure C: the reading
 * itself is a function the caller gives, so host tests can stand in for the device. */
#ifndef HS_FIELDS_H
#define HS_FIELDS_H

#include <stddef.h>

#define HS_FIELDS_OK 0
#define HS_FIELDS_FWCFG 1 /* a read failed */
#define HS_FIELDS_SEED 2  /* the seed field is not 20 digits */
#define HS_FIELD_WIDTH_MAX 64

/* Reads one field of exactly `width` bytes into out (width + 1 bytes, NUL-terminated). Returns 0, or a status (not 0) when
 * the read failed; out is then empty. */
typedef int (*hs_field_get)(void *ctx, const char *name, unsigned width, char *out);

/* Reads the five fields, in order, whatever fails. line gets `HS_JOB <job> rc=<sum of the statuses>` (cap bytes). seedtxt
 * (21 bytes) gets the seed as decimal text, zeros stripped from the front. HS_FIELDS_OK, or what failed. */
int hs_fields_read(hs_field_get get, void *ctx, char *line, size_t cap, char *seedtxt);

#endif
