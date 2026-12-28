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

/* Inside the root: /proc, /sys (read-only), a small tmpfs /dev (null zero full random urandom, fd stdin stdout stderr,
 * shm, pts), and /tmp mode 1777 when absent. Missing mount-point directories are created. Sets umask 0 during the
 * work and leaves it at 022. */
int hs_root_mounts(hs_fail *fail);

#endif
