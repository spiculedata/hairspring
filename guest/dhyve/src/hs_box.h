/* One service's box (experimental): its view of the file system, its processes, network, host name and shared memory, and the start of
 * its program. The functions named *_child run in the new process and never come back. Linux only.
 *
 * Where things are in the guest, outside every box:
 *   /hs/root/images/<k>   the unpacked images, shared and never written
 *   /hs/root/binds/<k>    copies of the user's folders or files
 *   /hs/root/files/<k>    secrets and configs
 *   /hs/run/s<n>/         service n: up and work (its private changes), root (image and changes together), hosts, hostname, resolv, f<i>
 *   /hs/run/v<i>          the volumes
 * A box can be made again for a service that was stopped: the changes, like in a container that is restarted, are still there. */
#ifndef HS_BOX_H
#define HS_BOX_H

#include "hs_plan.h"

#include <signal.h>
#include <sys/types.h>

#define HS_TREES "/hs/root"
#define HS_RUN "/hs/run"
#define HS_CGROUPS "/sys/fs/cgroup"
#define HS_ASK_PIPE "/dev/hs/faults"
#define HS_ASK_DONE_PIPE "/dev/hs/faults-done"

/* What a new process tells the supervisor: that the box is set up (stage is empty), or what failed. When its program starts the
 * pipe closes without a word. */
typedef struct {
	char stage[24];
	int err;
} hs_word;

/* What the supervisor tells the new process: first that its cables are there, then to start the program. */
typedef struct {
	char seed[24]; /* the test service's seed, or empty */
} hs_go;

typedef struct {
	const hs_plan *plan;
	int n;
	int go_fd;   /* read end of the hs_go pipe */
	int word_fd; /* write end of the hs_word pipe */
	int out_fd;
	int err_fd;
	int end_fd; /* write end of a pipe on which an init (`init: true`) says how its program ended: the int of wait(), once. Else -1 */
	int asks;   /* the service may ask for a time without faults: its /dev gets the two pipes HS_ASK_PIPE and HS_ASK_DONE_PIPE */
	const unsigned char *volume_used; /* for each volume: it has had its first content */
	const sigset_t *mask;             /* the signal mask the program starts with */
} hs_box;

/* In the supervisor, before the first start: the folders, the joined image, and the files that are the service's own. */
int hs_box_prepare(const hs_plan *p, int n, hs_word *w);

/* In the supervisor, once, when HS_RUN is there: the files that all boxes share. 0, or -1 with errno. */
int hs_box_shared(void);

/* The folder that every box sees at HS_SEEDFILE_DIR, read-only (hs_seedfile.h). The supervisor makes it and writes in it. */
#define HS_BOX_SEED HS_RUN "/seed"

/* The new process of service n, in namespaces of its own. */
void hs_box_child(const hs_box *b) __attribute__((noreturn));

/* A health check of service n: enters the namespaces of its first process and runs the check there, in a session of its own. The
 * caller has put the new process in the service's process namespace already. What goes wrong before the program runs is said to
 * word_fd ("enter" when it is not in the service yet); a check has none, and ends with 125. */
void hs_box_health_child(const hs_box *b, pid_t service) __attribute__((noreturn));

#endif
