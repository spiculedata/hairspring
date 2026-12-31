/* hs-choose: a choice from the seed, for scripts.
 *
 *   hs-choose 6                 prints a number from 0 to 5
 *   hs-choose red green blue    prints one of the words
 *
 * Under hs-run each started command has choices of its own: one more choice in one command does not move those of another. Without
 * a seed the choice is random, so that a script runs anywhere. The choice is also said on stderr. Exits 2 when it cannot choose. */
#include "hs_mix.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define MISUSED 2

static int refuse(const char *why)
{
	(void)fprintf(stderr, "hs-choose: %s\n", why);
	return -1;
}

static int is_number(const char *text, uint64_t *n)
{
	char *end;

	errno = 0;
	*n = strtoull(text, &end, 10);
	return text[0] >= '0' && text[0] <= '9' && *end == '\0' && errno == 0;
}

/* Which choice of the command this is: the size of a file that grows by a byte with each. Only one writer gets each place. */
static int count_up(const char *path, uint64_t *number)
{
	struct flock whole = {.l_type = F_WRLCK, .l_whence = SEEK_SET};
	struct stat st;
	int fd = open(path, O_WRONLY | O_APPEND | O_CLOEXEC), ok;

	if (fd < 0)
		return refuse("the file in HAIRSPRING_CHOICES cannot be opened");
	while ((ok = fcntl(fd, F_SETLKW, &whole)) != 0 && errno == EINTR)
		;
	ok = ok == 0 && fstat(fd, &st) == 0 && write(fd, ".", 1) == 1;
	(void)close(fd);
	if (!ok)
		return refuse("the file in HAIRSPRING_CHOICES cannot be written");
	*number = (uint64_t)st.st_size;
	return 0;
}

static int open_stream(hs_stream *s, uint64_t *number)
{
	const char *seed = getenv("HAIRSPRING_SEED"), *command = getenv("HAIRSPRING_COMMAND");
	const char *start = getenv("HAIRSPRING_START"), *choices = getenv("HAIRSPRING_CHOICES");
	uint64_t seeded, started;
	int fd;

	*number = 0;
	if (seed == NULL || seed[0] == '\0') {
		fd = open("/dev/urandom", O_RDONLY | O_CLOEXEC);
		if (fd < 0 || read(fd, &s->state, sizeof(s->state)) != (ssize_t)sizeof(s->state))
			return refuse("there is no seed and no /dev/urandom");
		(void)close(fd);
		return 0;
	}
	if (command == NULL || start == NULL || choices == NULL)
		return refuse("there is a seed, but hs-run did not start this script, so the same choice would come each time; "
			      "start it with: hs-run --first ./script");
	if (!is_number(seed, &seeded) || !is_number(start, &started))
		return refuse("HAIRSPRING_SEED or HAIRSPRING_START is no number");
	if (count_up(choices, number) != 0)
		return -1;
	hs_stream_open(s, seeded, command, started);
	hs_stream_open(s, hs_stream_next(s), "choice", *number);
	return 0;
}

int main(int argc, char **argv)
{
	uint64_t options = (uint64_t)argc - 1, number, chosen;
	int count_given = argc == 2;
	hs_stream s;

	if (argc < 2 || (count_given && (!is_number(argv[1], &options) || options == 0))) {
		(void)refuse("give a number above 0, or two words or more");
		return MISUSED;
	}
	if (open_stream(&s, &number) != 0)
		return MISUSED;
	chosen = hs_stream_below(&s, options);
	if (count_given) {
		(void)fprintf(stderr, "hs-choose: choice %llu: %llu of %llu\n", (unsigned long long)number,
			      (unsigned long long)chosen, (unsigned long long)options);
		return printf("%llu\n", (unsigned long long)chosen) > 0 ? 0 : MISUSED;
	}
	(void)fprintf(stderr, "hs-choose: choice %llu: %s\n", (unsigned long long)number, argv[1 + chosen]);
	return printf("%s\n", argv[1 + chosen]) > 0 ? 0 : MISUSED;
}
