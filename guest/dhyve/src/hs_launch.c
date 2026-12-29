/* hs-launch: starts the user's program inside the guest, in a chroot, and reports what happened on the console.
 *   hs-launch check            tree, cwd and command[0] are present and executable inside the root (before HS_READY)
 *   hs-launch run [--off LIST] <seed>   run the program once (after HS_READY)
 * Data files: /hs/argv, /hs/env (NUL-terminated strings), /hs/cwd (one NUL-terminated path), tree /hs/root.
 * Console lines written here: "O ..." and "E ..." frames (hs_frame.h), HS_LAUNCH_FAIL <stage> <errno>, HS_CUT, HS_OOM,
 * and the one HS_EXIT <code> <signal> last. The exit status of hs-launch is the program's (128 + signal when killed),
 * 125 for its own failure and 126 for a program that did not start; init passes it to hsctl3 exit.
 * Features: HS_RNG_PHASE (1a: random stream and start phase) and HS_PREEMPT (1b: seeded preemption), both default on. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_args.h"
#include "hs_burn.h"
#include "hs_frame.h"
#include "hs_rng.h"
#include "hs_root.h"
#include "hs_tree.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include <linux/random.h>

#ifndef HS_RNG_PHASE
#define HS_RNG_PHASE 1
#endif
#ifndef HS_PREEMPT
#define HS_PREEMPT 1
#endif
#ifndef HS_BUILD_OFF
#define HS_BUILD_OFF "" /* a test build names the seeded mechanisms it switches off: build_image.sh --launch-off */
#endif
#if HS_PREEMPT
#include "hs_preempt.h"
#endif

#define OUTPUT_CAP (512u * 1024u) /* encoded console bytes forwarded, then HS_CUT */
#define READ_CHUNK 4096u
#define POLL_TICK_NS 100000000L   /* longest sleep in the main loop */
#define DRAIN_IDLE_TICKS 20       /* ticks with nothing to read, after the kill, before a pipe still open is given up on */
#define FD_SCAN_MAX 256
#define RC_FAIL 125
#define RC_NOSTART 126
#define RC_USAGE 2

static char g_argv_buf[HS_ARGS_TOTAL_MAX + 1];
static char g_env_buf[HS_ARGS_TOTAL_MAX + 1];
static char g_cwd_buf[HS_ARGS_PATH_MAX + 2];
static char *g_argv[HS_ARGS_MAX_ITEMS + 1];
static char *g_env[HS_ARGS_MAX_ITEMS + 1];
static char *g_envp[HS_ARGS_MAX_ITEMS + 4];
static int g_argc;
static int g_envc;
static char g_seed_entry[HS_ENV_SCRATCH];

/* ---- what this build is ---- */

static void say(const char *line);

static const char *features_name(void)
{
	if (HS_RNG_PHASE && HS_PREEMPT)
		return "both";
	return HS_RNG_PHASE ? "1a" : "1b";
}

/* The mechanisms this build has switched off, from build_image.sh --launch-off (none in a normal image). */
static int build_off(unsigned *mask)
{
	return hs_parse_off(HS_BUILD_OFF, mask);
}

/* One console line that says what the image is, so a run can print the notice that matches it and a test build can never
 * be taken for a normal one. */
static void say_image(void)
{
	char line[96];

	if (snprintf(line, sizeof(line), "HS_IMAGE features=%s off=%s", features_name(),
		     HS_BUILD_OFF[0] != '\0' ? HS_BUILD_OFF : "-") > 0)
		say(line);
}

/* ---- console ---- */

static int write_all(int fd, const char *buf, size_t len)
{
	while (len > 0) {
		ssize_t w = write(fd, buf, len);

		if (w < 0) {
			if (errno == EINTR || errno == EAGAIN)
				continue;
			return -1;
		}
		buf += w;
		len -= (size_t)w;
	}
	return 0;
}

static void say(const char *line)
{
	char buf[160];
	int n = snprintf(buf, sizeof(buf), "%s\n", line);

	if (n > 0 && (size_t)n < sizeof(buf) && write_all(1, buf, (size_t)n) != 0)
		return; /* nowhere left to report a console write failure */
}

static int report_fail(const char *stage, int err)
{
	char line[96];

	if (snprintf(line, sizeof(line), "HS_LAUNCH_FAIL %s %d", stage, err) > 0)
		say(line);
	return RC_FAIL;
}

typedef struct {
	size_t sent;
	int cut;
} sink;

