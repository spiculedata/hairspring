#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_root.h"

#include <errno.h>
#include <fcntl.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <sys/types.h>
#include <unistd.h>

static int bad(hs_fail *f, const char *stage)
{
	f->stage = stage;
	f->err = errno;
	return -1;
}

int hs_root_enter(hs_fail *fail)
{
	if (chroot(HS_ROOT_DIR) != 0)
		return bad(fail, "chroot");
	if (chdir("/") != 0)
		return bad(fail, "chdir");
	return 0;
}

/* mkdir that accepts a directory already there. */
static int make_dir(const char *path, mode_t mode, hs_fail *f, const char *stage)
{
	if (mkdir(path, mode) != 0 && errno != EEXIST)
		return bad(f, stage);
	return 0;
}

static int make_node(const char *path, unsigned maj, unsigned min, hs_fail *f)
{
	if (mknod(path, S_IFCHR | 0666, makedev(maj, min)) != 0)
		return bad(f, "mknod");
	return 0;
}

static int make_link(const char *target, const char *path, hs_fail *f)
{
	if (symlink(target, path) != 0)
		return bad(f, "symlink");
	return 0;
}

static int setup_dev(hs_fail *f)
{
	if (make_dir("/dev", 0755, f, "mkdir-dev") != 0)
		return -1;
	if (mount("tmpfs", "/dev", "tmpfs", MS_NOSUID | MS_NOEXEC, "mode=0755,size=1m") != 0)
		return bad(f, "mount-dev");
	if (make_node("/dev/null", 1, 3, f) != 0 || make_node("/dev/zero", 1, 5, f) != 0 ||
	    make_node("/dev/full", 1, 7, f) != 0 || make_node("/dev/random", 1, 8, f) != 0 ||
	    make_node("/dev/urandom", 1, 9, f) != 0)
		return -1;
	if (make_link("/proc/self/fd", "/dev/fd", f) != 0 || make_link("/proc/self/fd/0", "/dev/stdin", f) != 0 ||
	    make_link("/proc/self/fd/1", "/dev/stdout", f) != 0 || make_link("/proc/self/fd/2", "/dev/stderr", f) != 0)
		return -1;
	if (mkdir("/dev/shm", 01777) != 0)
		return bad(f, "mkdir-shm");
	if (chmod("/dev/shm", 01777) != 0)
		return bad(f, "chmod-shm");
	if (mkdir("/dev/pts", 0755) != 0)
		return bad(f, "mkdir-pts");
	/* devpts is optional: a kernel without it still runs programs that need no terminal. */
	if (mount("devpts", "/dev/pts", "devpts", MS_NOSUID | MS_NOEXEC, "mode=0620,ptmxmode=0666") != 0 && errno != ENODEV)
		return bad(f, "mount-pts");
	return 0;
}

int hs_root_mounts(hs_fail *fail)
{
	struct stat st;

	umask(0);
	if (make_dir("/proc", 0555, fail, "mkdir-proc") != 0)
		return -1;
	if (mount("proc", "/proc", "proc", MS_NOSUID | MS_NODEV | MS_NOEXEC, NULL) != 0)
		return bad(fail, "mount-proc");
	if (make_dir("/sys", 0555, fail, "mkdir-sys") != 0)
		return -1;
	if (mount("sysfs", "/sys", "sysfs", MS_NOSUID | MS_NODEV | MS_NOEXEC | MS_RDONLY, NULL) != 0)
		return bad(fail, "mount-sys");
	if (setup_dev(fail) != 0)
		return -1;
	if (lstat("/tmp", &st) != 0) {
		if (errno != ENOENT)
			return bad(fail, "stat-tmp");
		if (mkdir("/tmp", 01777) != 0)
			return bad(fail, "mkdir-tmp");
		if (chmod("/tmp", 01777) != 0)
			return bad(fail, "chmod-tmp");
	}
	umask(022);
	return 0;
}
