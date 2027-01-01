/* The present seed as a file, for a program that wants to follow a branch: /run/hairspring/seed holds the seed in decimal and a
 * newline. Whoever opens it reads the old seed or the new one, whole. The program sees the folder read-only. */
#ifndef HS_SEEDFILE_H
#define HS_SEEDFILE_H

#define HS_SEEDFILE_DIR "/run/hairspring"
/* What it holds until the seed is read, so that a saved machine does not depend on the seeds that are run from it. */
#define HS_SEEDFILE_FIRST "0"

/* Replaces the file `seed` in the open folder dir. 0, or -1 with errno; then the old one is still there. */
int hs_seedfile_put(int dir, const char *seed_text);

#endif
