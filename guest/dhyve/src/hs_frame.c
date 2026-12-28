#include "hs_frame.h"

#include <string.h>

static const char HEX[] = "0123456789abcdef";
static const char READY[] = "HS_READY";
#define READY_LEN 8u

/* Encode raw[i] into unit (up to 4 bytes), return its length. */
static size_t unit_for(const unsigned char *raw, size_t n, size_t i, char *unit)
{
	unsigned char b = raw[i];

	if (b == '\\') {
		unit[0] = '\\';
		unit[1] = '\\';
		return 2;
	}
	if (b == '_' && i >= 2 && i - 2 + READY_LEN <= n && memcmp(raw + i - 2, READY, READY_LEN) == 0) {
		memcpy(unit, "\\x5f", 4);
		return 4;
	}
	if (b == '\t' || (b >= 0x20 && b <= 0x7e)) {
		unit[0] = (char)b;
		return 1;
	}
	unit[0] = '\\';
	unit[1] = 'x';
	unit[2] = HEX[b >> 4];
	unit[3] = HEX[b & 15];
	return 4;
}

void hs_frame_encode(char tag, const unsigned char *raw, size_t n, int cont, hs_emit_fn emit, void *ctx)
{
	char frame[HS_FRAME_MAX + 1];
	size_t text = 0; /* encoded bytes in the frame so far */
	size_t i;
	int pending = 0; /* the frame holds text, or is the empty final frame */

	if (n == 0 && cont)
		return;
	for (i = 0; i < n; i++) {
		char unit[4];
		size_t ulen = unit_for(raw, n, i, unit);

		if (text + ulen > HS_FRAME_TEXT_MAX) {
			frame[0] = tag;
			frame[1] = '+';
			frame[2] = ' ';
			/* text starts at offset 3; the text of this frame was written there */
			emit(ctx, frame, 3 + text);
			text = 0;
		}
		memcpy(frame + 3 + text, unit, ulen);
		text += ulen;
		pending = 1;
	}
	/* Frames carry "X+ " or "X " in front. Build the final frame from the text held at offset 3. */
	if (pending || n == 0) {
		char out[HS_FRAME_MAX + 1];
		size_t head = 0;

		out[head++] = tag;
		if (cont)
			out[head++] = '+';
		out[head++] = ' ';
		memcpy(out + head, frame + 3, text);
		emit(ctx, out, head + text);
	}
}

void hs_lines_init(hs_lines *l, char tag, hs_emit_fn emit, void *ctx)
{
	l->tag = tag;
	l->n = 0;
	l->open = 0;
	l->emit = emit;
	l->ctx = ctx;
}

void hs_lines_feed(hs_lines *l, const unsigned char *data, size_t n)
{
	size_t i;

	for (i = 0; i < n; i++) {
		if (data[i] == '\n') {
			hs_frame_encode(l->tag, l->buf, l->n, 0, l->emit, l->ctx);
			l->n = 0;
			l->open = 0;
			continue;
		}
		l->buf[l->n++] = data[i];
		if (l->n == HS_LINE_RAW_MAX) {
			hs_frame_encode(l->tag, l->buf, l->n, 1, l->emit, l->ctx);
			l->n = 0;
			l->open = 1;
		}
	}
}

void hs_lines_finish(hs_lines *l)
{
	if (l->n == 0 && !l->open)
		return;
	hs_frame_encode(l->tag, l->buf, l->n, 0, l->emit, l->ctx);
	l->n = 0;
	l->open = 0;
}

static int hex_val(char c)
{
	if (c >= '0' && c <= '9')
		return c - '0';
	if (c >= 'a' && c <= 'f')
		return c - 'a' + 10;
	if (c >= 'A' && c <= 'F')
		return c - 'A' + 10;
	return -1;
}

int hs_frame_decode(const char *frame, size_t len, char *tag, int *cont, unsigned char *out, size_t cap, size_t *outn)
{
	size_t i;
	size_t o = 0;

	if (len < 1 || (frame[0] != 'O' && frame[0] != 'E'))
		return -1;
	*tag = frame[0];
	if (len > 1 && frame[1] == '+') {
		*cont = 1;
		i = 2;
	} else {
		*cont = 0;
		i = 1;
	}
	if (i < len) {
		if (frame[i] != ' ')
			return -1;
		i++;
	}
	while (i < len) {
		unsigned char b;

		if (o >= cap)
			return -1;
		if (frame[i] != '\\') {
			b = (unsigned char)frame[i++];
		} else if (i + 1 < len && frame[i + 1] == '\\') {
			b = '\\';
			i += 2;
		} else if (i + 3 < len && frame[i + 1] == 'x' && hex_val(frame[i + 2]) >= 0 && hex_val(frame[i + 3]) >= 0) {
			b = (unsigned char)(hex_val(frame[i + 2]) * 16 + hex_val(frame[i + 3]));
			i += 4;
		} else {
			return -1;
		}
		out[o++] = b;
	}
	*outn = o;
	return 0;
}