static void emit_frame(void *ctx, const char *frame, size_t len)
{
	sink *s = ctx;
	char line[HS_FRAME_MAX + 2];

	if (s->cut)
		return;
	if (s->sent + len + 1 > OUTPUT_CAP) {
		s->cut = 1;
		return;
	}
	memcpy(line, frame, len);
	line[len] = '\n';
	if (write_all(1, line, len + 1) != 0) {
		s->cut = 1; /* the console refuses output: stop forwarding */
		return;
	}
	s->sent += len + 1;
}

/* ---- data files ---- */

static int read_file(const char *path, char *buf, size_t cap, size_t *n)
{
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	size_t have = 0;

	if (fd < 0)
		return -1;
	for (;;) {
		ssize_t r;

		if (have == cap) {
			char extra;
			r = read(fd, &extra, 1);
			if (r == 0)
				break;
			errno = r < 0 ? errno : EFBIG;
			(void)close(fd);
			return -1;
		}
		r = read(fd, buf + have, cap - have);
		if (r < 0) {
			if (errno == EINTR)
				continue;
			(void)close(fd);
			return -1;
		}
		if (r == 0)
			break;
		have += (size_t)r;
	}
	if (close(fd) != 0)
		return -1;
	*n = have;
	return 0;
}

static int load_target(hs_fail *f)
{
	size_t na;
	size_t ne;
	size_t nc;
	int rc;

	if (read_file(HS_DATA_DIR "/argv", g_argv_buf, HS_ARGS_TOTAL_MAX, &na) != 0) {
		f->stage = "argv";
		f->err = errno;
		return -1;
	}
	if (read_file(HS_DATA_DIR "/env", g_env_buf, HS_ARGS_TOTAL_MAX, &ne) != 0) {
		f->stage = "env";
		f->err = errno;
		return -1;
	}
	if (read_file(HS_DATA_DIR "/cwd", g_cwd_buf, HS_ARGS_PATH_MAX + 1, &nc) != 0) {
		f->stage = "cwd";
		f->err = errno;
		return -1;
	}
	if (na + ne + nc > HS_ARGS_TOTAL_MAX) {
		f->stage = "size";
		f->err = EFBIG;
		return -1;
	}
	g_argv_buf[na] = '\0'; /* a file that does not end in NUL is caught by hs_split_nul on the real length */
	rc = hs_split_nul(g_argv_buf, na, g_argv, HS_ARGS_MAX_ITEMS);
	if (rc < 0 || hs_check_argv(g_argv, (size_t)rc) != 0) {
		f->stage = "argv";
		f->err = EINVAL;
		return -1;
	}
	g_argc = rc;
	g_argv[g_argc] = NULL;
	rc = hs_split_nul(g_env_buf, ne, g_env, HS_ARGS_MAX_ITEMS);
	if (rc < 0 || hs_check_env(g_env, (size_t)rc) != 0) {
		f->stage = "env";
		f->err = EINVAL;
		return -1;
	}
	g_envc = rc;
	if (nc > 0 && g_cwd_buf[nc - 1] == '\0')
		nc--; /* one trailing NUL is the terminator */
	g_cwd_buf[nc] = '\0';
	if (strlen(g_cwd_buf) != nc || hs_check_cwd(g_cwd_buf) != 0) {
		f->stage = "cwd";
		f->err = EINVAL;
		return -1;
	}
	return 0;
}

/* The kernel drops, without an error, what does not fit when it unpacks the archive. The host wrote what it put in
 * hs/root (hs/tree); recount what arrived, before anything is mounted or started. */
static int check_unpacked(void)
{
	char text[HS_TREE_TEXT_MAX + 1];
	size_t n = 0;
	hs_tree_totals want;
	hs_tree_totals got;

	if (read_file(HS_DATA_DIR "/tree", text, HS_TREE_TEXT_MAX, &n) != 0)
		return report_fail("tree", errno);
	if (hs_tree_parse(text, n, &want) != 0)
		return report_fail("tree", EINVAL);
	if (hs_tree_count(HS_ROOT_DIR, &got) != 0)
		return report_fail("unpack", errno != 0 ? errno : EIO);
	if (got.entries != want.entries || got.bytes != want.bytes)
		return report_fail("unpack", 0);
	return 0;
}

