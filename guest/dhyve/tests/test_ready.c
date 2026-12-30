#define _GNU_SOURCE
#include "../src/hs_ready.h"
#include "hs_test.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int feed(hs_ready_word *w, const char *s)
{
	return hs_ready_word_feed(w, s, strlen(s));
}

static void words(void)
{
	hs_ready_word w;
	char big[HS_READY_LINE_MAX * 3];

	hs_ready_word_init(&w);
	CHECK(feed(&w, "") == HS_WORD_NONE);
	CHECK(feed(&w, "rea") == HS_WORD_NONE);
	CHECK(feed(&w, "dy") == HS_WORD_NONE);
	CHECK(feed(&w, "\n") == HS_WORD_READY);
	CHECK(feed(&w, "") == HS_WORD_NONE);
	CHECK(feed(&w, "ready\n") == HS_WORD_TWICE);

	hs_ready_word_init(&w);
	CHECK(feed(&w, "ready\nready\n") == HS_WORD_TWICE); /* both in one write */
	hs_ready_word_init(&w);
	CHECK(feed(&w, "ready\n") == HS_WORD_READY);
	CHECK(feed(&w, "reaDy\n") == HS_WORD_BAD);

	/* anything but exactly the word is nonsense */
	for (const char *bad[] = {"Ready\n", "ready \n", " ready\n", "ready\r\n", "go\n", "\n", "ready2\n", "readyready\n", NULL}, **b = bad; *b; b++) {
		hs_ready_word_init(&w);
		CHECK(feed(&w, *b) == HS_WORD_BAD);
	}
	/* an empty line, or a bad line after good one in the same write */
	hs_ready_word_init(&w);
	CHECK(feed(&w, "nope\nready\n") == HS_WORD_BAD);
	/* a long line with no newline is nonsense without waiting for the newline */
	memset(big, 'x', sizeof(big) - 1);
	big[sizeof(big) - 1] = '\0';
	hs_ready_word_init(&w);
	CHECK(feed(&w, big) == HS_WORD_BAD);
	/* the word split over many tiny writes */
	hs_ready_word_init(&w);
	{
		const char *s = "ready\n";
		int got = HS_WORD_NONE;
		for (size_t i = 0; s[i]; i++)
			got = hs_ready_word_feed(&w, s + i, 1);
		CHECK(got == HS_WORD_READY);
	}
	/* a NUL byte is nonsense */
	hs_ready_word_init(&w);
	CHECK(hs_ready_word_feed(&w, "re\0dy\n", 6) == HS_WORD_BAD);
}

static void mode(void)
{
	CHECK(hs_ready_mode_parse("pipe", 4) == 0);
	CHECK(hs_ready_mode_parse("pipe\n", 5) == 0);
	CHECK(hs_ready_mode_parse("", 0) == -1);
	CHECK(hs_ready_mode_parse("\n", 1) == -1);
	CHECK(hs_ready_mode_parse("pipes\n", 6) == -1);
	CHECK(hs_ready_mode_parse("pipe\n\n", 6) == -1);
	CHECK(hs_ready_mode_parse("pipe x\n", 7) == -1);
	CHECK(hs_ready_mode_parse("Pipe\n", 5) == -1);
	CHECK(hs_ready_mode_parse("pipe\0", 5) == -1);
}

static void seed_text(void)
{
	char out[21];

	CHECK(hs_ready_seed_text("00000000000000000042", out) == 0 && strcmp(out, "42") == 0);
	CHECK(hs_ready_seed_text("00000000000000000000", out) == 0 && strcmp(out, "0") == 0);
	CHECK(hs_ready_seed_text("18446744073709551615", out) == 0 && strcmp(out, "18446744073709551615") == 0);
	CHECK(hs_ready_seed_text("0000000000000000004", out) == -1);   /* 19 */
	CHECK(hs_ready_seed_text("000000000000000000042", out) == -1);  /* 21 */
	CHECK(hs_ready_seed_text("0000000000000000004x", out) == -1);
	CHECK(hs_ready_seed_text("-0000000000000000042", out) == -1);
	CHECK(hs_ready_seed_text("", out) == -1);
}

static void pipes(const char *tmp)
{
	hs_ready_pipes rp;
	char dir[256];
	char path[300];
	struct stat st;
	int w;
	int r;
	char buf[64];
	ssize_t n;

	snprintf(dir, sizeof(dir), "%s/hs", tmp);
	CHECK(hs_ready_pipes_make(&rp, dir) == 0);
	snprintf(path, sizeof(path), "%s/ready", dir);
	CHECK(stat(path, &st) == 0 && S_ISFIFO(st.st_mode) && (st.st_mode & 0777) == 0666);
	snprintf(path, sizeof(path), "%s/seed", dir);
	CHECK(stat(path, &st) == 0 && S_ISFIFO(st.st_mode) && (st.st_mode & 0777) == 0666);

	/* nothing yet */
	CHECK(hs_ready_pipes_poll(&rp) == HS_WORD_NONE);
	/* a writer says ready; its open does not block, and closing it does not end the pipe for us */
	snprintf(path, sizeof(path), "%s/ready", dir);
	w = open(path, O_WRONLY | O_NONBLOCK);
	CHECK(w >= 0);
	CHECK(write(w, "ready\n", 6) == 6);
	CHECK(close(w) == 0);
	CHECK(hs_ready_pipes_poll(&rp) == HS_WORD_READY);
	CHECK(hs_ready_pipes_poll(&rp) == HS_WORD_NONE);
	w = open(path, O_WRONLY | O_NONBLOCK);
	CHECK(w >= 0 && write(w, "ready\n", 6) == 6);
	CHECK(close(w) == 0);
	CHECK(hs_ready_pipes_poll(&rp) == HS_WORD_TWICE);

	/* nobody reads the seed: not waiting, nothing offered */
	CHECK(hs_ready_reader_waiting(&rp) == 0);
	CHECK(hs_ready_offer_seed(&rp, "42") == 0);
	/* a reader waits: seen, and the seed reaches it, then the end */
	snprintf(path, sizeof(path), "%s/seed", dir);
	r = open(path, O_RDONLY | O_NONBLOCK);
	CHECK(r >= 0);
	CHECK(hs_ready_reader_waiting(&rp) == 1);
	CHECK(hs_ready_offer_seed(&rp, "42") == 1);
	n = read(r, buf, sizeof(buf));
	CHECK(n == 3 && memcmp(buf, "42\n", 3) == 0);
	n = read(r, buf, sizeof(buf));
	CHECK(n == 0); /* the end, not a wait */
	CHECK(close(r) == 0);
	/* a second offer finds nobody */
	CHECK(hs_ready_offer_seed(&rp, "42") == 0);
	(void)close(rp.ready_fd);
}

int main(void)
{
	char tmp[] = "/tmp/hs-ready-test.XXXXXX";
	char cmd[300];

	if (mkdtemp(tmp) == NULL) {
		perror("mkdtemp");
		return 1;
	}
	words();
	mode();
	seed_text();
	pipes(tmp);
	snprintf(cmd, sizeof(cmd), "rm -rf '%s'", tmp);
	if (system(cmd) != 0)
		fprintf(stderr, "could not remove %s\n", tmp);
	TEST_DONE("ready");
}
