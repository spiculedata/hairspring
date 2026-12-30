/* The user's root: chroot first, then the mounts (so links in the user's tree resolve inside it). Linux only. */
#ifndef HS_ROOT_H
#define HS_ROOT_H

typedef struct {
	const char *stage; /* a short word: "chroot", "mount-proc", ... */
	int err;           /* errno at the failure */
} hs_fail;

#define HS_DATA_DIR "/hs"
#define HS_ROOT_DIR "/hs/root"

/* chroot(HS_ROOT_DIR) and chdir("/"). */
int hs_root_enter(hs_fail *fail);

/* The size of the RAM disk the tree was unpacked into, as a share of the guest's memory. The kernel starts it at
 * half of what the archive does not hold (the host's command line widens that while the archive is unpacked); the tree takes
 * at most half of what is left after 64 MiB (the host's limit, in crates/hairspring-dhyve/src/shape.rs), so the rest is room to write. A percentage of the
 * memory is the same on every boot of a guest of one size. */
#define HS_ROOT_SIZE "size=60%"
/* The size of the tmpfs on /dev/shm, as a share of the guest's memory: what a program that shares memory needs (a database's
 * buffers) and a quarter of it is more than the 1 MiB the small /dev would otherwise give. */
#define HS_SHM_SIZE "mode=1777,size=25%"

/* Remounts the root (the RAM disk the archive was unpacked into) with HS_ROOT_SIZE. Before the tree is counted. */
int hs_root_resize(hs_fail *fail);

/* Inside the root: /proc, /sys (read-only), a small tmpfs /dev (null zero full random urandom tty, fd stdin stdout stderr,
 * ptmx and pts, and shm, which is a tmpfs of its own), /tmp mode 1777 when absent, and the loopback interface up (127.0.0.1
 * and ::1). Missing mount-point directories are created. Sets umask 0 during the work and leaves it at 022. */
int hs_root_mounts(hs_fail *fail);

#endif
