#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_copy.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#ifdef __APPLE__
#define st_atim st_atimespec
#define st_mtim st_mtimespec
#endif

/* Closes on the way out of an error, keeping errno. */
static int fail_close(int a, int b)
{
	int e = errno;

	if (a >= 0)
		(void)close(a);
	if (b >= 0)
		(void)close(b);
	errno = e;
	return -1;
}

static int copy_bytes(int in, int out)
{
	char buf[65536];

	for (;;) {
		ssize_t r = read(in, buf, sizeof(buf));
		ssize_t o = 0;

		if (r == 0)
			return 0;
		if (r < 0) {
			if (errno == EINTR)
				continue;
			return -1;
		}
		while (o < r) {
			ssize_t w = write(out, buf + o, (size_t)(r - o));

			if (w < 0 && errno != EINTR)
				return -1;
			if (w > 0)
				o += w;
		}
	}
}

/* The owner first: a change of owner clears the set-user-id bit. */
static int keep_facts(int fd, const struct stat *st)
{
	struct timespec t[2] = {st->st_atim, st->st_mtim};

	return fchown(fd, st->st_uid, st->st_gid) != 0 || fchmod(fd, st->st_mode & 07777) != 0 || futimens(fd, t) != 0 ? -1 : 0;
}

static int copy_regular(int from, int to, const char *name, const struct stat *st)
{
	int in = openat(from, name, O_RDONLY | O_NOFOLLOW | O_CLOEXEC);
	int out;

	if (in < 0)
		return -1;
	out = openat(to, name, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
	if (out < 0 || copy_bytes(in, out) != 0 || keep_facts(out, st) != 0)
		return fail_close(in, out);
	(void)close(in);
	return close(out);
}

static int copy_link(int from, int to, const char *name, const struct stat *st)
{
	char target[PATH_MAX];
	struct timespec t[2] = {st->st_atim, st->st_mtim};
	ssize_t n = readlinkat(from, name, target, sizeof(target) - 1);

	if (n < 0)
		return -1;
	target[n] = '\0';
	return symlinkat(target, to, name) != 0 || fchownat(to, name, st->st_uid, st->st_gid, AT_SYMLINK_NOFOLLOW) != 0 ||
	       utimensat(to, name, t, AT_SYMLINK_NOFOLLOW) != 0 ? -1 : 0;
}

static int copy_dir(int from, int to, const char *name)
{
	int in = openat(from, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
	int out;

	if (in < 0)
		return -1;
	if (mkdirat(to, name, 0700) != 0)
		return fail_close(in, -1);
	out = openat(to, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
	if (out < 0 || hs_copy_tree(in, out) != 0)
		return fail_close(in, out);
	(void)close(in);
	return close(out);
}

#ifndef __APPLE__
static int copy_node(int to, const char *name, const struct stat *st)
{
	return mknodat(to, name, st->st_mode, st->st_rdev) != 0 || fchownat(to, name, st->st_uid, st->st_gid, 0) != 0 ||
	       fchmodat(to, name, st->st_mode & 07777, 0) != 0 ? -1 : 0;
}
#endif

static int copy_entry(int from, int to, const char *name)
{
	struct stat st;

	if (fstatat(from, name, &st, AT_SYMLINK_NOFOLLOW) != 0)
		return -1;
	if (S_ISDIR(st.st_mode))
		return copy_dir(from, to, name);
	if (S_ISREG(st.st_mode))
		return copy_regular(from, to, name, &st);
	if (S_ISLNK(st.st_mode))
		return copy_link(from, to, name, &st);
	if (S_ISSOCK(st.st_mode))
		return 0;
#ifdef __APPLE__
	return 0;
#else
	return copy_node(to, name, &st);
#endif
}

int hs_copy_tree(int from, int to)
{
	struct stat st;
	struct dirent *e;
	DIR *d;
	int fd = openat(from, ".", O_RDONLY | O_DIRECTORY | O_CLOEXEC); /* closedir closes it, and `from` stays the caller's */

	if (fd < 0)
		return -1;
	if (fstat(from, &st) != 0 || (d = fdopendir(fd)) == NULL)
		return fail_close(fd, -1);
	for (errno = 0; (e = readdir(d)) != NULL; errno = 0) {
		if (strcmp(e->d_name, ".") == 0 || strcmp(e->d_name, "..") == 0)
			continue;
		if (copy_entry(from, to, e->d_name) != 0)
			break;
	}
	if (errno != 0) {
		int err = errno;

		(void)closedir(d);
		errno = err;
		return -1;
	}
	(void)closedir(d);
	return keep_facts(to, &st);
}

int hs_copy_file(const char *from, const char *to, unsigned uid, unsigned gid, unsigned mode)
{
	int in = open(from, O_RDONLY | O_CLOEXEC);
	int out;

	if (in < 0)
		return -1;
	out = open(to, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
	if (out < 0 || copy_bytes(in, out) != 0 || fchown(out, uid, gid) != 0 || fchmod(out, (mode_t)mode) != 0)
		return fail_close(in, out);
	(void)close(in);
	return close(out);
}
