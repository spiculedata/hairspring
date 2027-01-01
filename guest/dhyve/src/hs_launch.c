/* hs-launch: starts the user's program inside the guest, in a chroot, and reports what happened on the console.
 *   hs-launch check            tree, cwd and command[0] are present and executable inside the root (before HS_READY)
 *   hs-launch run [--off LIST] <seed>   run the program once (after HS_READY)
 *   hs-launch ready-run [--off LIST]    ready mode (experimental; the image's hs/ready file names it): start the program with
 *                              the seeded parts off, wait until it writes `ready` to /dev/hs/ready, print HS_READY (the
 *                              machine is saved there), then after a restore read the fw_cfg fields, switch the seeded
 *                              parts on, and give the seed to whoever reads /dev/hs/seed
 * Data files: /hs/argv, /hs/env (NUL-terminated strings), /hs/cwd (one NUL-terminated path), tree /hs/root.
 * Console lines written here: "O ..." and "E ..." frames (hs_frame.h), HS_LAUNCH_FAIL <stage> <errno>, HS_CUT, HS_OOM,
 * and the one HS_EXIT <code> <signal> last. The exit status of hs-launch is the program's (128 + signal when killed),
 * 125 for its own failure and 126 for a program that did not start; init passes it to hsctl3 exit.
 * HS_BRANCH <seed> when branch points are built in (HS_BRANCH_POINTS, off by default) and a new seed was taken (hs_branch.h).
 * Such an image also runs one command, or reads one file, when the restored machine was asked to (hs_ask_run.h).
 * Features: HS_RNG_PHASE (1a: random stream and start phase) and HS_PREEMPT (1b: seeded preemption), both default on. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_args.h"
#include "hs_autogroup.h"
#include "hs_burn.h"
#include "hs_console.h"
#include "hs_entropy.h"
#include "hs_frame.h"
#include "hs_oom.h"
#include "hs_pump.h"
#include "hs_ready.h"
#include "hs_ready_run.h"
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
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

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
#ifndef HS_BRANCH_POINTS
#define HS_BRANCH_POINTS 0
#endif
#if HS_BRANCH_POINTS
#include "hs_ask_run.h"
#include "hs_branch.h"
#include "hs_seedfile.h"

#include <sched.h>
#include <sys/io.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include "hsctl3_real.h"
#endif

#define FD_SCAN_MAX 256
#define RC_NOSTART 126
#define RC_USAGE 2
#define SEED_TICK_NS 5000000L     /* ready mode, after the restore: how often to look for a reader until it has the seed */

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

/* The ready-mode file in the data folder. 1 when it is there and names a mode we know, 0 when it is not there, -1 (with the
 * failure line printed) when it is there and is not right. */
