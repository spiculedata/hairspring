/* The first content of a volume: a folder's tree copied into another, in a temporary folder. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "../src/hs_copy.h"
#include "hs_test.h"

#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int put(const char *path, const char *text, mode_t mode)
{
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0600);
	size_t n = strlen(text);
	int ok = fd >= 0 && write(fd, text, n) == (ssize_t)n && fchmod(fd, mode) == 0;

	return fd >= 0 && close(fd) == 0 && ok;
}

static int same_text(const char *path, const char *text)
{
	char buf[256];
	int fd = open(path, O_RDONLY);
	ssize_t n;

	if (fd < 0)
		return 0;
	n = read(fd, buf, sizeof(buf));
	(void)close(fd);
	return n == (ssize_t)strlen(text) && memcmp(buf, text, (size_t)n) == 0;
}

int main(void)
{
	char dir[] = "/tmp/hs-copy-XXXXXX";
	struct timespec old[2] = {{1000, 0}, {86400, 0}};
	struct stat st;
	char link[64];
	ssize_t n;
	int from;
	int to;

	if (mkdtemp(dir) == NULL || chdir(dir) != 0) {
		perror("a temporary folder");
		return 1;
	}
	CHECK(mkdir("a", 0750) == 0 && mkdir("a/sub", 0700) == 0 && mkdir("a/sub/deep", 0711) == 0 && mkdir("b", 0755) == 0);
	CHECK(put("outside", "not me", 0644) && put("a/file", "one", 0640) && put("a/sub/deep/two", "2", 04755) && put("a/empty", "", 0444));
	CHECK(symlink("../outside", "a/link") == 0 && symlink("nowhere", "a/sub/dangling") == 0);
	CHECK(utimensat(AT_FDCWD, "a/file", old, 0) == 0 && utimensat(AT_FDCWD, "a/sub", old, 0) == 0 && utimensat(AT_FDCWD, "a", old, 0) == 0);
	from = open("a", O_RDONLY | O_DIRECTORY);
	to = open("b", O_RDONLY | O_DIRECTORY);
	CHECK(from >= 0 && to >= 0 && hs_copy_tree(from, to) == 0);
	CHECK(same_text("b/file", "one") && same_text("b/sub/deep/two", "2") && same_text("b/empty", ""));
	CHECK(stat("b", &st) == 0 && (st.st_mode & 07777) == 0750 && st.st_mtime == 86400);
	CHECK(stat("b/file", &st) == 0 && (st.st_mode & 07777) == 0640 && st.st_mtime == 86400);
	CHECK(stat("b/sub", &st) == 0 && (st.st_mode & 07777) == 0700 && st.st_mtime == 86400);
	CHECK(stat("b/sub/deep/two", &st) == 0 && (st.st_mode & 07777) == 04755);
	CHECK(stat("b/empty", &st) == 0 && (st.st_mode & 07777) == 0444);
	n = readlink("b/link", link, sizeof(link));
	CHECK(n == 10 && memcmp(link, "../outside", 10) == 0);
	CHECK(lstat("b/sub/dangling", &st) == 0 && S_ISLNK(st.st_mode));
	CHECK(fcntl(from, F_GETFD) >= 0 && fcntl(to, F_GETFD) >= 0); /* both stay the caller's */
	/* a name that is there already is an error, never written over */
	CHECK(hs_copy_tree(from, to) != 0 && errno == EEXIST && same_text("b/file", "one"));
	CHECK(hs_copy_file("a/file", "c", getuid(), getgid(), 0400) == 0 && same_text("c", "one") && stat("c", &st) == 0 && (st.st_mode & 07777) == 0400);
	CHECK(hs_copy_file("a/none", "d", getuid(), getgid(), 0400) != 0 && errno == ENOENT);
	(void)close(from);
	(void)close(to);
	CHECK(unlink("a/file") == 0 && unlink("a/sub/deep/two") == 0 && unlink("a/empty") == 0 && unlink("a/link") == 0 && unlink("a/sub/dangling") == 0 &&
	      rmdir("a/sub/deep") == 0 && rmdir("a/sub") == 0 && rmdir("a") == 0 && unlink("b/file") == 0 && unlink("b/sub/deep/two") == 0 &&
	      unlink("b/empty") == 0 && unlink("b/link") == 0 && unlink("b/sub/dangling") == 0 && rmdir("b/sub/deep") == 0 && rmdir("b/sub") == 0 &&
	      rmdir("b") == 0 && unlink("c") == 0 && unlink("outside") == 0 && chdir("/") == 0 && rmdir(dir) == 0);
	TEST_DONE("copy");
}
