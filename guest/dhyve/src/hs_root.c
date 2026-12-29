#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_root.h"

#include <errno.h>
#include <fcntl.h>
#include <net/if.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/socket.h>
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
	    make_node("/dev/urandom", 1, 9, f) != 0 || make_node("/dev/tty", 5, 0, f) != 0)
		return -1;
	if (make_link("/proc/self/fd", "/dev/fd", f) != 0 || make_link("/proc/self/fd/0", "/dev/stdin", f) != 0 ||
	    make_link("/proc/self/fd/1", "/dev/stdout", f) != 0 || make_link("/proc/self/fd/2", "/dev/stderr", f) != 0)
		return -1;
	if (mkdir("/dev/shm", 01777) != 0)
		return bad(f, "mkdir-shm");
	if (chmod("/dev/shm", 01777) != 0)
		return bad(f, "chmod-shm");
	/* /dev is a 1 MiB tmpfs, so shm is a tmpfs of its own, sized as a share of the memory. */
	if (mount("tmpfs", "/dev/shm", "tmpfs", MS_NOSUID | MS_NODEV | MS_NOEXEC, HS_SHM_SIZE) != 0)
		return bad(f, "mount-shm");
	if (mkdir("/dev/pts", 0755) != 0)
		return bad(f, "mkdir-pts");
	/* devpts is optional: a kernel without it still runs programs that need no terminal. With it, /dev/ptmx is the usual
	 * link to the instance's own. */
	if (mount("devpts", "/dev/pts", "devpts", MS_NOSUID | MS_NOEXEC, "mode=0620,ptmxmode=0666") != 0) {
		if (errno != ENODEV)
			return bad(f, "mount-pts");
		return 0;
	}
	return make_link("pts/ptmx", "/dev/ptmx", f);
}

/* The guest starts with every interface down. A server that binds 127.0.0.1 or ::1, or a client that connects to one, needs
 * the loopback interface up; the kernel gives it 127.0.0.1 and ::1 when it comes up. A kernel with no IPv6 has no ::1, and a
 * program that wants it is told so by the kernel. */
static int loopback_up(hs_fail *f)
{
	struct ifreq req;
	int fd = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
	int rc = 0;

	if (fd < 0)
		return errno == EAFNOSUPPORT ? 0 : bad(f, "loopback-socket");
	memset(&req, 0, sizeof(req));
	strncpy(req.ifr_name, "lo", sizeof(req.ifr_name) - 1);
	if (ioctl(fd, SIOCGIFFLAGS, &req) != 0) {
		rc = bad(f, "loopback-flags");
	} else if (!(req.ifr_flags & IFF_UP)) {
		req.ifr_flags = (short)(req.ifr_flags | IFF_UP);
		if (ioctl(fd, SIOCSIFFLAGS, &req) != 0)
			rc = bad(f, "loopback-up");
	}
	if (close(fd) != 0 && rc == 0)
		rc = bad(f, "loopback-close");
	return rc;
}

int hs_root_resize(hs_fail *fail)
{
	if (mount("rootfs", "/", NULL, MS_REMOUNT, HS_ROOT_SIZE) != 0)
		return bad(fail, "remount-root");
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
	if (setup_dev(fail) != 0 || loopback_up(fail) != 0)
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
