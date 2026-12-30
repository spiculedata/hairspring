#define _GNU_SOURCE
#include "../src/hs_autogroup.h"
#include "hs_test.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int write_text(const char *path, const char *text)
{
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0644);
	ssize_t n;

	if (fd < 0)
		return -1;
	n = write(fd, text, strlen(text));
	return close(fd) == 0 && n == (ssize_t)strlen(text) ? 0 : -1;
}

static void read_text(const char *path, char *out, size_t cap)
{
	int fd = open(path, O_RDONLY);
	ssize_t n = fd < 0 ? -1 : read(fd, out, cap - 1);

	out[n < 0 ? 0 : n] = '\0';
	if (fd >= 0)
		(void)close(fd);
}

int main(void)
{
	char dir[] = "/tmp/hs-autogroup-test.XXXXXX";
	char path[300];
	char got[16];

	if (mkdtemp(dir) == NULL)
		return 1;
	snprintf(path, sizeof(path), "%s/enabled", dir);

	/* the setting is on: it is written to 0 and reads back 0 */
	CHECK(write_text(path, "1\n") == 0);
	CHECK(hs_autogroup_off(path) == 0);
	read_text(path, got, sizeof(got));
	CHECK(got[0] == '0');

	/* already off: fine */
	CHECK(hs_autogroup_off(path) == 0);

	/* no such file: a kernel without autogroups; nothing to turn off, so not a failure (a missing folder above it is) */
	snprintf(path, sizeof(path), "%s/absent", dir);
	CHECK(hs_autogroup_off(path) == 0); /* no file: a kernel without autogroups, already off */

	/* a file that takes the write but does not hold it (the read finds nothing): EIO, never success */
	errno = 0;
	CHECK(hs_autogroup_off("/dev/null") == -1 && errno == EIO);

	/* a file that cannot be written */
	snprintf(path, sizeof(path), "%s/locked", dir);
	CHECK(write_text(path, "1\n") == 0 && chmod(path, 0444) == 0);
	if (geteuid() != 0) {
		errno = 0;
		CHECK(hs_autogroup_off(path) == -1 && errno == EACCES);
	}
	snprintf(path, sizeof(path), "rm -rf '%s'", dir);
	if (system(path) != 0)
		fprintf(stderr, "could not remove %s\n", dir);
	TEST_DONE("autogroup");
}