static int check_mode(void)
{
	hs_fail f;
	struct stat st;
	int rc;

	say_image();
	if (hs_root_resize(&f) != 0)
		return report_fail(f.stage, f.err);
	if (load_target(&f) != 0)
		return report_fail(f.stage, f.err);
	rc = check_unpacked();
	if (rc != 0)
		return rc;
	if (stat(HS_ROOT_DIR, &st) != 0)
		return report_fail("root", errno);
	if (!S_ISDIR(st.st_mode))
		return report_fail("root", ENOTDIR);
	if (hs_root_enter(&f) != 0)
		return report_fail(f.stage, f.err);
	if (chdir(g_cwd_buf) != 0)
		return report_fail("cwd", errno);
	if (stat(g_argv[0], &st) != 0)
		return report_fail("exec", errno);
	if (!S_ISREG(st.st_mode))
		return report_fail("exec", S_ISDIR(st.st_mode) ? EISDIR : EACCES);
	if (access(g_argv[0], X_OK) != 0)
		return report_fail("exec", errno);
	return 0;
}

/* ---- run ---- */

static void close_inherited(void)
{
	int fd;

	/* Everything above stderr that init passed on. EBADF is the normal answer for most of them. */
	for (fd = 3; fd < FD_SCAN_MAX; fd++)
		if (close(fd) != 0 && errno != EBADF)
			continue;
}

#if HS_RNG_PHASE
static int add_entropy(const hs_prelude *pre)
{
	struct {
		int entropy_count;
		int buf_size;
		unsigned char buf[HS_ENTROPY_BYTES];
	} info;
	int fd = open("/dev/random", O_RDONLY | O_CLOEXEC);
	int rc = 0;

	if (fd < 0)
		return -1;
	info.entropy_count = HS_ENTROPY_BYTES * 8;
	info.buf_size = HS_ENTROPY_BYTES;
	memcpy(info.buf, pre->entropy, HS_ENTROPY_BYTES);
	if (ioctl(fd, RNDADDENTROPY, &info) != 0 || ioctl(fd, RNDRESEEDCRNG, 0) != 0)
		rc = -1;
	if (close(fd) != 0)
		rc = -1;
	return rc;
}
#endif

/* oom_kill from /proc/vmstat; -1 when the counter is absent or unreadable. */
static long long read_oom(int fd)
{
	char buf[16384];
	ssize_t n;
	const char *p;

	if (fd < 0)
		return -1;
	n = pread(fd, buf, sizeof(buf) - 1, 0);
	if (n <= 0)
		return -1;
	buf[n] = '\0';
	p = strstr(buf, "oom_kill ");
	if (p == NULL || (p != buf && p[-1] != '\n'))
		return -1;
	return strtoll(p + 9, NULL, 10);
}

static void no_op(int sig)
{
	(void)sig;
}

enum { CHILD_DUP = 1, CHILD_MASK, CHILD_CWD, CHILD_EXEC };
static const char *const CHILD_STAGE[] = {"?", "dup", "mask", "cwd", "exec"};

static void child_fail(int fd, int code)
{
	int rec[2];

	rec[0] = code;
	rec[1] = errno;
	if (write(fd, rec, sizeof(rec)) != (ssize_t)sizeof(rec))
		_exit(127);
	_exit(127);
}

#if HS_PREEMPT
static long long now_ns(void)
{
	struct timespec ts;

	if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0)
		return 0;
	return (long long)ts.tv_sec * 1000000000LL + ts.tv_nsec;
}
#endif

/* Reads one chunk. Returns 1 when it got data, 0 when it did not (nothing yet, or the pipe has ended). */
static int pump(int *fd, hs_lines *l)
{
	unsigned char buf[READ_CHUNK];
	ssize_t r;

	if (*fd < 0)
		return 0;
	r = read(*fd, buf, sizeof(buf));
	if (r > 0) {
		hs_lines_feed(l, buf, (size_t)r);
		return 1;
	}
	if (r < 0 && (errno == EINTR || errno == EAGAIN))
		return 0;
	(void)close(*fd); /* end of stream, or a read error: either way no more from this pipe */
	*fd = -1;
	return 0;
}

typedef struct {
	int fd[2];
	hs_lines lines[2];
} pipes;

