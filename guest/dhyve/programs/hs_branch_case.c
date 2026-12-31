/* The program of tests/qemu_branch.py: a line of random bytes from the kernel every 50 ms, 200 of them, and in ready mode the
 * seed when it was given one half way. Usage: hs-branch-case plain|ready */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/random.h>
#include <time.h>
#include <unistd.h>

#define LINES 200
#define READ_SEED_AT 150

static void say_ready(void)
{
	int fd = open("/dev/hs/ready", O_WRONLY);

	if (fd < 0 || write(fd, "ready\n", 6) != 6)
		_exit(3);
	(void)close(fd);
}

static void say_seed(void)
{
	char seed[32];
	int fd = open("/dev/hs/seed", O_RDONLY);
	ssize_t n = fd < 0 ? -1 : read(fd, seed, sizeof(seed) - 1);

	if (n <= 0)
		_exit(4);
	seed[n] = '\0';
	printf("program seed %s", seed);
	(void)fflush(stdout);
}

int main(int argc, char **argv)
{
	const struct timespec nap = {0, 50000000};
	int ready = argc > 1 && strcmp(argv[1], "ready") == 0;
	int i;

	if (ready)
		say_ready();
	for (i = 0; i < LINES; i++) {
		unsigned char r[8];

		if (ready && i == READ_SEED_AT)
			say_seed();
		if (getrandom(r, sizeof(r), 0) != (ssize_t)sizeof(r))
			return 5;
		printf("tick %d %02x%02x%02x%02x%02x%02x%02x%02x\n", i, r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]);
		(void)fflush(stdout);
		(void)nanosleep(&nap, NULL);
	}
	return 0;
}
