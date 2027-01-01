/* Test program for the Compose supervisor (experimental), run by tests/qemu_compose.py inside a service.
 *   watch <n> <ms>    starts n busy processes, each in a session of its own, looks every 2 ms which of them is held back, and
 *                     prints `held <how many were held at some time> of <n> first <policy ever seen on process 1> looks <times it
 *                     looked>`
 *   spin <ms> [idle]  counts for that long, held back by itself with `idle`, and prints `spun <count>`
 *   pace <file>       starts a process that does nothing, again and again, until the file is there; then prints
 *                     `pace <the longest that one took, in ms, with the short sleep before it>`: how far the machine stood still
 *   line <path> <text> [<major> <minor>]    makes the device at path (when numbers are given), writes text to it and stops its output;
 *                     prints `<what> <errno>` for the first step that is refused, or `wrote`
 *   refused           tries calls that reach out of a box and prints the errno of each
 *   ports             reads an I/O port: 0 when that is refused, 9 when it is not
 *   heavy, brood      end slowly, see there
 *   fill              starts processes until there is no room for another, prints `full` and takes every place that becomes free
 *   crash             touches address 0: killed by signal 11, first process or not
 *   nap <rel|until> <ms>    sleeps for that long, or until the wall clock says that much later; prints `nap <how> <ms> <from> <to>` in
 *                     milliseconds of the monotonic clock
 *   walls <ms>        looks at both clocks for that long and prints `wall <when> <step>` in ms for each jump of the wall clock
 *   eat <MiB>         takes and touches that much memory, then sleeps for ever */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <pthread.h>
#include <fcntl.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/io.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/sysmacros.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#define MAX 256

