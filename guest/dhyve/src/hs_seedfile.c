/* The present seed as a file. See hs_seedfile.h. */
#include "hs_seedfile.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

#define NAME "seed"
#define NEXT ".seed"

int hs_seedfile_put(int dir, const char *seed_text)
{
	char line[32];
	int n = snprintf(line, sizeof(line), "%s\n", seed_text);
	int fd;
	int bad;

	if (n < 2 || n >= (int)sizeof(line)) {
		errno = EINVAL;
		return -1;
	}
	fd = openat(dir, NEXT, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0444);
	if (fd < 0)
		return -1;
	bad = write(fd, line, (size_t)n) != n || fchmod(fd, 0444) != 0; /* whatever the umask is */
	if (close(fd) != 0 || bad) {
		int e = errno;

		(void)unlinkat(dir, NEXT, 0);
		errno = e;
		return -1;
	}
	return renameat(dir, NEXT, dir, NAME);
}
