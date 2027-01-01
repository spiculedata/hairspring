/* The decisions of the Compose supervisor that need no Linux (experimental): the text of /etc/hosts, the order of the start, the
 * health count, the shares of the output, memory kills, and the list of what to do at a later moment. Pure C: host tests. */
#ifndef HS_COMPOSE_H
#define HS_COMPOSE_H

#include "hs_plan.h"

#include <stdio.h>

/* ---- addresses and names: network n is 10.77.n.0/24, service m has .(m+2) in it ---- */

#define HS_HOST_OF(service) ((service) + 2)

/* The hosts file of service n: itself and every service it shares a network with, one line for each shared network; then
 * the user's own extra hosts. */
void hs_hosts_write(FILE *out, const hs_plan *p, int n);

/* ---- where each service stands before the save ---- */

typedef enum { HS_WAITING = 0, HS_RUNNING, HS_HEALTHY, HS_DONE } hs_state; /* HS_DONE: ended with 0 */

/* 1 when some service waits for n to complete: n is a one-time job and may end with 0. */
int hs_is_job(const hs_plan *p, int n);
/* 1 when everything n waits for is so. */
int hs_may_start(const hs_plan *p, const hs_state *st, int n);
/* 1 when every service but the test is up, and healthy if it has a check, or done if it is a one-time job. */
int hs_all_up(const hs_plan *p, const hs_state *st);

/* The result of one health check that began `since_start_ms` after the service. A failure in the start period does not count.
 * 1 healthy, 0 go on, -1 the retries are used up. */
int hs_health_result(const hs_service *s, unsigned *failures, long long since_start_ms, int code);

/* ---- output: a trial's console bytes, shared out so that no service can use up another's words ----
 *
 * What a service gets depends only on what the services wrote, in the order in which the supervisor read it. */

#define HS_SHARE_TOTAL (512u * 1024u)

typedef struct {
	size_t own[HS_PLAN_SERVICES];     /* what is left of each service's own part, which no other can take */
	size_t reports[HS_PLAN_SERVICES]; /* what is left of its room for reports after a cut */
	size_t pool;                      /* what is promised to nobody, for whoever needs more */
	unsigned char cut[HS_PLAN_SERVICES];
	unsigned char lost[HS_PLAN_SERVICES];  /* a report of it did not fit either */
	unsigned char at[HS_PLAN_SERVICES][3]; /* of its streams O, E and H: between two lines, or in which kind of line */
} hs_share;

/* Half for the test, a quarter split evenly between the other services, and a quarter for whoever needs more. Of the last quarter each
 * service, the test too, has up to 4 KiB for its reports. Zero the whole before the first time. Later it gives new shares, and keeps what line each stream is in. */
void hs_share_init(hs_share *sh, int nservices, int test);

/* What to do with a frame of hs_frame.h. */
#define HS_TAKE 1u     /* write it */
#define HS_CUT_NOW 2u  /* first say that the service is cut from here on */
#define HS_LOST_NOW 4u /* say that a report of it was lost */
#define HS_CLOSE_O 8u  /* before all of that, end the line that stream O, E or H is in: its rest will not come */
#define HS_CLOSE_E 16u
#define HS_CLOSE_H 32u

/* `frame` of a service, which takes `bytes` on the console. After a cut only reports are taken: lines of O or E that the host could read
 * as a violation or as an SDK's event. When in doubt a line counts as one. */
unsigned hs_share_frame(hs_share *sh, int service, const char *frame, size_t len, size_t bytes);

/* ---- memory kills ---- */

typedef struct {
	long long limit; /* `oom`: times the service met a limit of its own */
	long long kills; /* `oom_kill`: its processes killed, for its own limit or for the whole guest */
} hs_memory;

/* The text of a cgroup's memory.events. 0, or -1 when a count is not there. */
int hs_memory_parse(const char *text, hs_memory *m);

/* What has been seen of one service's kills. Starts as zeros. */
typedef struct {
	hs_memory seen;
	long long unspent;  /* times it met its limit for which no kill has been seen yet */
	long long limit_ns; /* when the last of those was seen */
} hs_memory_watch;

/* Takes in one look: how many of its processes were killed since the last one for its own limit, and how many because the whole guest
 * was short. No more are its own than the times it met its limit. The kernel counts the limit first and the kill a moment later, and a
 * look can fall between the two, so a limit that was met is kept in mind; but not for long, for now and then nothing is killed for it. */
void hs_memory_look(hs_memory_watch *w, const hs_memory *now, long long now_ns, long long *own, long long *guests);

/* A record of the kernel's log (what one read of /dev/kmsg gives): 1 when it says that a process was killed because the whole guest was
 * short of memory. The kernel writes one for each such kill, however many there are. A program cannot write one that counts. */
int hs_kmsg_guest_kill(const char *record);
/* The number of the process that such a record says was killed for want of memory, the whole guest's or that of a cgroup; else 0. */
long hs_kmsg_killed(const char *record);

/* The number that a process has in the second of its process namespaces, seen from the first, out of its /proc/<pid>/status. 0: none. */
long hs_second_pid(const char *status);

/* Whether a thread is ending and nothing can change that any more, out of its /proc/<pid>/task/<tid>/stat and status: it has begun to exit,
 * or a SIGKILL waits for it, which is also what the kernel gives each thread when another one ends the program. */
int hs_thread_is_leaving(const char *stat, const char *status);

/* The bytes of files in the text of a cgroup's memory.stat, or -1 when they are not there. Every file of a guest is in memory. */
long long hs_memory_files(const char *text);

/* ---- what to do at a later moment ---- */

#define HS_AGENDA_MAX 128

typedef struct {
	long long when_ns;
	unsigned long long order;
	int kind;
	int arg;
} hs_item;

typedef struct {
	hs_item items[HS_AGENDA_MAX];
	int n;
	unsigned long long next_order;
} hs_agenda;

/* A kernel's release as one number, 6017 for `6.17.0-42-generic`; 0 when it does not begin with two numbers. */
int hs_kernel_number(const char *release);

int hs_agenda_add(hs_agenda *a, long long when_ns, int kind, int arg); /* 0, or -1 when full */
void hs_agenda_drop(hs_agenda *a, int kind, int arg);                 /* arg -1: every item of the kind */
long long hs_agenda_next(const hs_agenda *a);                         /* the time of the first, or -1 */
/* Takes the first item that is due. Items for the same moment come in the order they were added. 1 taken, 0 none due. */
int hs_agenda_take(hs_agenda *a, long long now_ns, hs_item *out);

#endif