/* Waits up to ns for either pipe, reads what is there. Returns 1 when any data was read. */
static int wait_and_pump(pipes *p, long long ns, const sigset_t *mask)
{
	struct pollfd pf[2];
	struct timespec ts;
	int got = 0;
	int i;

	for (i = 0; i < 2; i++) {
		pf[i].fd = p->fd[i];
		pf[i].events = POLLIN;
		pf[i].revents = 0;
	}
	ts.tv_sec = (time_t)(ns / 1000000000LL);
	ts.tv_nsec = (long)(ns % 1000000000LL);
	if (ppoll(pf, 2, &ts, mask) < 0 && errno != EINTR)
		return 0;
	for (i = 0; i < 2; i++)
		if (pf[i].revents != 0)
			got |= pump(&p->fd[i], &p->lines[i]);
	return got;
}

/* After the kill: reads until both pipes have ended. Only a tick with nothing to read counts against the wait, so a
 * large write left in a pipe is read to its end however long that takes. A pipe still open after DRAIN_IDLE_TICKS quiet
 * ticks is not going to end (something outside the program holds it): the output may be incomplete, and HS_CUT says so. */
static int drain(pipes *p, const sigset_t *mask)
{
	int idle = 0;

	while (p->fd[0] >= 0 || p->fd[1] >= 0) {
		if (wait_and_pump(p, POLL_TICK_NS, mask))
			idle = 0;
		else if (++idle >= DRAIN_IDLE_TICKS)
			return 1;
	}
	return 0;
}