static long long now_ms(void)
{
	struct timespec ts;

	(void)clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

static int policy_of(pid_t pid)
{
	return (int)syscall(SYS_sched_getscheduler, (long)pid);
}

static int watch(int n, int ms)
{
	static pid_t pid[MAX];
	static int held[MAX];
	struct timespec nap = {0, 2000000};
	long long end;
	int first = 0;
	int count = 0;
	int looks = 0;
	int i;

	for (i = 0; i < n; i++) {
		pid[i] = fork();
		if (pid[i] < 0)
			return 1;
		if (pid[i] == 0) {
			(void)setsid();
			for (;;)
				__asm__ volatile("");
		}
	}
	end = now_ms() + ms;
	while (now_ms() < end) {
		(void)nanosleep(&nap, NULL);
		looks++;
		for (i = 0; i < n; i++)
			held[i] |= policy_of(pid[i]) == SCHED_IDLE;
		if (policy_of(1) != SCHED_OTHER)
			first = policy_of(1);
	}
	for (i = 0; i < n; i++) {
		count += held[i];
		(void)kill(pid[i], SIGKILL);
	}
	printf("held %d of %d first %d looks %d\n", count, n, first, looks);
	return 0;
}

static int spin(int ms, int idle)
{
	struct sched_param sp;
	unsigned long long count = 0;
	long long end;

	memset(&sp, 0, sizeof(sp));
	if (idle && syscall(SYS_sched_setscheduler, 0L, (long)SCHED_IDLE, &sp) != 0)
		return 1;
	end = now_ms() + ms;
	while (now_ms() < end)
		count++;
	printf("spun %llu\n", count);
	return 0;
}

static int pace(const char *stop)
{
	struct timespec nap = {0, 20000000};
	long long worst = 0;

	while (access(stop, F_OK) != 0) {
		long long from = now_ms();
		pid_t pid;
		int status;

		(void)nanosleep(&nap, NULL);
		pid = fork();
		if (pid == 0) {
			(void)execl("/proc/self/exe", "hs-compose-case", "nothing", (char *)NULL);
			_exit(1);
		}
		if (pid < 0 || waitpid(pid, &status, 0) != pid || status != 0)
			return 1;
		if (now_ms() - from > worst)
			worst = now_ms() - from;
	}
	printf("pace %lld\n", worst);
	return 0;
}

static int line(int argc, char **argv)
{
	int fd;

	if (argc == 6 && mknod(argv[2], S_IFCHR | 0600, makedev((unsigned)atoi(argv[4]), (unsigned)atoi(argv[5]))) != 0)
		return printf("mknod %d\n", errno) < 0;
	fd = open(argv[2], O_RDWR | O_NOCTTY);
	if (fd < 0)
		return printf("open %d\n", errno) < 0;
	if (dprintf(fd, "%s\n", argv[3]) < 0)
		return printf("write %d\n", errno) < 0;
	printf("wrote\n");
	(void)fflush(stdout);
	(void)tcflow(fd, TCOOFF);
	return 0;
}

/* A call as a 32-bit program makes it. */
static long call32(long nr, long a)
{
	long r;

	__asm__ volatile("int $0x80" : "=a"(r) : "a"(nr), "b"(a), "c"(0L), "d"(0L), "S"(0L), "D"(0L) : "memory", "cc", "r8", "r9", "r10", "r11");
	return (int)r;
}

static void try64(const char *name, long nr, long a, long b, long c)
{
	errno = 0;
	printf("%s %d\n", name, syscall(nr, a, b, c, 0L, 0L) < 0 ? errno : 0);
}

static int refused(void)
{
	static long flags[11] = {CLONE_NEWUSER};

	try64("keyctl", SYS_keyctl, 0, -4, 1);
	try64("add_key", SYS_add_key, (long)"user", (long)"k", (long)"v");
	try64("mount", SYS_mount, (long)"none", (long)"/tmp", (long)"tmpfs");
	try64("unshare", SYS_unshare, CLONE_NEWUSER, 0, 0);
	try64("clone", SYS_clone, CLONE_NEWUSER | SIGCHLD, 0, 0);
	try64("clone3", SYS_clone3, (long)flags, sizeof(flags), 0);
	try64("iopl", SYS_iopl, 3, 0, 0);
	try64("ioperm", SYS_ioperm, 0x3f8, 8, 1);
	try64("syslog", SYS_syslog, 10, 0, 0);
	try64("bpf", SYS_bpf, 0, 0, 0);
	printf("keyctl32 %ld\nunshare32 %ld\ngetpid32 %d\n", -call32(288, 0), -call32(310, CLONE_NEWUSER), call32(20, 0) == getpid());
	return 0;
}

static void no_port(int sig)
{
	(void)sig;
	_exit(0);
}

/* 0 when a read of an I/O port is refused, 9 when it is not. The port is one that nothing listens on. */
static int ports(void)
{
	if (signal(SIGSEGV, no_port) == SIG_ERR)
		return 3;
	(void)inb(0x80);
	return 9;
}

static void __attribute__((noreturn)) fill(void)
{
	int said = 0;

	for (;;) {
		pid_t pid = fork();

		if (pid == 0)
			for (;;)
				(void)pause();
		if (pid > 0)
			continue;
		if (!said) {
			said = 1;
			printf("full\n");
			(void)fflush(stdout);
		}
		(void)usleep(10000); /* a health check that was running had a place, which is free when it has ended: take that too */
	}
}

static void take_one_mib(void)
{
	void *p = mmap(NULL, 1u << 20, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);

	if (p != MAP_FAILED)
		memset(p, 1, 1u << 20);
}

static void put(const char *path)
{
	int fd = open(path, O_WRONLY | O_CREAT, 0666);

	if (fd >= 0)
		(void)close(fd);
}

static void wait_for(const char *path)
{
	while (access(path, F_OK) != 0)
		(void)usleep(10000);
}

/* Has two children: one holds 8 MiB, the other takes more until it is killed for the service's own limit. `ms` later the first becomes the
 * guest's first choice. With `press`. The first waits at a pipe and not for a file: each look for a file that is not there takes some of the
 * kernel's memory for the service, and while the other one is still giving its memory back, that meets the limit again and the first is
 * killed for it, before the guest is short at all. */
static void __attribute__((noreturn)) victim(int ms)
{
	int gone[2];
	char c;
	long long first;
	int status = 0;
	pid_t holds;
	pid_t takes;
	int i;

	wait_for("/v/go");
	if (pipe(gone) != 0)
		_exit(1);
	holds = fork();
	if (holds == 0) {
		int fd = open("/proc/self/oom_score_adj", O_WRONLY);

		for (i = 0; i < 8; i++)
			take_one_mib();
		put("/v/holds");
		if (read(gone[0], &c, 1) != 1)
			_exit(1);
		(void)usleep((useconds_t)ms * 1000u);
		if (fd < 0 || write(fd, "1000", 4) != 4)
			_exit(1);
		put("/v/held");
		for (;;)
			(void)pause();
	}
	wait_for("/v/holds");
	wait_for("/v/near");
	takes = fork();
	if (takes == 0)
		for (;;)
			take_one_mib();
	(void)waitpid(takes, &status, 0);
	first = now_ms();
	if (write(gone[1], "x", 1) != 1)
		_exit(1);
	printf("first %d\n", WIFSIGNALED(status) ? WTERMSIG(status) : 0);
	(void)fflush(stdout);
	(void)waitpid(holds, &status, 0);
	printf("second %d after %lld\n", WIFSIGNALED(status) ? WTERMSIG(status) : 0, now_ms() - first);
	(void)fflush(stdout);
	put("/v/killed");
	for (;;)
		(void)pause();
}

static long available_mib(void)
{
	char line[128];
	long kib = -1;
	FILE *f = fopen("/proc/meminfo", "r");

	while (f != NULL && fgets(line, sizeof(line), f) != NULL)
		if (sscanf(line, "MemAvailable: %ld", &kib) == 1)
			break;
	if (f != NULL)
		(void)fclose(f);
	return kib / 1024;
}

/* Leaves the guest just enough for `victim`, and takes the rest when that holds its part. */
static void __attribute__((noreturn)) press(void)
{
	wait_for("/v/holds");
	while (available_mib() > 30)
		take_one_mib();
	put("/v/near");
	wait_for("/v/held");
	while (access("/v/killed", F_OK) != 0)
		take_one_mib();
	printf("pressed\n");
	(void)fflush(stdout);
	for (;;)
		(void)pause();
}

static int eat(size_t mib)
{
	size_t i;

	for (i = 0; i < mib; i++) {
		void *p = mmap(NULL, 1u << 20, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);

		if (p == MAP_FAILED)
			return 1;
		memset(p, 1, 1u << 20);
	}
	printf("full\n");
	(void)fflush(stdout);
	for (;;)
		(void)pause();
}

/* Ends slowly: a first process is gone only when all of its `n` children are. `ms` after /v/go it says `leaving <time>` and then
 *   exit   leaves with status 3
 *   kill   takes memory until it is killed for the service's own limit
 *   child  stays, and a child of it takes memory until it is killed; `child gone <time>`
 * It does so once: when it is started again it only stays. */
static void __attribute__((noreturn)) brood(int n, int ms, const char *how)
{
	int i;

	for (i = 0; i < n; i++)
		if (fork() == 0)
			for (;;)
				(void)pause();
	put("/v/ready");
	if (access("/v/once", F_OK) == 0)
		for (;;)
			(void)pause();
	put("/v/once");
	while (access("/v/go", F_OK) != 0)
		(void)usleep(1000);
	(void)usleep((useconds_t)ms * 1000u);
	printf("leaving %lld\n", now_ms());
	(void)fflush(stdout);
	if (strcmp(how, "exit") == 0)
		_exit(3);
	if (strcmp(how, "kill") == 0)
		for (;;)
			take_one_mib();
	{
		pid_t takes = fork();

		if (takes == 0)
			for (;;)
				take_one_mib();
		(void)waitpid(takes, NULL, 0);
	}
	printf("child gone %lld\n", now_ms());
	(void)fflush(stdout);
	for (;;)
		(void)pause();
}

/* Ends slowly without children: its `mib` have to be given back first. Like brood, with /v/go, `ms` and `exit` or `kill`, or with
 *   inside  has a child of it send it SIGKILL; `still here` when that did nothing, as for the first process of a process namespace */
static void __attribute__((noreturn)) heavy(int mib, int ms, const char *how)
{
	int i;

	for (i = 0; i < mib; i++)
		take_one_mib();
	put("/v/ready");
	if (access("/v/once", F_OK) == 0)
		for (;;)
			(void)pause();
	put("/v/once");
	while (access("/v/go", F_OK) != 0)
		(void)usleep(1000);
	(void)usleep((useconds_t)ms * 1000u);
	if (strcmp(how, "inside") == 0) {
		pid_t child = fork();

		if (child == 0) {
			printf("leaving %lld\n", now_ms());
			(void)fflush(stdout);
			_exit(kill(getppid(), SIGKILL) != 0);
		}
		(void)waitpid(child, NULL, 0);
		printf("still here\n");
		(void)fflush(stdout);
		for (;;)
			(void)pause();
	}
	printf("leaving %lld\n", now_ms());
	(void)fflush(stdout);
	if (strcmp(how, "kill") == 0)
		for (;;)
			take_one_mib();
	_exit(3);
}

static long long wall_ns(void)
{
	struct timespec ts;

	(void)clock_gettime(CLOCK_REALTIME, &ts);
	return (long long)ts.tv_sec * 1000000000ll + ts.tv_nsec;
}

static int nap(const char *how, int ms)
{
	long long from = now_ms();
	long long wake = wall_ns() + ms * 1000000ll;
	struct timespec until = {wake / 1000000000ll, wake % 1000000000ll};
	struct timespec rel = {ms / 1000, ms % 1000 * 1000000l};
	int rc = strcmp(how, "until") == 0 ? clock_nanosleep(CLOCK_REALTIME, TIMER_ABSTIME, &until, NULL) : nanosleep(&rel, NULL);

	printf("nap %s %d %lld %lld\n", how, ms, from, now_ms());
	return rc != 0;
}

static int walls(int ms)
{
	long long stop = now_ms() + ms;
	long long was = wall_ns() / 1000000 - now_ms();

	while (now_ms() < stop) {
		long long now = wall_ns() / 1000000 - now_ms();

		if (now - was > 50 || was - now > 50) {
			printf("wall %lld %lld\n", now_ms(), now - was);
			(void)fflush(stdout);
			was = now;
		}
		(void)usleep(2000);
	}
	return 0;
}

static void *goes_on(void *unused)
{
	put("/v/ready");
	while (pause() != 0)
		;
	return unused;
}

/* Its first thread leaves and the other one goes on: the program lives. */
static int first_gone(void)
{
	pthread_t t;

	if (pthread_create(&t, NULL, goes_on, NULL) != 0)
		return 1;
	pthread_exit(NULL);
}

int main(int argc, char **argv)
{
	int v = argc > 2 ? atoi(argv[2]) : 0;

	if (argc == 4 && strcmp(argv[1], "watch") == 0 && v > 0 && v <= MAX)
		return watch(v, atoi(argv[3]));
	if (argc >= 3 && strcmp(argv[1], "spin") == 0)
		return spin(v, argc > 3);
	if (argc == 3 && strcmp(argv[1], "pace") == 0)
		return pace(argv[2]);
	if ((argc == 4 || argc == 6) && strcmp(argv[1], "line") == 0)
		return line(argc, argv);
	if (argc == 4 && strcmp(argv[1], "nap") == 0)
		return nap(argv[2], atoi(argv[3]));
	if (argc == 3 && strcmp(argv[1], "walls") == 0)
		return walls(v);
	if (argc == 2 && strcmp(argv[1], "first-gone") == 0)
		return first_gone();
	if (argc == 2 && strcmp(argv[1], "refused") == 0)
		return refused();
	if (argc == 2 && strcmp(argv[1], "ports") == 0)
		return ports();
	if (argc == 2 && strcmp(argv[1], "fill") == 0)
		fill();
	if (argc == 2 && strcmp(argv[1], "nothing") == 0)
		return 0;
	if (argc == 2 && strcmp(argv[1], "crash") == 0)
		*(volatile int *)0 = 1;
	if (argc == 3 && strcmp(argv[1], "victim") == 0)
		victim(v);
	if (argc == 2 && strcmp(argv[1], "press") == 0)
		press();
	if (argc == 3 && strcmp(argv[1], "eat") == 0)
		return eat((size_t)v);
	if (argc == 5 && strcmp(argv[1], "heavy") == 0)
		heavy(v, atoi(argv[3]), argv[4]);
	if (argc == 5 && strcmp(argv[1], "brood") == 0)
		brood(v, atoi(argv[3]), argv[4]);
	return 2;
}
