/* Turns scheduler autogroups off. Linux groups processes by session and shares the CPU between groups first, so a thread
 * demoted to SCHED_IDLE in one session still gets a fair share against a thread of another. Plain POSIX: built for the
 * guest and for host tests (which point it at an ordinary file). */
#ifndef HS_AUTOGROUP_H
#define HS_AUTOGROUP_H

#define HS_AUTOGROUP_PATH "/proc/sys/kernel/sched_autogroup_enabled"

/* Writes 0 to PATH and reads it back. 0 when the file then says 0, and 0 when there is no file (a kernel built without
 * autogroups: they are off already). Otherwise -1 with errno set: the error of the open, the
 * write or the read, or EIO when the file does not say 0 afterwards. */
int hs_autogroup_off(const char *path);

#endif
