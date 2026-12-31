/* The program and the commands of tests/qemu_ask.py. Usage: hs-ask-case run | say | exit N | die | flood N | wait | leave | bomb |
 * port | sched | env NAME | args WORD... */
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/io.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static void nap(long ms)
{
	const struct timespec t = {ms / 1000, ms % 1000 * 1000000};

	(void)nanosleep(&t, NULL);
}

/* Counts in memory and in a file, so that a command and a copy can be seen to look at a machine that has run. */
static int run(void)
{
	int i;

	for (i = 0; i < 400; i++) {
		FILE *f = fopen("/tmp/count.new", "w");

		if (f == NULL || fprintf(f, "count %d\n", i) < 0 || fclose(f) != 0 ||
		    rename("/tmp/count.new", "/tmp/count") != 0) /* a reader finds a whole file at any moment */
			return 3;
		printf("tick %d \n", i);
		(void)fflush(stdout);
		nap(50);
	}
	return 0;
}

static int flood(long n)
{
	char line[100];

	memset(line, 'x', sizeof(line));
	line[sizeof(line) - 1] = '\n';
	for (; n > 0; n -= (long)sizeof(line))
		if (write(1, line, sizeof(line)) != (ssize_t)sizeof(line))
			return 3;
	return 9;
}

int main(int argc, char **argv)
{
	const char *what = argc > 1 ? argv[1] : "";
	int i;

	if (strcmp(what, "run") == 0)
		return run();
	if (strcmp(what, "say") == 0) {
		FILE *f = fopen("/tmp/count", "r");
		char text[32] = "";

		if (f == NULL || fgets(text, sizeof(text), f) == NULL)
			return 3;
		printf("sees %s", text);
		(void)fflush(stdout);
		fprintf(stderr, "to stderr \x1b[31m\n");
		printf("no newline");
		return 0;
	}
	if (strcmp(what, "exit") == 0 && argc > 2)
		return atoi(argv[2]);
	if (strcmp(what, "die") == 0)
		return raise(SIGTERM);
	if (strcmp(what, "flood") == 0 && argc > 2)
		return flood(atol(argv[2]));
	if (strcmp(what, "wait") == 0) {
		(void)signal(SIGTERM, SIG_IGN);
		printf("waiting\n");
		(void)fflush(stdout);
		for (;;)
			nap(1000);
	}
	if (strcmp(what, "leave") == 0) { /* a child that keeps the pipe open */
		if (fork() == 0)
			for (;;)
				nap(1000);
		printf("left one\n");
		return 0;
	}
	if (strcmp(what, "bomb") == 0)
		for (;;)
			(void)fork();
	if (strcmp(what, "port") == 0) {
		(void)outb(0, 0x80);
		printf("wrote to a port\n");
		return 0;
	}
	if (strcmp(what, "sched") == 0) {
		printf("policy %ld\n", syscall(SYS_sched_getscheduler, 0));
		return 0;
	}
	if (strcmp(what, "env") == 0 && argc > 2) {
		const char *v = getenv(argv[2]);
		char cwd[64];

		printf("%s in %s\n", v != NULL ? v : "(none)", getcwd(cwd, sizeof(cwd)));
		return 0;
	}
	if (strcmp(what, "args") == 0) {
		for (i = 2; i < argc; i++)
			printf("[%s]\n", argv[i]);
		return 0;
	}
	return 2;
}
