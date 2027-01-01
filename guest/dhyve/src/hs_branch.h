/* Branch points (experimental, only in an image built with --branch-points): a second look at what a restored machine was
 * given. The fw_cfg field opt/hs/look holds a number of 20 digits. It is 0 for a machine that goes on as it was, and a save
 * holds the number its machine had. The host gives another one to every machine that is to go another way from a save: with
 * a new seed, or with the same seed and something else changed. So the number is compared and never the seed. The launcher and
 * any other seeded part of the guest can use this; it needs no other part of the launcher.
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
	uint64_t number;   /* the number in use; 0 from the start, so a save made before the first look is no exception */
	long long next_ns; /* when to look again */
	uint16_t select;   /* the number's fw_cfg key; 0 until it was found */
	uint16_t seed_select;
} hs_branch;

/* 1 when the file asks for the second look, 0 when there is none, -1 with errno set when it cannot be read or says something
 * else. */
int hs_branch_wanted(const char *path);

/* seed_text is the seed the caller has started with, in decimal. 0, or -1 when that is not a seed or the ports are refused. */
int hs_branch_start(hs_branch *b, const struct hs_ops *ops, const char *seed_text);

/* 1 when the number is another one than the one in use: b->seed is the seed now given (it may be the same one), seed_text (HS_BRANCH_SEED_TEXT bytes)
 * gets it as text, and the line `HS_BRANCH <seed>` was printed. 0 when it is the same or it is too early to look. -1 when a
 * field cannot be read. */
int hs_branch_look(hs_branch *b, char *seed_text);

/* The number that the machine is given now; UINT64_MAX when it cannot be read. Nothing is taken, so the next look still sees a new one. For
 * who reads something long: when it is another one after that than before, the machine was saved in the middle and has read two things. */
uint64_t hs_branch_given(const hs_branch *b);

#endif
