/* Branch points (experimental, only in an image built with --branch-points): a second look at the seed. A machine that was
 * saved while the program ran is started again with another seed in the fw_cfg field, and whoever draws from the seed has
 * to notice. The launcher and any other seeded part of the guest can use this; it needs no other part of the launcher.
 *
 *   hs_branch look;
 *   int on = hs_branch_wanted(HS_BRANCH_FILE);        before the root is left behind; -1: the file is not right
 *   hs_branch_start(&look, &hs_real_ops, seed_text);  after the program was started: it takes the I/O ports for the caller
 *   ... each time round the main loop, sleeping at most HS_BRANCH_LOOK_NS:
 *   if (hs_branch_look(&look, seed_text) > 0)  every seeded part starts again from look.seed
 */
#ifndef HS_BRANCH_H
#define HS_BRANCH_H

#include "hsctl3_core.h"

#include <stdint.h>

#define HS_BRANCH_FILE "/hs/branch"
#define HS_BRANCH_LOOK_NS 10000000LL /* the shortest time between two looks */
#define HS_BRANCH_SEED_TEXT 21       /* bytes of the seed's text with its end */

typedef struct {
	const struct hs_ops *ops;
	uint64_t seed;     /* the seed in use */
	long long next_ns; /* when to look again */
	uint16_t select;   /* the field's fw_cfg key; 0 until it was found */
} hs_branch;

/* 1 when the file asks for the second look, 0 when there is none, -1 with errno set when it cannot be read or says something
 * else. */
int hs_branch_wanted(const char *path);

/* seed_text is the seed the caller has started with, in decimal. 0, or -1 when that is not a seed or the ports are refused. */
int hs_branch_start(hs_branch *b, const struct hs_ops *ops, const char *seed_text);

/* 1 when the field holds another seed than the one in use: b->seed is the new one, seed_text (HS_BRANCH_SEED_TEXT bytes)
 * gets it as text, and the line `HS_BRANCH <seed>` was printed. 0 when it is the same or it is too early to look. -1 when the
 * field cannot be read. */
int hs_branch_look(hs_branch *b, char *seed_text);

#endif
