/* Ready mode (experimental, off unless the image's hs/ folder holds a `ready` file): the program says when it is ready,
 * and reads its seed afterwards. The program writes the line `ready` to the named pipe /dev/hs/ready; the launcher then
 * prints HS_READY (the machine is saved there). After a restore the launcher writes the seed, as decimal digits and a
 * newline, to /dev/hs/seed, for whoever reads that pipe. The pipes live in the private /dev of the program's root, so
 * any process of the program can use them, not one named process. Plain POSIX: built for the guest and for host tests. */
#ifndef HS_READY_H
#define HS_READY_H

#include <stddef.h>

#define HS_READY_DIR "/dev/hs"
#define HS_READY_MODE_FILE "ready"   /* in the archive's hs/ folder; its text is the mode */
#define HS_READY_LINE_MAX 32u        /* a longer line is not a word of ours */
#define HS_READY_PATH_MAX 128u

/* What the writer of the ready pipe said. */
enum {
	HS_WORD_NONE = 0, /* nothing complete yet */
	HS_WORD_READY,    /* the first `ready` line */
	HS_WORD_TWICE,    /* `ready` again */
	HS_WORD_BAD       /* any other line, or a line that is too long */
};

typedef struct {
	char line[HS_READY_LINE_MAX + 1];
	size_t len;
	int seen; /* a `ready` line has been taken */
	int overlong; /* the current line passed the limit; skipped to its newline */
} hs_ready_word;

/* The text of the mode file. Today one mode: the single word `pipe`, with an optional newline. 0 when known, -1 when not. */
int hs_ready_mode_parse(const char *text, size_t n);

void hs_ready_word_init(hs_ready_word *w);

/* Takes bytes written to the ready pipe. Returns the first event in them, in order: HS_WORD_READY for the first `ready`
 * line, then HS_WORD_TWICE for a second, HS_WORD_BAD for anything else. Bytes after an event that is not READY are not
 * looked at. After READY a later call may return TWICE or BAD. */
int hs_ready_word_feed(hs_ready_word *w, const char *buf, size_t n);

/* The 20-digit seed field as the launcher uses it: digits only, zeros stripped from the front, at least one digit kept.
 * out has room for 21 bytes. 0, or -1 when the field is not exactly 20 digits. */
int hs_ready_seed_text(const char *field, char *out);

typedef struct {
	int ready_fd; /* the ready pipe, open for reading and writing so writers never block and it never ends */
	char seed_path[HS_READY_PATH_MAX];
	hs_ready_word word;
} hs_ready_pipes;

/* Makes DIR, DIR/ready and DIR/seed (pipes, mode 0666), and opens the ready pipe. 0, or -1 with errno set. */
int hs_ready_pipes_make(hs_ready_pipes *rp, const char *dir);

/* Reads what is in the ready pipe, without waiting. Returns the event (HS_WORD_*) or -1 with errno set. */
int hs_ready_pipes_poll(hs_ready_pipes *rp);

/* 1 when some process is waiting to read the seed pipe (it has it open for reading), 0 when none, -1 on an error. */
int hs_ready_reader_waiting(const hs_ready_pipes *rp);

/* Writes SEED_TEXT and a newline to the seed pipe, for the reader that is waiting, and closes it, so the reader sees the
 * seed and then the end. 1 when written, 0 when nobody is reading, -1 on an error. */
int hs_ready_offer_seed(const hs_ready_pipes *rp, const char *seed_text);

#endif
