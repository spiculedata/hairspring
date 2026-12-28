/* Output framing: the program's bytes become console lines "O <text>" or "E <text>".
 * A frame that continues on the next frame of the same tag is "O+ <text>" or "E+ <text>".
 * Text is escaped: "\\" for a backslash, "\xNN" (lower-case hex) for every byte outside 0x20..0x7e except tab,
 * and "\x5f" for the "_" of any "HS_READY" inside one chunk. At most HS_FRAME_TEXT_MAX encoded bytes per frame, and
 * an escape is never split between frames. Pure C: built for the guest and for host unit tests. */
#ifndef HS_FRAME_H
#define HS_FRAME_H

#include <stddef.h>

#define HS_FRAME_TEXT_MAX 2000
#define HS_FRAME_MAX (3 + HS_FRAME_TEXT_MAX) /* "E+ " plus text, no newline */
#define HS_LINE_RAW_MAX 8192                 /* raw bytes held before a line is flushed as a continued chunk */

/* Called once per frame with the frame text, no newline. */
typedef void (*hs_emit_fn)(void *ctx, const char *frame, size_t len);

/* Encode one chunk as a logical line (or a part of one when cont is non-zero). An empty chunk that does not continue
 * gives one frame with empty text. An empty chunk that continues gives nothing. */
void hs_frame_encode(char tag, const unsigned char *raw, size_t n, int cont, hs_emit_fn emit, void *ctx);

typedef struct {
	char tag;
	size_t n;
	int open; /* a chunk of the current logical line has already been flushed with cont */
	hs_emit_fn emit;
	void *ctx;
	unsigned char buf[HS_LINE_RAW_MAX];
} hs_lines;

void hs_lines_init(hs_lines *l, char tag, hs_emit_fn emit, void *ctx);
/* Feed bytes in any split. Every LF ends a logical line. */
void hs_lines_feed(hs_lines *l, const unsigned char *data, size_t n);
/* End of stream: a final line with no LF is written as a line; nothing is written when no bytes are pending. */
void hs_lines_finish(hs_lines *l);

/* Reference decoder (the host has its own). Parses one frame into a tag, a continues flag and the raw bytes.
 * Returns 0, or -1 for a bad prefix, a bad or cut escape, or text that does not fit in cap. */
int hs_frame_decode(const char *frame, size_t len, char *tag, int *cont, unsigned char *out, size_t cap, size_t *outn);

#endif
