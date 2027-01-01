/* The command or the file a restored machine was asked for. See hs_ask_run.h. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_ask_run.h"

#include "hs_ask.h"
#include "hs_console.h"
#include "hs_frame.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define READ_CHUNK 4096
#define READS_MAX 16         /* chunks one turn reads from one pipe, so that the time limit is looked at */
#define TICK_NS 100000000LL  /* the longest sleep */
#define QUIET_NS 100000000LL /* after the kill: a pipe that says nothing for so long is given up on */
#define NO_MAGIC_LINKS 0x02u /* RESOLVE_NO_MAGICLINKS: /proc/<pid>/root leads out of the program's root */

/* What openat2 takes (linux/openat2.h, which musl does not have). */
struct how {
	uint64_t flags;
	uint64_t mode;
	uint64_t resolve;
};

typedef struct {
	int fd[2];
	hs_lines lines[2];
	size_t left; /* bytes it may still write */
	size_t taken;
	int cut;
} answer;

static hs_ask g_ask;
static char g_text[HS_ASK_BYTES + 1];
static answer g_answer;
static int g_asked; /* 1 a request, -1 one that cannot be read */

static long long now_ns(void)
{
	struct timespec ts;

	if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0)
		return 0;
	return (long long)ts.tv_sec * 1000000000LL + ts.tv_nsec;
}

static int fail(const char *what, int err)
{
	char line[64];

	(void)kill(-1, SIGKILL);
	(void)snprintf(line, sizeof(line), "HS_ASK_FAIL %s %d", what, err);
	say(line);
	return RC_FAIL;
}

static int end(int code, int sig, size_t bytes, int cut, int late)
{
	char line[96];

	(void)snprintf(line, sizeof(line), "HS_ASK_END %d %d %zu %d %d", code, sig, bytes, cut, late);
	say(line);
	return 0;
}

/* ---- a command ---- */

static void emit(void *ctx, const char *frame, size_t len)
{
	char line[HS_FRAME_MAX + 8];
	int head = 1;

	(void)ctx;
	line[0] = frame[0];
	if (g_ask.service >= 0)
		head = snprintf(line, 8, "%c%d", frame[0], g_ask.service);
	memcpy(line + head, frame + 1, len - 1);
	line[(size_t)head + len - 1] = '\n';
	(void)write_all(1, line, (size_t)head + len);
}

/* Reads what is there. What is over the limit is read too and dropped: the command goes on, and its exit code is still known. */
static void take(answer *a, int which)
{
	unsigned char buf[READ_CHUNK];
	int i;

	for (i = 0; i < READS_MAX && a->fd[which] >= 0; i++) {
		ssize_t r = read(a->fd[which], buf, sizeof(buf));
		size_t keep;

		if (r < 0 && (errno == EINTR || errno == EAGAIN))
			return;
		if (r <= 0) {
			(void)close(a->fd[which]);
			a->fd[which] = -1;
			return;
		}
		keep = (size_t)r > a->left ? a->left : (size_t)r;
		if (keep < (size_t)r)
			a->cut = 1;
		if (keep > 0)
			hs_lines_feed(&a->lines[which], buf, keep);
		a->left -= keep;
		a->taken += keep;
	}
}

/* Waits up to ns for anything from the command or the programs. 1 when there was. */
static int turn(answer *a, const hs_ask_guest *g, long long ns)
{
	struct pollfd pf[2 + HS_ASK_FDS_MAX];
	int others[HS_ASK_FDS_MAX];
	int count = g->pipes(others, HS_ASK_FDS_MAX);
	int theirs = 0;
	struct timespec ts = {(time_t)(ns / 1000000000LL), (long)(ns % 1000000000LL)};
	int i;

	for (i = 0; i < 2 + count; i++) {
		pf[i].fd = i < 2 ? a->fd[i] : others[i - 2];
		pf[i].events = POLLIN;
		pf[i].revents = 0;
	}
	if (ppoll(pf, (nfds_t)(2 + count), &ts, g->mask) <= 0)
		return 0;
	for (i = 0; i < 2; i++)
		if (pf[i].revents != 0)
			take(a, i);
	for (i = 2; i < 2 + count; i++)
		theirs |= pf[i].revents != 0;
	if (theirs)
		g->pump();
	return 1;
}

