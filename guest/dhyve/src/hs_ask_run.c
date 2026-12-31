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
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/io.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define READ_CHUNK 4096
#define READS_MAX 16         /* chunks one turn reads from one pipe, so that the time limit is looked at */
#define QUIET_NS 100000000LL /* after the kill: a pipe that says nothing for so long is given up on */
#define NO_MAGIC_LINKS 0x02u /* RESOLVE_NO_MAGICLINKS: /proc/<pid>/root leads out of the program's root */

extern char **environ;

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
	char line[HS_FRAME_MAX + 2];

	(void)ctx;
	memcpy(line, frame, len);
	line[len] = '\n';
	(void)write_all(1, line, len + 1);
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

/* Waits up to ns for anything from the command or the program. 1 when there was. */
static int turn(answer *a, pipes *pp, long long ns, const sigset_t *mask)
{
	struct pollfd pf[4];
	struct timespec ts = {(time_t)(ns / 1000000000LL), (long)(ns % 1000000000LL)};
	int i;

	for (i = 0; i < 4; i++) {
		pf[i].fd = i < 2 ? a->fd[i] : pp->fd[i - 2];
		pf[i].events = POLLIN;
		pf[i].revents = 0;
	}
	if (ppoll(pf, 4, &ts, mask) <= 0)
		return 0;
	for (i = 0; i < 2; i++)
		if (pf[i].revents != 0)
			take(a, i);
	if (pf[2].revents != 0 || pf[3].revents != 0)
		(void)wait_and_pump(pp, 0, mask);
	return 1;
}

enum { AT_SETUP = 1, AT_CWD, AT_EXEC };
static const char *const AT_NAME[] = {"?", "setup", "cwd", "exec"};

static void give_up(int fd, int at)
{
	int rec[2] = {at, errno};

	(void)!write(fd, rec, sizeof(rec));
	_exit(127);
}

/* The command's own process: no I/O ports, the ordinary scheduling, a session of its own, the program's folder and environment.
 * A name without a slash is looked for in the program's PATH. */
static void become(int out, int err, int failp, char **envp, const char *cwd, const sigset_t *orig)
{
	struct sched_param ordinary = {0};
	int devnull = open("/dev/null", O_RDONLY | O_CLOEXEC);

	if (devnull < 0 || dup2(devnull, 0) < 0 || dup2(out, 1) < 0 || dup2(err, 2) < 0)
		give_up(failp, AT_SETUP);
	if (iopl(0) != 0 || syscall(SYS_sched_setscheduler, 0, SCHED_OTHER, &ordinary) != 0 || setsid() < 0)
		give_up(failp, AT_SETUP);
	if (sigprocmask(SIG_SETMASK, orig, NULL) != 0)
		give_up(failp, AT_SETUP);
	if (chdir(cwd) != 0)
		give_up(failp, AT_CWD);
	environ = envp;
	(void)execvp(g_ask.argv[0], g_ask.argv);
	give_up(failp, AT_EXEC);
}

static int run_command(pipes *pp, char **envp, const char *cwd, const sigset_t *orig)
{
	answer *a = &g_answer;
	long long until = now_ns() + (long long)g_ask.time_ms * 1000000LL;
	int outp[2];
	int errp[2];
	int failp[2];
	int rec[2];
	int status = 0;
	int late = 0;
	ssize_t r;
	pid_t pid;

	if (pipe2(outp, O_CLOEXEC) != 0 || pipe2(errp, O_CLOEXEC) != 0 || pipe2(failp, O_CLOEXEC) != 0)
		return fail("pipe", errno);
	pid = fork();
	if (pid < 0)
		return fail("fork", errno);
	if (pid == 0)
		become(outp[1], errp[1], failp[1], envp, cwd, orig);
	(void)close(outp[1]);
	(void)close(errp[1]);
	(void)close(failp[1]);
	if (fcntl(outp[0], F_SETFL, O_NONBLOCK) != 0 || fcntl(errp[0], F_SETFL, O_NONBLOCK) != 0)
		return fail("pipe", errno);
	do {
		r = read(failp[0], rec, sizeof(rec));
	} while (r < 0 && errno == EINTR);
	(void)close(failp[0]);
	if (r == (ssize_t)sizeof(rec))
		return fail(AT_NAME[rec[0] >= AT_SETUP && rec[0] <= AT_EXEC ? rec[0] : 0], rec[1]);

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
		(void)turn(a, pp, left < POLL_TICK_NS ? left : POLL_TICK_NS, orig);
	}
	/* All that is left goes with it, also what the command started and left behind. */
	(void)kill(-1, SIGKILL);
	if (late && waitpid(pid, &status, 0) != pid)
		return fail("wait", errno);
	while (a->fd[0] >= 0 || a->fd[1] >= 0)
		if (!turn(a, pp, QUIET_NS, orig))
			break;
	hs_lines_finish(&a->lines[0]);
	hs_lines_finish(&a->lines[1]);
	return end(WIFEXITED(status) ? WEXITSTATUS(status) : 0, WIFSIGNALED(status) ? WTERMSIG(status) : 0, a->taken, a->cut, late);
}

