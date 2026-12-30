#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_autogroup.h"

#include <errno.h>
#include <fcntl.h>
#include <unistd.h>

int hs_autogroup_off(const char *path)
{
	static const char ZERO[] = "0";
	char got[4];
	ssize_t n;
	int e;
	int fd = open(path, O_WRONLY | O_CLOEXEC);

	if (fd < 0)
		return errno == ENOENT ? 0 : -1; /* a kernel without autogroups has no file: nothing to turn off */
	n = write(fd, ZERO, 1);
	e = errno;
	if (close(fd) != 0 && n == 1)
		return -1;
	if (n != 1) {
		errno = n < 0 ? e : EIO;
		return -1;
	}
	fd = open(path, O_RDONLY | O_CLOEXEC);
	if (fd < 0)
		return -1;
	n = read(fd, got, sizeof(got));
	e = errno;
	if (close(fd) != 0 && n > 0)
		return -1;
	if (n < 0) {
		errno = e;
		return -1;
	}
	if (n < 1 || got[0] != '0' || (n > 1 && got[1] != '\n')) {
		errno = EIO;
		return -1;
	}
	return 0;
}