static int run_command(const hs_ask_guest *g)
{
	answer *a = &g_answer;
	long long until = now_ns() + (long long)g_ask.time_ms * 1000000LL;
	int outp[2];
	int errp[2];
	int failp[2];
	hs_ask_word word;
	int status = 0;
	int late = 0;
	ssize_t r;
	pid_t pid;

	if (pipe2(outp, O_CLOEXEC) != 0 || pipe2(errp, O_CLOEXEC) != 0 || pipe2(failp, O_CLOEXEC) != 0)
		return fail("pipe", errno);
	pid = g->start(g_ask.service, g_ask.argv, outp[1], errp[1], failp[1]);
	if (pid < 0)
		return fail(errno == ESRCH ? "gone" : errno == EBUSY ? "held" : "fork", errno);
	(void)close(outp[1]);
	(void)close(errp[1]);
	(void)close(failp[1]);
	if (fcntl(outp[0], F_SETFL, O_NONBLOCK) != 0 || fcntl(errp[0], F_SETFL, O_NONBLOCK) != 0)
		return fail("pipe", errno);
	do {
		r = read(failp[0], &word, sizeof(word));
	} while (r < 0 && errno == EINTR);
	(void)close(failp[0]);
	if (r != 0) {
		word.stage[sizeof(word.stage) - 1] = '\0';
		return r == (ssize_t)sizeof(word) ? fail(word.stage, word.err) : fail("start", EIO);
	}

	a->fd[0] = outp[0];
	a->fd[1] = errp[0];
	a->left = g_ask.limit;
	hs_lines_init(&a->lines[0], 'A', emit, NULL);
	hs_lines_init(&a->lines[1], 'B', emit, NULL);
	for (;;) {
		pid_t w = waitpid(pid, &status, WNOHANG);
		long long left;

		if (w == pid)
			break;
		if (w < 0 && errno != EINTR)
			return fail("wait", errno);
		left = until - now_ns();
		if (left <= 0) {
			late = 1;
			break;
		}
		(void)turn(a, g, left < TICK_NS ? left : TICK_NS);
	}
	/* All that is left goes with it, also what the command started and left behind. */
	(void)kill(-1, SIGKILL);
	if (late && waitpid(pid, &status, 0) != pid)
		return fail("wait", errno);
	while (a->fd[0] >= 0 || a->fd[1] >= 0)
		if (!turn(a, g, QUIET_NS))
			break;
	hs_lines_finish(&a->lines[0]);
	hs_lines_finish(&a->lines[1]);
	return end(WIFEXITED(status) ? WEXITSTATUS(status) : 0, WIFSIGNALED(status) ? WTERMSIG(status) : 0, a->taken, a->cut, late);
}

/* ---- a file ---- */

static int not_read(hs_ask_word *w, const char *stage, int err)
{
	memset(w, 0, sizeof(*w));
	(void)snprintf(w->stage, sizeof(w->stage), "%s", stage);
	w->err = err;
	return -1;
}

