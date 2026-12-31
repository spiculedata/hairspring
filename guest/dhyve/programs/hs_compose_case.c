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
 *   fill              starts processes until there is no room for another, prints `full` and stays
 *   crash             touches address 0: killed by signal 11, first process or not
 *   eat <MiB>         takes and touches that much memory, then sleeps for ever */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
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

static void __attribute__((noreturn)) fill(void)
{
	for (;;) {
		pid_t pid = fork();

		if (pid < 0)
			break;
		if (pid == 0)
			for (;;)
				(void)pause();
	}
	printf("full\n");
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
	if (argc == 2 && strcmp(argv[1], "refused") == 0)
		return refused();
	if (argc == 2 && strcmp(argv[1], "fill") == 0)
		fill();
	if (argc == 2 && strcmp(argv[1], "nothing") == 0)
		return 0;
	if (argc == 2 && strcmp(argv[1], "crash") == 0)
		*(volatile int *)0 = 1;
	if (argc == 3 && strcmp(argv[1], "eat") == 0)
		return eat((size_t)v);
	return 2;
}
