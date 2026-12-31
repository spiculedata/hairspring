/* The present seed as a file: whole at every moment, read-only, replaced and never changed in place. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "../src/hs_seedfile.h"
#include "hs_test.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int holds(int fd, const char *text)
{
	char buf[64];
	ssize_t n = pread(fd, buf, sizeof(buf), 0);

	return n == (ssize_t)strlen(text) && memcmp(buf, text, (size_t)n) == 0;
}

static int entries(const char *dir)
{
	DIR *d = opendir(dir);
	int n = 0;

	while (d != NULL && readdir(d) != NULL)
		n++;
	if (d != NULL)
		(void)closedir(d);
	return n - 2;
}

int main(void)
{
	char path[] = "/tmp/hs-seedfile-XXXXXX";
	struct stat st;
	int dir;
	int old;
	int now;

	if (mkdtemp(path) == NULL)
		return 1;
	dir = open(path, O_RDONLY | O_DIRECTORY);
	umask(077);
	CHECK(hs_seedfile_put(dir, HS_SEEDFILE_FIRST) == 0);
	old = openat(dir, "seed", O_RDONLY);
	CHECK(old >= 0 && holds(old, "0\n"));
	CHECK(fstat(old, &st) == 0 && (st.st_mode & 07777) == 0444);
	CHECK(hs_seedfile_put(dir, "18446744073709551615") == 0);
	now = openat(dir, "seed", O_RDONLY);
	CHECK(now >= 0 && holds(now, "18446744073709551615\n"));
	CHECK(holds(old, "0\n")); /* who had it open still reads the old one whole */
	CHECK(entries(path) == 1);
	CHECK(hs_seedfile_put(dir, "") == -1 && errno == EINVAL);
	CHECK(hs_seedfile_put(dir, "1234567890123456789012345678901") == -1 && errno == EINVAL);
	CHECK(hs_seedfile_put(-1, "1") == -1 && errno == EBADF);
	CHECK(holds(openat(dir, "seed", O_RDONLY), "18446744073709551615\n"));
	CHECK(unlinkat(dir, "seed", 0) == 0 && rmdir(path) == 0);
	TEST_DONE("seedfile");
}