/* Sends the file. 0 and *total, or -1 and *w. */
static int read_out(size_t *sent, hs_ask_word *w)
{
	/* The last part of the path must not be a link; links on the way stay inside the program's root, which is ours too. */
	struct how how = {O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK | O_NOCTTY, 0, NO_MAGIC_LINKS};
	long long until = now_ns() + (long long)g_ask.time_ms * 1000000LL;
	unsigned char raw[HS_ASK_B64_RAW];
	char line[2 + HS_ASK_B64_MAX + 1] = "F ";
	struct stat st;
	size_t total = 0;
	int fd;

	/* A device is never opened: opening one can do something. */
	fd = (int)syscall(SYS_openat2, AT_FDCWD, g_ask.path,
			  &(struct how){O_PATH | O_CLOEXEC | O_NOFOLLOW, 0, NO_MAGIC_LINKS}, sizeof(how));
	if (fd < 0)
		return not_read(w, "open", errno);
	if (fstat(fd, &st) != 0)
		return not_read(w, "open", errno);
	(void)close(fd);
	if (!S_ISREG(st.st_mode))
		return not_read(w, "type", S_ISLNK(st.st_mode) ? ELOOP : S_ISDIR(st.st_mode) ? EISDIR : EINVAL);
	if ((unsigned long long)st.st_size > g_ask.limit)
		return not_read(w, "size", EFBIG);
	fd = (int)syscall(SYS_openat2, AT_FDCWD, g_ask.path, &how, sizeof(how));
	if (fd < 0)
		return not_read(w, "open", errno);
	for (;;) {
		size_t have = 0;
		size_t n;

		while (have < sizeof(raw)) {
			ssize_t r = read(fd, raw + have, sizeof(raw) - have);

			if (r < 0 && errno == EINTR)
				continue;
			if (r < 0)
				return not_read(w, "read", errno);
			if (r == 0)
				break;
			have += (size_t)r;
		}
		if (have == 0)
			break;
		total += have;
		if (total > g_ask.limit) /* a file of /proc says that it is empty */
			return not_read(w, "size", EFBIG);
		if (now_ns() > until)
			return not_read(w, "time", ETIMEDOUT);
		hs_ask_base64(raw, have, line + 2);
		n = strlen(line);
		line[n] = '\n';
		if (write_all(1, line, n + 1) != 0)
			return not_read(w, "write", errno);
		if (have < sizeof(raw))
			break;
	}
	(void)close(fd);
	*sent = total;
	return 0;
}

/* The same in the place of a service, which only a process of its own can go to. */
static int read_there(const hs_ask_guest *g, size_t *sent, hs_ask_word *w)
{
	struct {
		size_t sent;
		hs_ask_word word;
	} told;
	int p[2];
	ssize_t r;
	pid_t pid;

	if (pipe2(p, O_CLOEXEC) != 0)
		return not_read(w, "pipe", errno);
	pid = fork();
	if (pid < 0)
		return not_read(w, "fork", errno);
	if (pid == 0) {
		memset(&told, 0, sizeof(told));
		if (g->enter(g_ask.service) != 0)
			(void)not_read(&told.word, errno == ESRCH ? "gone" : "enter", errno);
		else
			(void)read_out(&told.sent, &told.word);
		_exit(write(p[1], &told, sizeof(told)) == (ssize_t)sizeof(told) ? 0 : 1);
	}
	(void)close(p[1]);
	do {
		r = read(p[0], &told, sizeof(told));
	} while (r < 0 && errno == EINTR);
	(void)close(p[0]);
	if (r != (ssize_t)sizeof(told))
		return not_read(w, "read", EIO);
	*sent = told.sent;
	*w = told.word;
	return w->stage[0] != '\0' ? -1 : 0;
}

static int send_file(const hs_ask_guest *g)
{
	hs_ask_word w;
	size_t sent = 0;

	/* Nothing changes the file while it is read. */
	if (kill(-1, SIGSTOP) != 0 && errno != ESRCH)
		return fail("stop", errno);
	if ((g->enter != NULL ? read_there(g, &sent, &w) : read_out(&sent, &w)) != 0)
		return fail(w.stage, w.err);
	(void)kill(-1, SIGKILL);
	return end(0, 0, sent, 0, 0);
}

int hs_ask_fetch(const struct hs_ops *ops)
{
	g_asked = hs_ask_read(ops, g_text);
	return g_asked;
}

int hs_ask_serve(const hs_ask_guest *g)
{
	if (g_asked < 0 || hs_ask_parse(g_text, &g_ask) != 0)
		return fail("request", EINVAL);
	if (g->nservices == 0 ? g_ask.service >= 0 : g_ask.service < 0 || g_ask.service >= g->nservices)
		return fail("service", EINVAL);
	return g_ask.path != NULL ? send_file(g) : run_command(g);
}
