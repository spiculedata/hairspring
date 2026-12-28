#include "../src/hs_frame.h"
#include "hs_test.h"

#include <stdlib.h>
#include <string.h>

#define MAXFR 4096
typedef struct {
	char text[MAXFR][HS_FRAME_MAX + 1];
	size_t len[MAXFR];
	size_t n;
} frames;

static void collect(void *ctx, const char *frame, size_t len)
{
	frames *f = ctx;

	if (f->n < MAXFR && len <= HS_FRAME_MAX) {
		memcpy(f->text[f->n], frame, len);
		f->text[f->n][len] = '\0';
		f->len[f->n] = len;
		f->n++;
	}
}

/* The host's job in miniature: join frames per tag, decode, split into logical lines. Returns the byte count of the
 * rebuilt output for tag, each logical line followed by LF. -1 on a malformed frame or a dangling continuation. */
static long rebuild(const frames *f, char want, unsigned char *out, size_t cap)
{
	size_t i;
	size_t o = 0;
	int open = 0;

	for (i = 0; i < f->n; i++) {
		char tag;
		int cont;
		size_t n;

		if (o + HS_FRAME_TEXT_MAX + 1 > cap)
			return -1;
		if (hs_frame_decode(f->text[i], f->len[i], &tag, &cont, out + o, cap - o, &n) != 0)
			return -1;
		if (tag != want)
			continue;
		o += n;
		if (cont) {
			open = 1;
			continue;
		}
		out[o++] = '\n';
		open = 0;
	}
	return open ? -1 : (long)o;
}

static unsigned char g_out[1 << 20];

static void encode_all(char tag, const unsigned char *raw, size_t n, size_t step, frames *f)
{
	hs_lines l;
	size_t i;

	f->n = 0;
	hs_lines_init(&l, tag, collect, f);
	for (i = 0; i < n; i += step)
		hs_lines_feed(&l, raw + i, (n - i < step) ? n - i : step);
	hs_lines_finish(&l);
}

static void roundtrip(const unsigned char *raw, size_t n, int add_lf, const char *why)
{
	static frames f;
	long got;
	size_t i;
	size_t want_n = n + (add_lf ? 1 : 0);
	unsigned char *want = malloc(want_n + 1);

	memcpy(want, raw, n);
	if (add_lf)
		want[n] = '\n';
	encode_all('O', raw, n, 1000000, &f);
	got = rebuild(&f, 'O', g_out, sizeof(g_out));
	if (!(got == (long)want_n && memcmp(g_out, want, want_n) == 0))
		fprintf(stderr, "roundtrip mismatch: %s (got %ld want %zu)\n", why, got, want_n);
	CHECK(got == (long)want_n && memcmp(g_out, want, want_n) == 0);
	for (i = 0; i < f.n; i++) {
		CHECK(f.len[i] <= HS_FRAME_MAX);
		CHECK(strstr(f.text[i], "HS_READY") == NULL);
		CHECK(strncmp(f.text[i], "HS_", 3) != 0); /* never looks like an unframed marker line */
		CHECK(f.text[i][0] == 'O');
		CHECK(strchr(f.text[i], '\r') == NULL && strchr(f.text[i], '\n') == NULL);
	}
	free(want);
}