static int run_mode(const char *seed_text, unsigned off)
{
	hs_fail f;
	hs_rng rng;
	hs_prelude pre;
	uint64_t seed;
	sink out;
	pipes pp;
	int failp[2];
	int outp[2];
	int errp[2];
	int devnull;
	int vmstat;
	long long oom_before;
	sigset_t block;
	sigset_t orig;
	struct sigaction sa;
	pid_t pid;
	int status = 0;
#if HS_PREEMPT
	hs_point pt;
	long long deadline = 0;
#endif

	close_inherited();
	if (load_target(&f) != 0)
		return report_fail(f.stage, f.err);
	if (hs_parse_seed(seed_text, &seed) != 0)
		return report_fail("seed", EINVAL);
	hs_rng_seed(&rng, seed);
	hs_plan_prelude(&rng, &pre);
#if HS_RNG_PHASE
	if (!(off & HS_OFF_RNG) && add_entropy(&pre) != 0)
		return report_fail("entropy", errno);
	if (!(off & HS_OFF_PHASE))
		hs_burn(pre.phase_branches);
#else
	(void)pre;
#endif
	vmstat = open("/proc/vmstat", O_RDONLY | O_CLOEXEC);
	if (vmstat < 0)
		return report_fail("vmstat", errno);
	oom_before = read_oom(vmstat);
	if (hs_root_enter(&f) != 0 || hs_root_mounts(&f) != 0)
		return report_fail(f.stage, f.err);
	devnull = open("/dev/null", O_RDONLY | O_CLOEXEC);
	if (devnull < 0)
		return report_fail("devnull", errno);
	if (pipe2(outp, O_CLOEXEC) != 0 || pipe2(errp, O_CLOEXEC) != 0 || pipe2(failp, O_CLOEXEC) != 0)
		return report_fail("pipe", errno);

	sigemptyset(&block);
	sigaddset(&block, SIGCHLD);
	memset(&sa, 0, sizeof(sa));
	sa.sa_handler = no_op; /* so SIGCHLD interrupts ppoll */
	sigemptyset(&sa.sa_mask);
	if (sigaction(SIGCHLD, &sa, NULL) != 0 || sigprocmask(SIG_BLOCK, &block, &orig) != 0)
		return report_fail("signal", errno);
	g_envc = hs_env_build(g_env, (size_t)g_envc, seed_text, g_seed_entry,
			      g_envp, HS_ARGS_MAX_ITEMS + 4);
	if (g_envc < 0)
		return report_fail("env", E2BIG);

	pid = fork();
	if (pid < 0)
		return report_fail("fork", errno);
	if (pid == 0) {
		if (dup2(devnull, 0) < 0 || dup2(outp[1], 1) < 0 || dup2(errp[1], 2) < 0)
			child_fail(failp[1], CHILD_DUP);
		if (sigprocmask(SIG_SETMASK, &orig, NULL) != 0)
			child_fail(failp[1], CHILD_MASK);
		if (chdir(g_cwd_buf) != 0)
			child_fail(failp[1], CHILD_CWD);
		execve(g_argv[0], g_argv, g_envp);
		child_fail(failp[1], CHILD_EXEC);
	}
	/* parent */
	if (close(outp[1]) != 0 || close(errp[1]) != 0 || close(failp[1]) != 0 || close(devnull) != 0)
		return report_fail("close", errno);
	out.sent = 0;
	out.cut = 0;
	pp.fd[0] = outp[0];
	pp.fd[1] = errp[0];
	hs_lines_init(&pp.lines[0], 'O', emit_frame, &out);
	hs_lines_init(&pp.lines[1], 'E', emit_frame, &out);

	{
		int rec[2];
		ssize_t r;

		do {
			r = read(failp[0], rec, sizeof(rec));
		} while (r < 0 && errno == EINTR);
		if (r == (ssize_t)sizeof(rec)) {
			int code = rec[0] >= CHILD_DUP && rec[0] <= CHILD_EXEC ? rec[0] : 0;

			if (waitpid(pid, &status, 0) < 0 && errno != ECHILD)
				return report_fail("wait", errno);
			(void)report_fail(CHILD_STAGE[code], rec[1]);
			return RC_NOSTART;
		}
		if (r != 0)
			return report_fail("failpipe", r < 0 ? errno : EIO);
		if (close(failp[0]) != 0)
			return report_fail("close", errno);
	}

#if HS_PREEMPT
	if (!(off & HS_OFF_PREEMPT)) {
		if (hs_preempt_enter() != 0) {
			int e = errno;

			(void)kill(pid, SIGKILL);
			return report_fail("sched", e);
		}
		hs_plan_point(&rng, &pt);
		deadline = now_ns() + (long long)pt.interval_ns;
	}
#endif
	for (;;) {
		long long wait_ns = POLL_TICK_NS;
		pid_t w;

#if HS_PREEMPT
		if (!(off & HS_OFF_PREEMPT)) {
			long long left = deadline - now_ns();

			wait_ns = left < 0 ? 0 : left;
			if (wait_ns > POLL_TICK_NS)
				wait_ns = POLL_TICK_NS;
		}
#endif
		wait_and_pump(&pp, wait_ns, &orig);
		w = waitpid(pid, &status, WNOHANG);
		if (w == pid)
			break;
		if (w < 0 && errno != EINTR)
			return report_fail("wait", errno);
#if HS_PREEMPT
		if (!(off & HS_OFF_PREEMPT) && now_ns() >= deadline) {
			hs_burn(pt.burn_branches);
			if (hs_preempt_point(&pt) != 0) {
				int e = errno;

				(void)kill(-1, SIGKILL);
				return report_fail("preempt", e);
			}
			hs_plan_point(&rng, &pt);
			deadline = now_ns() + (long long)pt.interval_ns;
		}
#endif
	}
	/* The program is done. Kill what it left behind (init is PID 1 and is spared), then read until every writer is
	 * gone so no output is lost, for a bounded time. */
	if (kill(-1, SIGKILL) != 0 && errno != ESRCH)
		return report_fail("kill", errno);
	if (drain(&pp, &orig))
		out.cut = 1;
	hs_lines_finish(&pp.lines[0]);
	hs_lines_finish(&pp.lines[1]);
	if (out.cut)
		say("HS_CUT");
	{
		long long after = read_oom(vmstat);

		if (oom_before >= 0 && after > oom_before)
			say("HS_OOM");
	}
	{
		char line[64];
		int code = 0;
		int sig = 0;

		if (WIFSIGNALED(status))
			sig = WTERMSIG(status);
		else
			code = WEXITSTATUS(status);
		if (snprintf(line, sizeof(line), "HS_EXIT %d %d", code, sig) > 0)
			say(line);
		return sig != 0 ? 128 + sig : code;
	}
}

int main(int argc, char **argv)
{
	unsigned off = 0;

	if (build_off(&off) != 0) {
		(void)report_fail("build", EINVAL);
		return RC_USAGE;
	}

	if (argc == 2 && strcmp(argv[1], "check") == 0)
		return check_mode();
	if (argc >= 3 && strcmp(argv[1], "run") == 0) {
		int i = 2;

		if (strcmp(argv[i], "--off") == 0 && argc >= 5) {
			unsigned extra;

			if (hs_parse_off(argv[i + 1], &extra) != 0) {
				(void)report_fail("usage", EINVAL);
				return RC_USAGE;
			}
			off |= extra;
			i += 2;
		}
		if (i == argc - 1)
			return run_mode(argv[i], off);
	}
	(void)report_fail("usage", EINVAL);
	return RC_USAGE;
}
