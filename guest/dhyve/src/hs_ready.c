#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_ready.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

#define READY_WORD "ready"
#define PIPE_MODE 0666

int hs_ready_mode_parse(const char *text, size_t n)
{
	static const char WORD[] = "pipe";
	size_t want = sizeof(WORD) - 1;

	if (n == want + 1 && text[want] == '\n')
		n = want;
	return n == want && memcmp(text, WORD, want) == 0 ? 0 : -1;
}

void hs_ready_word_init(hs_ready_word *w)
{
	memset(w, 0, sizeof(*w));
}

/* One complete line (no newline) as an event. */
static int judge_line(hs_ready_word *w)
{
	int is_word = w->len == sizeof(READY_WORD) - 1 && memcmp(w->line, READY_WORD, w->len) == 0;

	if (!is_word)
		return HS_WORD_BAD;
	if (w->seen)
		return HS_WORD_TWICE;
	w->seen = 1;
	return HS_WORD_READY;
}

int hs_ready_word_feed(hs_ready_word *w, const char *buf, size_t n)
{
	size_t i;
	int event = HS_WORD_NONE;

	for (i = 0; i < n; i++) {
		char c = buf[i];
		int e;

		if (c == '\n') {
			e = judge_line(w);
			w->len = 0;
			if (e != HS_WORD_READY)
				return e;
			event = HS_WORD_READY;
			continue;
		}
		if (c == '\0' || w->len >= HS_READY_LINE_MAX)
			return HS_WORD_BAD;
		w->line[w->len++] = c;
	}
	return event;
}

int hs_ready_seed_text(const char *field, char *out)
{
	size_t n = 0;
	size_t skip = 0;

	for (; field[n] != '\0'; n++)
		if (field[n] < '0' || field[n] > '9')
			return -1;
	if (n != 20)
		return -1;
	while (skip < n - 1 && field[skip] == '0')
		skip++;
	memcpy(out, field + skip, n - skip + 1);
	return 0;
}

static int make_pipe(const char *path)
{
	if (mkfifo(path, PIPE_MODE) != 0)
		return -1;
	return chmod(path, PIPE_MODE); /* the umask is not allowed to narrow it */
}

int hs_ready_pipes_make(hs_ready_pipes *rp, const char *dir)
{
	char ready_path[HS_READY_PATH_MAX];

	if (snprintf(ready_path, sizeof(ready_path), "%s/ready", dir) >= (int)sizeof(ready_path) ||
	    snprintf(rp->seed_path, sizeof(rp->seed_path), "%s/seed", dir) >= (int)sizeof(rp->seed_path)) {
		errno = ENAMETOOLONG;
		return -1;
	}
	hs_ready_word_init(&rp->word);
	rp->ready_fd = -1;
	if (mkdir(dir, 0755) != 0 && errno != EEXIST)
		return -1;
	if (make_pipe(ready_path) != 0 || make_pipe(rp->seed_path) != 0)
		return -1;
	rp->ready_fd = open(ready_path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
	return rp->ready_fd < 0 ? -1 : 0;
}

int hs_ready_pipes_poll(hs_ready_pipes *rp)
{
	char buf[HS_READY_LINE_MAX * 4];
	int event = HS_WORD_NONE;

	for (;;) {
		ssize_t r = read(rp->ready_fd, buf, sizeof(buf));
		int e;

		if (r < 0 && errno == EINTR)
			continue;
		if (r < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
			return event;
		if (r <= 0)
			return -1;
		e = hs_ready_word_feed(&rp->word, buf, (size_t)r);
		if (e == HS_WORD_TWICE || e == HS_WORD_BAD)
			return e;
		if (e == HS_WORD_READY)
			event = e;
	}
}

/* Opens the seed pipe for writing without waiting: it succeeds only while a reader has it open. */
static int open_for_reader(const hs_ready_pipes *rp)
{
	int fd = open(rp->seed_path, O_WRONLY | O_NONBLOCK | O_CLOEXEC);

	if (fd < 0 && errno != ENXIO)
		return -2;
	return fd;
}

int hs_ready_reader_waiting(const hs_ready_pipes *rp)
{
	int fd = open_for_reader(rp);

	if (fd == -2)
		return -1;
	if (fd < 0)
		return 0;
	return close(fd) == 0 ? 1 : -1;
}

int hs_ready_offer_seed(const hs_ready_pipes *rp, const char *seed_text)
{
	char line[32];
	int n = snprintf(line, sizeof(line), "%s\n", seed_text);
	int fd = open_for_reader(rp);
	ssize_t w;

	if (fd == -2 || n <= 0 || (size_t)n >= sizeof(line))
		return -1;
	if (fd < 0)
		return 0;
	w = write(fd, line, (size_t)n);
	if (close(fd) != 0 || w != n)
		return -1;
	return 1;
}
