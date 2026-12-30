/* Small programs for the guest tests: one case per name, each doing one thing the launcher must report exactly.
 * Usage: hs-case <name> [args]. Not part of the shipped image; only the test targets carry it. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/statvfs.h>
#include <sys/wait.h>
#include <unistd.h>

#define FLOOD_BYTES (1024u * 1024u)
#define EVENT_LINE 4096u
#define MAP_BYTES ((size_t)4 << 30)
#define BIG_PIPE_BYTES (1024 * 1024)
#define BIG_PIPE_WRITE (300u * 1024u)
#define VIOLATION_LINE "HAIRSPRING_VIOLATION: the last line of a large write\n"

static void put(int fd, const void *buf, size_t n)
{
	const char *p = buf;

	while (n > 0) {
		ssize_t w = write(fd, p, n);

		if (w < 0) {
			if (errno == EINTR)
				continue;
			_exit(97);
		}
		p += w;
		n -= (size_t)w;
	}
}

static void puts_fd(int fd, const char *s)
{
	put(fd, s, strlen(s));
}

static void flood(void)
{
	char line[64];
	size_t sent = 0;
	unsigned i = 0;

	while (sent < FLOOD_BYTES) {
		int n = snprintf(line, sizeof(line), "flood line %u of the cut test\n", i++);

		if (n < 0)
			_exit(98);
		put(1, line, (size_t)n);
		sent += (size_t)n;
	}
}

static void eat_memory(void)
{
	/* A mapping that is not counted against the commit limit, then every page touched: the kernel's OOM kill ends it. */
	size_t len = MAP_BYTES;
	char *p = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
	size_t i;

	if (p == MAP_FAILED)
		_exit(94);
	for (i = 0; i < len; i += 4096)
		p[i] = 1;
	_exit(0); /* only reached when the machine has more memory than the mapping */
}

/* Opens the console through the init process's own descriptor, as any program that can read /proc can. */
static void write_to_console(const char *text)
{
	int fd = open("/proc/1/fd/1", O_WRONLY);

	if (fd < 0)
		_exit(93);
	put(fd, text, strlen(text));
	(void)close(fd);
}

/* Makes the pipe behind stdout as large as allowed, fills it in one go and leaves at once: what is in it when the program
 * ends is far more than the launcher reads in a few turns, and the last line is the one that matters. */
static void big_pipe_then_violation(void)
{
	static char line[64];
	size_t sent = 0;
	unsigned i = 0;

	if (fcntl(1, F_SETPIPE_SZ, BIG_PIPE_BYTES) < 0)
		_exit(92);
	while (sent < BIG_PIPE_WRITE) {
		int n = snprintf(line, sizeof(line), "filler line %u of the large write\n", i++);

		if (n < 0)
			_exit(98);
		put(1, line, (size_t)n);
		sent += (size_t)n;
	}
	puts_fd(1, VIOLATION_LINE);
	_exit(0);
}

static void print_info(int argc, char **argv)
{
	char cwd[512];
	int i;

	if (getcwd(cwd, sizeof(cwd)) == NULL)
		_exit(96);
	printf("cwd=%s\n", cwd);
	for (i = 0; i < argc; i++)
		printf("arg%d=%s\n", i, argv[i]);
	printf("seed=%s\n", getenv("HAIRSPRING_SEED") ? getenv("HAIRSPRING_SEED") : "(unset)");
	printf("proc=%s\n", getenv("HAIRSPRING_PROC") ? getenv("HAIRSPRING_PROC") : "(unset)");
	printf("home=%s\n", getenv("HOME") ? getenv("HOME") : "(unset)");
	printf("pid=%d\n", (int)getpid());
	fflush(stdout);
}

static void print_getrandom(void)
{
	unsigned char b[16];
	size_t i;

	if (getrandom(b, sizeof(b), 0) != (ssize_t)sizeof(b))
		_exit(95);
	printf("getrandom=");
	for (i = 0; i < sizeof(b); i++)
		printf("%02x", b[i]);
	printf("\n");
	fflush(stdout);
}

/* What is left to a program once its tree is unpacked: the free bytes the root reports, the memory the kernel says is
 * available, and how much the program can actually write to /tmp (in the root) before the disk is full. Measured, not
 * calculated: this is where the figures in the docs come from. The files it writes stay in the guest's memory. */
static void print_room(void)
{
	static char block[1 << 20];
	struct statvfs sv;
	char line[128];
	unsigned long long mem_total = 0, mem_avail = 0, written = 0;
	FILE *meminfo = fopen("/proc/meminfo", "r");
	int fd;
	ssize_t n;

	while (meminfo != NULL && fgets(line, sizeof(line), meminfo) != NULL) {
		sscanf(line, "MemTotal: %llu kB", &mem_total);
		sscanf(line, "MemAvailable: %llu kB", &mem_avail);
	}
	if (meminfo != NULL)
		fclose(meminfo);
	if (statvfs("/", &sv) == 0)
		printf("root_free_kib=%llu\n", (unsigned long long)sv.f_bavail * sv.f_frsize / 1024);
	printf("mem_total_kib=%llu mem_available_kib=%llu\n", mem_total, mem_avail);
	fflush(stdout);
	fd = open("/tmp/room", O_WRONLY | O_CREAT | O_TRUNC, 0600);
	while (fd >= 0 && (n = write(fd, block, sizeof(block))) > 0)
		written += n == (ssize_t)sizeof(block);
	printf("written_before_full_mib=%llu errno=%d\n", written, errno);
}