/* ---- a file ---- */

static int read_out(void)
{
	/* The last part of the path must not be a link; links on the way stay inside the program's root, which is ours too. */
	struct how how = {O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK | O_NOCTTY, 0, NO_MAGIC_LINKS};
	long long until = now_ns() + (long long)g_ask.time_ms * 1000000LL;
	unsigned char raw[HS_ASK_B64_RAW];
	char line[2 + HS_ASK_B64_MAX + 1] = "F ";
	struct stat st;
	size_t total = 0;
	int fd;

	/* Nothing changes the file while it is read. */
	if (kill(-1, SIGSTOP) != 0 && errno != ESRCH)
		return fail("stop", errno);
	/* A device is never opened: opening one can do something. */
	fd = (int)syscall(SYS_openat2, AT_FDCWD, g_ask.path,
			  &(struct how){O_PATH | O_CLOEXEC | O_NOFOLLOW, 0, NO_MAGIC_LINKS}, sizeof(how));
	if (fd < 0)
		return fail("open", errno);
	if (fstat(fd, &st) != 0)
		return fail("open", errno);
	(void)close(fd);
	if (!S_ISREG(st.st_mode))
		return fail("type", S_ISLNK(st.st_mode) ? ELOOP : S_ISDIR(st.st_mode) ? EISDIR : EINVAL);
	if ((unsigned long long)st.st_size > g_ask.limit)
		return fail("size", EFBIG);
	fd = (int)syscall(SYS_openat2, AT_FDCWD, g_ask.path, &how, sizeof(how));
	if (fd < 0)
		return fail("open", errno);
	for (;;) {
		size_t have = 0;
		size_t n;

		while (have < sizeof(raw)) {
			ssize_t r = read(fd, raw + have, sizeof(raw) - have);

			if (r < 0 && errno == EINTR)
				continue;
			if (r < 0)
				return fail("read", errno);
			if (r == 0)
				break;
			have += (size_t)r;
		}
		if (have == 0)
			break;
		total += have;
		if (total > g_ask.limit) /* a file of /proc says that it is empty */
			return fail("size", EFBIG);
		if (now_ns() > until)
			return fail("time", ETIMEDOUT);
		hs_ask_base64(raw, have, line + 2);
		n = strlen(line);
		line[n] = '\n';
		if (write_all(1, line, n + 1) != 0)
			return fail("write", errno);
		if (have < sizeof(raw))
			break;
	}
	(void)close(fd);
	(void)kill(-1, SIGKILL);
	return end(0, 0, total, 0, 0);
}

int hs_ask_serve(const struct hs_ops *ops, pipes *pp, char **envp, const char *cwd, const sigset_t *orig, int *status)
{
	int asked = hs_ask_read(ops, g_text);

	if (asked == 0)
		return 0;
	if (asked < 0 || hs_ask_parse(g_text, &g_ask) != 0)
		*status = fail("request", EINVAL);
	else
		*status = g_ask.path != NULL ? read_out() : run_command(pp, envp, cwd, orig);
	return 1;
}
