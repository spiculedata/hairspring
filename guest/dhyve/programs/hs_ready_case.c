/* Test programs for ready mode and the scheduler setting, one mode per name: hs-ready-case <mode>. Not part of the shipped
 * image; only the test targets carry it. Output goes straight to fd 1 so nothing waits in a buffer. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define READY_PIPE "/dev/hs/ready"
#define SEED_PIPE "/dev/hs/seed"
#define AUTOGROUP_FILE "/proc/sys/kernel/sched_autogroup_enabled"
#define SESSION_RUN_NS 3000000000LL
#define FLOOD_BEFORE_BYTES (600u * 1024u)
#define BURST_LINES 1500 /* about 45 KiB: more than one read of the launcher, less than a pipe holds */
#define LEAVE_AFTER_US 300000
#define EAT_CHUNK (1u << 20)
#define WORKERS 2
#define BEFORE_NS 600000000LL
#define AFTER_MAX_NS 30000000000LL
#define SAMPLE_US 5000
#define WORKER_SLEEP_US 500

static void out(const char *fmt, ...) __attribute__((format(printf, 1, 2)));

static void out(const char *fmt, ...)
{
	char buf[512];
	va_list ap;
	int n;

	va_start(ap, fmt);
	n = vsnprintf(buf, sizeof(buf), fmt, ap);
	va_end(ap);
	if (n > 0 && write(1, buf, (size_t)n) < 0)
		_exit(97);
}

static void say_ready(const char *text)
{
	int fd = open(READY_PIPE, O_WRONLY);

	if (fd < 0 || write(fd, text, strlen(text)) < 0)
		_exit(96);
	if (close(fd) != 0)
		_exit(96);
}

/* The seed as the pipe gives it: everything up to the end of the pipe. */
static void read_seed(char *seed, size_t cap)
{
	int fd = open(SEED_PIPE, O_RDONLY);
	size_t have = 0;

	if (fd < 0)
		_exit(95);
	for (;;) {
		ssize_t r = read(fd, seed + have, cap - 1 - have);

		if (r <= 0)
			break;
		have += (size_t)r;
	}
	seed[have] = '\0';
	if (have > 0 && seed[have - 1] == '\n')
		seed[have - 1] = '\0';
	(void)close(fd);
}

static long long now_ns(void)
{
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000000000LL + ts.tv_nsec;
}

static int policy_of(pid_t tid)
{
	return (int)syscall(SYS_sched_getscheduler, (long)tid);
}

static pid_t g_tid[WORKERS];

static void *worker(void *arg)
{
	long i = (long)arg;

	g_tid[i] = (pid_t)syscall(SYS_gettid);
	for (;;)
		usleep(WORKER_SLEEP_US);
	return NULL;
}

/* How many samples, over ns, found a worker thread at SCHED_IDLE (the launcher's demotion), stopping early once one is found
 * when stop_on_idle is set. */
static int sample_idle(long long ns, int stop_on_idle)
{
	long long end = now_ns() + ns;
	int seen = 0;

	while (now_ns() < end) {
		int i;

		for (i = 0; i < WORKERS; i++)
			if (g_tid[i] != 0 && policy_of(g_tid[i]) == SCHED_IDLE)
				seen++;
		if (stop_on_idle && seen > 0)
			break;
		usleep(SAMPLE_US);
	}
	return seen;
}

static int threads_case(void)
{
	pthread_t t[WORKERS];
	char seed[32];
	long i;

	for (i = 0; i < WORKERS; i++)
		if (pthread_create(&t[i], NULL, worker, (void *)i) != 0)
			return 94;
	while (g_tid[0] == 0 || g_tid[1] == 0)
		usleep(SAMPLE_US);
	out("before idle=%d\n", sample_idle(BEFORE_NS, 0));
	say_ready("ready\n");
	read_seed(seed, sizeof(seed));
	out("after idle=%d\n", sample_idle(AFTER_MAX_NS, 1) > 0 ? 1 : 0);
	return 0;
}

/* One spinner in its own session for SESSION_RUN_NS; writes its count to fd. It waits for go_fd to end before it starts, so
 * that both spinners start together: a stall of the machine under test then takes the same from each. */
static void spinner(int fd, int go_fd, int held_back)
{
	volatile unsigned long long n = 0;
	unsigned long long total;
	long long end;
	char b;

	if (setsid() < 0)
		_exit(93);
	if (held_back) {
		struct sched_param sp = {0};

		if (syscall(SYS_sched_setscheduler, 0L, (long)SCHED_IDLE, &sp) != 0)
			_exit(92);
	}
	if (read(go_fd, &b, 1) != 0)
		_exit(90);
	end = now_ns() + SESSION_RUN_NS;
	while (now_ns() < end)
		for (int k = 0; k < 20000; k++)
			n++;
	total = n;
	if (write(fd, &total, sizeof(total)) != (ssize_t)sizeof(total))
		_exit(91);
	_exit(0);
}

/* Two spinners in two sessions, one of them held back (SCHED_IDLE): the held-back one's share of the work, in percent.
 * With autogroups on each session is a group of its own and the held-back one still gets about half; with them off it gets
 * almost nothing. keep: turn autogroups back on first, which shows what the setting changes. */