/* "fill": writes 1 MiB blocks into /tmp until the disk is full, says so, and exits 1 as a program that did not expect it would. */
static int fill_disk(void)
{
	static char block[1 << 20];
	unsigned long long written = 0;
	int fd = open("/tmp/fill", O_WRONLY | O_CREAT | O_TRUNC, 0600);
	ssize_t n;

	/* The last block may be written in part; the write after it is the one that fails, and says why. */
	while (fd >= 0 && (n = write(fd, block, sizeof(block))) > 0)
		written += n == (ssize_t)sizeof(block);
	printf("FILL written_mib=%llu errno=%d (%s)\n", written, errno, strerror(errno));
	return 1;
}

/* "heap N": takes N MiB of memory and touches every page, then exits 0. When the guest has less it runs out of memory. */
static int take_heap(const char *mib)
{
	size_t bytes = (size_t)strtoul(mib, NULL, 10) << 20, at;
	char *p = malloc(bytes);

	if (p == NULL) {
		puts("HEAP malloc failed");
		return 1;
	}
	for (at = 0; at < bytes; at += 4096)
		p[at] = 1;
	printf("HEAP took %s MiB\n", mib);
	return 0;
}

int main(int argc, char **argv)
{
	const char *c = argc > 1 ? argv[1] : "";

	if (strcmp(c, "pass") == 0) {
		puts("ok");
		return 0;
	}
	if (strcmp(c, "exit3") == 0)
		return 3;
	if (strcmp(c, "exit130") == 0)
		return 130;
	if (strcmp(c, "sig9") == 0) {
		kill(getpid(), SIGKILL);
		pause();
	}
	if (strcmp(c, "cut") == 0) {
		flood();
		return 0;
	}
	if (strcmp(c, "oom") == 0)
		eat_memory();
	if (strcmp(c, "spin") == 0) {
		volatile unsigned long x = 0;

		for (;;)
			x++;
	}
	if (strcmp(c, "forged-hang") == 0) {
		puts("HS_EXIT 0 0");
		fflush(stdout);
		for (;;)
			pause();
	}
	if (strcmp(c, "console-forge") == 0) {
		write_to_console("HS_EXIT 0 0\n");
		for (;;)
			pause();
	}
	if (strcmp(c, "console-forge-exit") == 0) {
		write_to_console("HS_EXIT 0 0\n");
		return 0;
	}
	if (strcmp(c, "console-noise") == 0) {
		write_to_console("a line nothing in the guest writes\n");
		return 0;
	}
	if (strcmp(c, "big-pipe") == 0)
		big_pipe_then_violation();
	if (strcmp(c, "ready") == 0) {
		puts("before HS_READY after");
		fputs("HS_READY on stderr\n", stderr);
		puts("HS_READY");
		return 0;
	}
	if (strcmp(c, "longline") == 0) {
		char line[EVENT_LINE + 1];

		memset(line, 'k', EVENT_LINE);
		line[EVENT_LINE - 1] = '\n';
		put(1, line, EVENT_LINE);
		return 0;
	}
	if (strcmp(c, "event-err") == 0) {
		char line[EVENT_LINE + 1];

		memset(line, 'e', EVENT_LINE);
		line[EVENT_LINE - 1] = '\n';
		put(2, "partial stdout line, no newline yet ", 36);
		put(2, line, EVENT_LINE);
		return 1;
	}
	if (strcmp(c, "noeol") == 0) {
		puts_fd(1, "no newline at the end");
		return 0;
	}
	if (strcmp(c, "bytes") == 0) {
		unsigned char all[256 + 1];
		int i;

		for (i = 0; i < 256; i++)
			all[i] = (unsigned char)i;
		all[10] = 'N'; /* keep the line whole: LF would end it */
		all[256] = '\n';
		put(1, all, sizeof(all));
		return 0;
	}
	if (strcmp(c, "child") == 0) {
		pid_t p = fork();

		if (p == 0) {
			sleep(30); /* a leftover child: killed, not waited for */
			puts_fd(1, "leftover child printed after the parent ended\n");
			_exit(0);
		}
		puts("parent done");
		return 0;
	}
	if (strcmp(c, "info") == 0) {
		print_info(argc, argv);
		return 0;
	}
	if (strcmp(c, "getrandom") == 0) {
		print_getrandom();
		return 0;
	}
	if (strcmp(c, "stdin") == 0) {
		char b[8];
		ssize_t n = read(0, b, sizeof(b));

		printf("stdin read=%zd\n", n);
		return 0;
	}
	if (strcmp(c, "fill") == 0)
		return fill_disk();
	if (strcmp(c, "heap") == 0 && argc > 2)
		return take_heap(argv[2]);
	if (strcmp(c, "room") == 0) {
		print_room();
		return 0;
	}
	if (strcmp(c, "dev") == 0) {
		static const char *const names[] = {"/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom",
						    "/dev/stdout", "/dev/shm", "/proc/self", "/tmp", "/dev/console", "/dev/mem"};
		size_t i;

		for (i = 0; i < sizeof(names) / sizeof(names[0]); i++)
			printf("%s %s\n", names[i], access(names[i], F_OK) == 0 ? "present" : "absent");
		return 0;
	}
	fprintf(stderr, "hs-case: unknown case '%s'\n", c);
	return 64;
}