int main(void)
{
	static frames f;
	static frames g;
	static unsigned char raw[32768];
	size_t i;
	long got;

	/* plain lines, empty line, no final newline */
	roundtrip((const unsigned char *)"hello\nworld\n", 12, 0, "two lines");
	roundtrip((const unsigned char *)"\n\n", 2, 0, "empty lines");
	roundtrip((const unsigned char *)"tail", 4, 1, "no final newline is written as a line");
	roundtrip((const unsigned char *)"", 0, 0, "no bytes");
	encode_all('O', (const unsigned char *)"", 0, 1, &f);
	CHECK(f.n == 0); /* nothing pending: no frame */
	encode_all('E', (const unsigned char *)"x\n", 2, 1, &f);
	CHECK(f.n == 1 && strcmp(f.text[0], "E x") == 0);
	encode_all('O', (const unsigned char *)"\n", 1, 1, &f);
	CHECK(f.n == 1 && strcmp(f.text[0], "O ") == 0);

	/* NUL, CR, other control bytes, high bytes, backslash, tab */
	{
		const unsigned char odd[] = {'a', 0, 'b', '\r', 'c', 0x1b, 0xff, 0x80, '\\', 'x', '4', '1', '\t', 'z', '\n'};
		roundtrip(odd, sizeof(odd), 0, "odd bytes");
		encode_all('O', odd, sizeof(odd), 1, &f);
		CHECK(f.n == 1);
		CHECK(strcmp(f.text[0], "O a\\x00b\\x0dc\\x1b\\xff\\x80\\\\x41\tz") == 0);
		CHECK(strstr(f.text[0], "\\\\x41") != NULL);
		CHECK(strchr(f.text[0], '\0') == f.text[0] + f.len[0]);
	}

	/* a 4,096-byte line (the event line limit) survives, in more than one frame, and each frame is bounded */
	memset(raw, 'k', 4096);
	raw[4095] = '\n';
	roundtrip(raw, 4096, 0, "4096 byte line with LF");
	memset(raw, 'k', 4096);
	encode_all('E', raw, 4096, 4096, &f);
	CHECK(f.n == 3);
	CHECK(f.len[0] == 3 + 2000 && f.text[0][1] == '+');
	CHECK(f.len[1] == 3 + 2000 && f.text[1][1] == '+');
	CHECK(f.len[2] == 2 + 96 && f.text[2][1] == ' ');
	/* the same line with escapes (4 bytes each): 4096 NULs -> 16384 encoded bytes in 9 frames */
	memset(raw, 0, 4096);
	raw[4095] = '\n';
	roundtrip(raw, 4096, 0, "4096 NULs");

	/* a frame boundary never falls inside an escape: 1999 plain bytes then a NUL (4 encoded bytes) */
	memset(raw, 'a', 1999);
	raw[1999] = 0;
	raw[2000] = 'b';
	raw[2001] = '\n';
	encode_all('O', raw, 2002, 2002, &f);
	CHECK(f.n == 2);
	CHECK(f.len[0] == 3 + 1999); /* the escape moved whole to the next frame */
	CHECK(strncmp(f.text[1], "O ", 2) == 0 && strcmp(f.text[1], "O \\x00b") == 0);
	roundtrip(raw, 2002, 0, "escape at the boundary");
	/* every frame decodes by itself (no frame ends inside an escape) */
	for (i = 0; i < f.n; i++) {
		char tag;
		int cont;
		size_t n;
		unsigned char tmp[HS_FRAME_TEXT_MAX + 4];
		CHECK(hs_frame_decode(f.text[i], f.len[i], &tag, &cont, tmp, sizeof(tmp), &n) == 0);
	}
	/* a decoder rejects a split escape, a lone backslash, a bad escape and a bad prefix */
	{
		unsigned char tmp[64];
		size_t n;
		char tag;
		int cont;
		CHECK(hs_frame_decode("O+ ab\\x0", 8, &tag, &cont, tmp, sizeof(tmp), &n) == -1);
		CHECK(hs_frame_decode("O+ ab\\", 6, &tag, &cont, tmp, sizeof(tmp), &n) == -1);
		CHECK(hs_frame_decode("O \\q", 4, &tag, &cont, tmp, sizeof(tmp), &n) == -1);
		CHECK(hs_frame_decode("O \\xzz", 6, &tag, &cont, tmp, sizeof(tmp), &n) == -1);
		CHECK(hs_frame_decode("X abc", 5, &tag, &cont, tmp, sizeof(tmp), &n) == -1);
		CHECK(hs_frame_decode("Oabc", 4, &tag, &cont, tmp, sizeof(tmp), &n) == -1);
		CHECK(hs_frame_decode("O", 1, &tag, &cont, tmp, sizeof(tmp), &n) == 0 && n == 0 && cont == 0);
		CHECK(hs_frame_decode("E+", 2, &tag, &cont, tmp, sizeof(tmp), &n) == 0 && n == 0 && cont == 1 && tag == 'E');
		CHECK(hs_frame_decode("O abcdef", 8, &tag, &cont, tmp, 3, &n) == -1); /* does not fit */
	}

	/* feeding in any split gives the same frames as feeding whole: one byte, 3 bytes, 7 bytes */
	{
		const char *text = "line one\nsecond \\ line with \xff and \x01\n\nHS_READY here\nno newline at end";
		size_t tl = strlen(text);
		size_t steps[] = {1, 3, 7, 4096};
		size_t s;

		encode_all('O', (const unsigned char *)text, tl, tl, &g);
		for (s = 0; s < 4; s++) {
			encode_all('O', (const unsigned char *)text, tl, steps[s], &f);
			CHECK(f.n == g.n);
			for (i = 0; i < f.n && i < g.n; i++)
				CHECK(f.len[i] == g.len[i] && memcmp(f.text[i], g.text[i], f.len[i]) == 0);
		}
	}

	/* HS_READY anywhere: start, middle, end, repeated, glued, with a leading underscore, in a long line */
	{
		const char *cases[] = {"HS_READY\n", "xx HS_READY yy\n", "end HS_READY\n", "HS_READYHS_READY\n",
				       "HS__READY HS_READ HS_READY_ _HS_READY\n", "A HS_READY HS_EXIT 0 0\n"};
		size_t c;

		for (c = 0; c < sizeof(cases) / sizeof(cases[0]); c++) {
			encode_all('O', (const unsigned char *)cases[c], strlen(cases[c]), 100, &f);
			CHECK(f.n >= 1);
			for (i = 0; i < f.n; i++)
				CHECK(strstr(f.text[i], "HS_READY") == NULL);
			roundtrip((const unsigned char *)cases[c], strlen(cases[c]), 0, cases[c]);
		}
		/* near the cut points: HS_READY straddling 2000 encoded bytes must still not appear in any frame */
		for (c = 1990; c <= 2000; c++) {
			memset(raw, 'a', c);
			memcpy(raw + c, "HS_READY\n", 9);
			roundtrip(raw, c + 9, 0, "HS_READY near the frame cut");
		}
		/* and across the raw chunk limit */
		for (c = HS_LINE_RAW_MAX - 8; c <= HS_LINE_RAW_MAX; c++) {
			memset(raw, 'a', c);
			memcpy(raw + c, "HS_READY\n", 9);
			roundtrip(raw, c + 9, 0, "HS_READY near the raw chunk limit");
		}
	}

	/* a forged HS_EXIT line, and lines that try to look like frames, stay framed text */
	{
		const char *forged = "HS_EXIT 0 0\nO fake\nE+ fake\nHS_LAUNCH_FAIL x 1\n";
		roundtrip((const unsigned char *)forged, strlen(forged), 0, "forged markers");
		encode_all('O', (const unsigned char *)forged, strlen(forged), 5, &f);
		CHECK(f.n == 4);
		CHECK(strcmp(f.text[0], "O HS_EXIT 0 0") == 0);
		for (i = 0; i < f.n; i++)
			CHECK(f.text[i][0] == 'O' && strncmp(f.text[i], "HS_", 3) != 0);
	}

	/* a line longer than the raw chunk limit is continued and ends with an empty final frame when LF lands on the edge */
	memset(raw, 'm', HS_LINE_RAW_MAX);
	raw[HS_LINE_RAW_MAX] = '\n';
	roundtrip(raw, HS_LINE_RAW_MAX + 1, 0, "LF exactly after the raw limit");
	memset(raw, 'm', 3 * HS_LINE_RAW_MAX + 17);
	roundtrip(raw, 3 * HS_LINE_RAW_MAX + 17, 1, "long line, no LF, ends at EOF");
	memset(raw, 'm', HS_LINE_RAW_MAX);
	encode_all('O', raw, HS_LINE_RAW_MAX, HS_LINE_RAW_MAX, &f);
	got = rebuild(&f, 'O', g_out, sizeof(g_out));
	CHECK(got == (long)HS_LINE_RAW_MAX + 1); /* EOF at the edge: the empty final frame closes the line */

	/* both tags interleaved in one console log are told apart */
	{
		hs_lines lo, le;
		static frames both;
		both.n = 0;
		hs_lines_init(&lo, 'O', collect, &both);
		hs_lines_init(&le, 'E', collect, &both);
		hs_lines_feed(&lo, (const unsigned char *)"out1\n", 5);
		hs_lines_feed(&le, (const unsigned char *)"err1\n", 5);
		hs_lines_feed(&lo, (const unsigned char *)"out2", 4);
		hs_lines_finish(&lo);
		hs_lines_finish(&le);
		got = rebuild(&both, 'O', g_out, sizeof(g_out));
		CHECK(got == 10 && memcmp(g_out, "out1\nout2\n", 10) == 0);
		got = rebuild(&both, 'E', g_out, sizeof(g_out));
		CHECK(got == 5 && memcmp(g_out, "err1\n", 5) == 0);
	}

	TEST_DONE("test_frame");
}