static int sessions_case(int keep)
{
	int pa[2];
	int pb[2];
	int go[2];
	unsigned long long a = 0;
	unsigned long long b = 0;
	char flag[4] = "?";
	int fd;

	if (keep) {
		fd = open(AUTOGROUP_FILE, O_WRONLY);
		if (fd < 0 || write(fd, "1", 1) != 1)
			return 90;
		(void)close(fd);
	}
	fd = open(AUTOGROUP_FILE, O_RDONLY);
	if (fd >= 0) {
		ssize_t n = read(fd, flag, 1);

		flag[n > 0 ? 1 : 0] = '\0';
		(void)close(fd);
	}
	out("autogroup=%s\n", flag);
	if (pipe(pa) != 0 || pipe(pb) != 0 || pipe(go) != 0)
		return 89;
	if (fork() == 0) {
		(void)close(go[1]);
		spinner(pa[1], go[0], 1);
	}
	if (fork() == 0) {
		(void)close(go[1]);
		spinner(pb[1], go[0], 0);
	}
	(void)close(go[0]);
	(void)close(go[1]); /* both spinners are waiting: this lets them start together */
	if (read(pa[0], &a, sizeof(a)) != (ssize_t)sizeof(a) || read(pb[0], &b, sizeof(b)) != (ssize_t)sizeof(b))
		return 88;
	while (wait(NULL) > 0)
		;
	out("held_back_share=%llu\n", a + b == 0 ? 0ull : a * 100ull / (a + b));
	return 0;
}

/* Takes memory until the guest's out-of-memory killer ends the process. */
static void eat_memory(void)
{
	for (;;) {
		char *p = malloc(EAT_CHUNK);

		if (p == NULL) {
			usleep(1000);
			continue;
		}
		memset(p, 1, EAT_CHUNK);
	}
}

int main(int argc, char **argv)
{
	const char *c = argc > 1 ? argv[1] : "";
	char seed[32];

	if (strcmp(c, "ok") == 0) {
		const char *env = getenv("HAIRSPRING_SEED");

		out("starting\n");
		say_ready("ready\n");
		read_seed(seed, sizeof(seed));
		out("seed=%s env=%s\n", seed, env == NULL ? "none" : env);
		return 0;
	}
	if (strcmp(c, "split") == 0) {
		out("A\n");
		say_ready("ready\n");
		out("B\n");
		read_seed(seed, sizeof(seed));
		out("C\n");
		return 0;
	}
	if (strcmp(c, "flood-then-ready") == 0) {
		/* more than the cap before ready: that is the prepare's; the trial's own count starts at ready */
		char line[64];
		size_t sent = 0;

		while (sent < FLOOD_BEFORE_BYTES) {
			int n = snprintf(line, sizeof(line), "flood line %zu before ready\n", sent);

			if (n < 0 || write(1, line, (size_t)n) < 0)
				_exit(97);
			sent += (size_t)n;
		}
		say_ready("ready\n");
		out("after ready\n");
		return 0;
	}
	if (strcmp(c, "burst-then-ready") == 0) {
		/* more than one read of the launcher before ready, none of it after */
		int i;

		for (i = 0; i < BURST_LINES; i++)
			out("burst line %05d before ready\n", i);
		say_ready("ready\n");
		read_seed(seed, sizeof(seed));
		out("after seed=%s\n", seed);
		return 0;
	}
	if (strcmp(c, "oom-self") == 0) {
		/* the guest kills this program for memory before it says ready */
		out("eating\n");
		eat_memory();
	}
	if (strcmp(c, "oom-child") == 0) {
		/* a child of the program is killed for memory; the program itself goes on and says ready */
		pid_t kid = fork();
		int st = 0;

		if (kid == 0) {
			eat_memory();
			_exit(0);
		}
		if (kid < 0 || waitpid(kid, &st, 0) != kid)
			return 94;
		out("child %s\n", WIFSIGNALED(st) ? "killed" : "not killed");
		say_ready("ready\n");
		read_seed(seed, sizeof(seed));
		out("seed=%s\n", seed);
		return 0;
	}
	if (strcmp(c, "ready-then-leave") == 0) {
		/* ready, and then an exit that never reads the seed */
		say_ready("ready\n");
		usleep(LEAVE_AFTER_US);
		return 0;
	}
	if (strcmp(c, "never") == 0) {
		out("waiting\n");
		for (;;)
			pause();
	}
	if (strcmp(c, "end") == 0) {
		out("bye\n");
		return 3;
	}
	if (strcmp(c, "bad") == 0) {
		say_ready("go\n");
		for (;;)
			pause();
	}
	if (strcmp(c, "twice") == 0) {
		say_ready("ready\nready\n");
		for (;;)
			pause();
	}
	if (strcmp(c, "twice-later") == 0) {
		say_ready("ready\n");
		read_seed(seed, sizeof(seed));
		out("seed=%s\n", seed);
		say_ready("ready\n");
		for (;;)
			pause();
	}
	if (strcmp(c, "seed-first") == 0) {
		read_seed(seed, sizeof(seed));
		out("got a seed before ready\n");
		return 0;
	}
	if (strcmp(c, "ready-and-end") == 0) {
		out("done\n");
		say_ready("ready\n");
		return 0;
	}
	if (strcmp(c, "threads") == 0)
		return threads_case();
	if (strcmp(c, "sessions") == 0)
		return sessions_case(0);
	if (strcmp(c, "sessions-keep") == 0)
		return sessions_case(1);
	return 99;
}