static int ready_mode_file(void)
{
	char text[16];
	size_t n = 0;

	if (access(HS_DATA_DIR "/" HS_READY_MODE_FILE, F_OK) != 0 && errno == ENOENT)
		return 0;
	if (read_file(HS_DATA_DIR "/" HS_READY_MODE_FILE, text, sizeof(text), &n) != 0) {
		(void)report_fail("ready-mode", errno);
		return -1;
	}
	if (hs_ready_mode_parse(text, n) != 0) {
		(void)report_fail("ready-mode", EINVAL);
		return -1;
	}
	return 1;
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
	if (ready_mode_file() < 0)
		return RC_FAIL;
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


static void no_op(int sig)
{
	(void)sig;
}

enum { CHILD_DUP = 1, CHILD_MASK, CHILD_CWD, CHILD_EXEC, CHILD_SCHED };
static const char *const CHILD_STAGE[] = {"?", "dup", "mask", "cwd", "exec", "sched"};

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

#if HS_BRANCH_POINTS
/* Makes the folder of the file with the present seed, inside the program's root, and opens it to write in. The program sees another mount of
 * it, on top and read-only. -1 with errno. */
static int open_seed_folder(void)
{
	int dir;

	if ((mkdir("/run", 0755) != 0 && errno != EEXIST) || (mkdir(HS_SEEDFILE_DIR, 0755) != 0 && errno != EEXIST) ||
	    mount("tmpfs", HS_SEEDFILE_DIR, "tmpfs", MS_NOSUID | MS_NODEV | MS_NOEXEC, "mode=0755,size=64k") != 0)
		return -1;
	dir = open(HS_SEEDFILE_DIR, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
	if (dir < 0 || mount(HS_SEEDFILE_DIR, HS_SEEDFILE_DIR, NULL, MS_BIND, NULL) != 0 ||
	    mount(NULL, HS_SEEDFILE_DIR, NULL, MS_REMOUNT | MS_BIND | MS_RDONLY | MS_NOSUID | MS_NODEV | MS_NOEXEC, NULL) != 0)
		return -1;
	return dir;
}
#endif

#if HS_BRANCH_POINTS
/* ---- a command from the host (hs_ask_run.h) ---- */

static pipes *g_ask_pipes;
static const sigset_t *g_ask_mask;

static int ask_pipes(int *fd, int max)
{
	(void)max;
	fd[0] = g_ask_pipes->fd[0];
	fd[1] = g_ask_pipes->fd[1];
	return 2;
}

static void ask_pump(void)
{
	(void)wait_and_pump(g_ask_pipes, 0, g_ask_mask);
}

static void __attribute__((noreturn)) ask_give_up(int word, const char *stage)
{
	hs_ask_word w;

	memset(&w, 0, sizeof(w));
	w.err = errno;
	(void)snprintf(w.stage, sizeof(w.stage), "%s", stage);
	(void)!write(word, &w, sizeof(w));
	_exit(127);
}

/* Beside the program: its folder and environment, no I/O ports, the ordinary scheduling. A name without a slash is looked for in the
 * program's PATH. */
static pid_t ask_start(int service, char **argv, int out, int err, int word)
{
	struct sched_param ordinary = {0};
	pid_t pid = fork();
	int devnull;

	(void)service;
	if (pid != 0)
		return pid;
	devnull = open("/dev/null", O_RDONLY | O_CLOEXEC);
	if (devnull < 0 || dup2(devnull, 0) < 0 || dup2(out, 1) < 0 || dup2(err, 2) < 0)
		ask_give_up(word, "setup");
	if (iopl(0) != 0 || syscall(SYS_sched_setscheduler, 0, SCHED_OTHER, &ordinary) != 0 || setsid() < 0)
		ask_give_up(word, "setup");
	if (sigprocmask(SIG_SETMASK, g_ask_mask, NULL) != 0)
		ask_give_up(word, "setup");
	if (chdir(g_cwd_buf) != 0)
		ask_give_up(word, "cwd");
	environ = g_envp;
	(void)execvp(argv[0], argv);
	ask_give_up(word, "exec");
}
#endif

static int run_mode(const char *seed_text, unsigned off, int ready)
{
	hs_fail f;
	hs_rng rng;
	hs_prelude pre;
	uint64_t seed;
	ready_state rs;
	char seedtxt[HS_ENV_SCRATCH];
	int reaped = 0;
	int ready_mode_found;
	sink out;
	pipes pp;
	int failp[2];
	int outp[2];
	int errp[2];
	int devnull;
	int vmstat;
	oom_watch ow;
	sigset_t block;
	sigset_t orig;
	struct sigaction sa;
	pid_t pid;
	int status = 0;
#if HS_PREEMPT
	hs_point pt;
	long long deadline = 0;
	int realtime_early = ready && !(off & HS_OFF_PREEMPT);
#endif

#if HS_BRANCH_POINTS
	hs_branch look;
	int look_on = hs_branch_wanted(HS_BRANCH_FILE);
	int seed_dir = -1;

	if (look_on < 0)
		return report_fail("branch", errno);
#endif

	memset(&rs, 0, sizeof(rs));
	close_inherited();
	if (load_target(&f) != 0)
		return report_fail(f.stage, f.err);
	ready_mode_found = ready_mode_file();
	if (ready_mode_found < 0)
		return RC_FAIL;
	if (ready && ready_mode_found == 0)
		return report_fail("ready-mode", ENOENT);
	/* Autogroups make each session its own scheduling group; a thread demoted to SCHED_IDLE in one session would still get a
	 * fair share against another. Off, before the program starts, and read back. */
	if (hs_autogroup_off(HS_AUTOGROUP_PATH) != 0)
		return report_fail("autogroup", errno);
	/* Ready mode starts the program with the seeded parts off and a fixed random stream: the seed is read after the restore. */
	if (!ready && hs_parse_seed(seed_text, &seed) != 0)
		return report_fail("seed", EINVAL);
	if (ready)
		seed = 0;
	hs_rng_seed(&rng, seed);
	hs_plan_prelude(&rng, &pre);
#if HS_RNG_PHASE
	if (!(off & HS_OFF_RNG) && add_entropy(&pre) != 0)
		return report_fail("entropy", errno);
	if (!ready && !(off & HS_OFF_PHASE))
		hs_burn(pre.phase_branches);
#else
	(void)pre;
#endif
	vmstat = open("/proc/vmstat", O_RDONLY | O_CLOEXEC);
	if (vmstat < 0)
		return report_fail("vmstat", errno);
	ow.vmstat = vmstat;
	ow.before = hs_read_oom(vmstat);
	if (hs_root_enter(&f) != 0 || hs_root_mounts(&f) != 0)
		return report_fail(f.stage, f.err);
#if HS_BRANCH_POINTS
	if (look_on) {
		seed_dir = open_seed_folder();
		if (seed_dir < 0 || hs_seedfile_put(seed_dir, ready ? HS_SEEDFILE_FIRST : seed_text) != 0)
			return report_fail("seed-file", errno);
	}
#endif
	if (ready && hs_ready_pipes_make(&rs.rp, HS_READY_DIR) != 0)
		return report_fail("ready-pipes", errno);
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
	g_envc = hs_env_build(g_env, (size_t)g_envc, ready ? NULL : seed_text, g_seed_entry,
			      g_envp, HS_ARGS_MAX_ITEMS + 4);
	if (g_envc < 0)
		return report_fail("env", E2BIG);

#if HS_PREEMPT
	/* Ready mode: the launcher is real-time from the start, so `ready` is handled the moment it is written; the program is
	 * put back to the ordinary policy before it starts. */
	if (realtime_early && hs_preempt_enter() != 0)
		return report_fail("sched", errno);
#endif
	pid = fork();
	if (pid < 0)
		return report_fail("fork", errno);
	if (pid == 0) {
		if (dup2(devnull, 0) < 0 || dup2(outp[1], 1) < 0 || dup2(errp[1], 2) < 0)
			child_fail(failp[1], CHILD_DUP);
		if (sigprocmask(SIG_SETMASK, &orig, NULL) != 0)
			child_fail(failp[1], CHILD_MASK);
#if HS_PREEMPT
		if (realtime_early && hs_preempt_leave() != 0)
			child_fail(failp[1], CHILD_SCHED);
#endif
		if (chdir(g_cwd_buf) != 0)
			child_fail(failp[1], CHILD_CWD);
		execve(g_argv[0], g_argv, g_envp);
		child_fail(failp[1], CHILD_EXEC);
	}
	/* parent */
	if (close(outp[1]) != 0 || close(errp[1]) != 0 || close(failp[1]) != 0 || close(devnull) != 0)
		return report_fail("close", errno);
	/* The reads loop until a pipe is empty (hs_pump.c), so they must not wait. */
	if (fcntl(outp[0], F_SETFL, O_NONBLOCK) != 0 || fcntl(errp[0], F_SETFL, O_NONBLOCK) != 0)
		return report_fail("pipe", errno);
	out.sent = 0;
	out.cut = 0;
	pp.fd[0] = outp[0];
	pp.fd[1] = errp[0];
	pp.extra_fd = ready ? rs.rp.ready_fd : -1;
	hs_lines_init(&pp.lines[0], 'O', emit_frame, &out);
	hs_lines_init(&pp.lines[1], 'E', emit_frame, &out);

	{
		int rec[2];
		ssize_t r;

		do {
			r = read(failp[0], rec, sizeof(rec));
		} while (r < 0 && errno == EINTR);
		if (r == (ssize_t)sizeof(rec)) {
			int code = rec[0] >= CHILD_DUP && rec[0] <= CHILD_SCHED ? rec[0] : 0;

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

	if (ready) {
		int rc = wait_ready(&rs, &pp, &out, pid, &orig, &status, &reaped, &ow);

		if (rc != 0)
			return rc;
		restart_counts(&out);
		say("HS_READY");
		(void)tcdrain(1); /* the line has left the guest's console buffer before anything else happens (not a terminal: no effect) */
		/* From here on the run is a restore's: the machine was saved at that line. */
		ow.before = hs_read_oom(vmstat);
		rc = after_restore(off, &rng, seedtxt);
		if (rc != 0) {
			(void)kill(-1, SIGKILL);
			return rc;
		}
	}

#if HS_PREEMPT
	if (!(off & HS_OFF_PREEMPT)) {
		if (!ready && hs_preempt_enter() != 0) {
			int e = errno;

			(void)kill(pid, SIGKILL);
			return report_fail("sched", e);
		}
		hs_plan_point(&rng, &pt);
		deadline = now_ns() + (long long)pt.interval_ns;
	}
#endif
#if HS_BRANCH_POINTS
	if (!ready)
		(void)snprintf(seedtxt, sizeof(seedtxt), "%s", seed_text);
	if (look_on && ready && hs_seedfile_put(seed_dir, seedtxt) != 0)
		return ready_fail("seed-file", errno);
	/* Only now: a program that was started later would have the I/O ports too. */
	if (look_on && hs_branch_start(&look, &hs_real_ops, seedtxt) != 0)
		return ready_fail("branch", EPERM);
#endif
	while (!reaped) {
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
		if (ready && !rs.offered && wait_ns > SEED_TICK_NS)
			wait_ns = SEED_TICK_NS;
#if HS_BRANCH_POINTS
		if (look_on && wait_ns > HS_BRANCH_LOOK_NS)
			wait_ns = HS_BRANCH_LOOK_NS;
#endif
		wait_and_pump(&pp, wait_ns, &orig);
#if HS_BRANCH_POINTS
		if (look_on) {
			int fresh = hs_branch_look(&look, seedtxt);

			if (fresh < 0)
				return ready_fail("branch", EIO);
			if (fresh > 0) {
				if (hs_ask_fetch(&hs_real_ops) != 0) {
					const hs_ask_guest one = {0, ask_pipes, ask_pump, ask_start, NULL, &orig};

					g_ask_pipes = &pp;
					g_ask_mask = &orig;
					return hs_ask_serve(&one);
				}
			}
			if (fresh > 0) { /* every seeded part starts again from the new seed, in the order of a start */
				if (hs_seedfile_put(seed_dir, seedtxt) != 0)
					return ready_fail("seed-file", errno);
				hs_rng_seed(&rng, look.seed);
				hs_plan_prelude(&rng, &pre);
				if (HS_RNG_PHASE && !(off & HS_OFF_RNG) && add_entropy(&pre) != 0)
					return ready_fail("entropy", errno);
				if (HS_RNG_PHASE && !(off & HS_OFF_PHASE))
					hs_burn(pre.phase_branches);
#if HS_PREEMPT
				if (!(off & HS_OFF_PREEMPT)) {
					hs_plan_point(&rng, &pt);
					deadline = now_ns() + (long long)pt.interval_ns;
				}
#endif
			}
		}
#endif
		if (ready) {
			int rc = ready_service(&rs, seedtxt);

			if (rc != 0)
				return rc;
		}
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
		long long after = hs_read_oom(vmstat);

		if (ow.before >= 0 && after > ow.before)
			say("HS_OOM");
	}
	if (ready)
		say(rs.offered ? "HS_SEED_READ 1" : "HS_SEED_READ 0"); /* whether the program ever read its seed */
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

/* run [--off LIST] SEED, or ready-run [--off LIST]: the rest of the command line after the word. */
static int run_args(int argc, char **argv, int ready, unsigned off)
{
	int i = 2;

	if (i < argc && strcmp(argv[i], "--off") == 0 && argc >= (ready ? 4 : 5)) {
		unsigned extra;

		if (hs_parse_off(argv[i + 1], &extra) != 0) {
			(void)report_fail("usage", EINVAL);
			return RC_USAGE;
		}
		off |= extra;
		i += 2;
	}
	if (ready && i == argc)
		return run_mode(NULL, off, 1);
	if (!ready && i == argc - 1)
		return run_mode(argv[i], off, 0);
	(void)report_fail("usage", EINVAL);
	return RC_USAGE;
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
	if (argc >= 2 && strcmp(argv[1], "ready-run") == 0)
		return run_args(argc, argv, 1, off);
	if (argc >= 3 && strcmp(argv[1], "run") == 0)
		return run_args(argc, argv, 0, off);
	(void)report_fail("usage", EINVAL);
	return RC_USAGE;
}
