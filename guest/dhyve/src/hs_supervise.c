/* hs-supervise: runs the services of a Compose file inside one guest (experimental). It takes the place of hs-launch in a Compose
 * image and answers to the same two calls of init:
 *   hs-supervise check                     the plan, the trees and the modules are there and whole
 *   hs-supervise ready-run [--off LIST]    start the services in order, wait until every one is up, set up the test service's box,
 *                                          print HS_READY (the machine is saved there); after a restore start the test service with
 *                                          the seed and report how it ended
 * Data files: /hs/plan.txt (hs_plan.h), /hs/ready (the word `compose`), /hs/tree, and the trees below /hs/root (hs_box.h).
 * The modules are in /hs-modules. The ordinary launcher is not changed by any of this: it is another program.
 *
 * Console lines:
 *   HS_SVC <n> <name>                         a service starts (the test service: after the save)
 *   O<n> text, E<n> text, O<n>+, E<n>+        its output, framed as hs_frame.h says with its number after the letter
 *   HS_SVC_CHECK <n> <code>                   a health check of it ended with another code than the one before (124: it took too long)
 *                                             (HS_EVENT also has: healthy <n> -, unhealthy <n> <code>, after a start in the trial)
 *   HS_SVC_WAIT <n>                           before the save, once a minute: the start still waits for this one
 *   HS_SVC_END <n> <code>                     a service ended by itself (128 + signal when killed); never the test service, never one
 *                                             that the supervisor stopped
 *   HS_SVC_OOM <n> guest                      a process of it was killed because the whole guest was short of memory
 *   HS_SVC_OOM <n> limit <files> <limit>      a process of it was killed for the service's own limit; in bytes, its files at that moment
 *                                             (they are in memory here and count, unlike on a disk) and the limit. Files that
 *                                             could not be read are given as the limit, which the host takes for "not the service's doing"
 *   HS_CUT <n>                                the output of service n is cut from here on
 *   HS_EVENT <seq> <vtime_ns> <kind> <n, or n/network> <detail>    after the save: start, end, stop, cut, heal
 *   HS_BRANCH <seed>                          only with branch points built in (hs_branch.h): the trial goes on with this seed
 *   HS_SVC_FAIL <n> <what> <number>, then HS_LAUNCH_FAIL <stage> <number>    the start failed: no seed was run
 *   HS_OOM                                    something was killed because the whole guest was short of memory: said when it is seen, before
 *                                             the HS_SVC_END that it led to. It counts more than any HS_SVC_OOM line
 *   HS_EXIT <code> <signal>                   as in hs-launch; it is the test service's and comes last */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_autogroup.h"
#include "hs_box.h"
#include "hs_branch.h"
#include "hs_burn.h"
#include "hs_compose.h"
#include "hs_console.h"
#include "hs_entropy.h"
#include "hs_net.h"
#include "hs_oom.h"
#include "hs_plan.h"
#include "hs_preempt.h"
#include "hs_ready_run.h"
#include "hs_rng.h"
#include "hs_root.h"
#include "hs_seedfile.h"
#include "hs_tree.h"
#include "hsctl3_real.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/io.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#ifndef HS_BUILD_OFF
#define HS_BUILD_OFF ""
#endif

#define DATA "/hs"
#define MODULES "/hs-modules"
#define RC_USAGE 2
#define RC_NOSTART 126
#define MS 1000000LL
#define HEALTH_EVERY_NS (1000 * MS)
#define SETTLE_NS (1000 * MS)  /* a service without a health check counts as up when it has run this long */
#define TICK_NS (100 * MS)     /* the longest sleep of the loop */
#define DRAIN_TICKS 20         /* quiet ticks after the kill before a pipe that is still open is given up on */
#define PUMP_READS 64          /* reads of one pipe in one go: all that a full pipe holds */
#define PIPE_ROUNDS 5          /* of those, at an end: more than the largest pipe a service can make (1 MiB) */
#define WAIT_SAID_NS (60000 * MS)
#define HEALTH_KEEP 2048       /* the end of a health check's output, shown when the service never becomes healthy */
#define OOMS_SAID 10           /* lines about memory kills of one service: one that starts killed workers again would fill the console */
#define HEALTH_TIMED_OUT 124
#define HEALTH_NOT_STARTED 125

enum { DO_HEALTH = 1, DO_HEALTH_LIMIT, DO_PREEMPT, DO_STOP, DO_START, DO_CUT, DO_HEAL };

typedef struct {
	hs_state state;
	pid_t pid; /* its first process; 0 when there is none */
	int prepared;
	int go_fd;
	int word_fd;
	int fd[2];
	hs_lines lines[2];
	long long started_ns;
	hs_memory_watch memory;
	int events_fd;    /* its memory.events when it has a limit of its own, else -1: becomes ready at a kill */
	int ooms_said; /* since the start, or since the save */
	int many_files_said;
	long long own_kills; /* its processes that were killed for its own limit */
	unsigned failures;
	pid_t check; /* a health check that is running, or 0 */
	int check_fd;
	int check_late;
	long long check_ns; /* when it began */
	char said[HEALTH_KEEP];
	size_t nsaid;
	int last_check;
} service;

static char g_text[HS_PLAN_TEXT_MAX + 1];
static hs_plan g_plan;
static service g_svc[HS_PLAN_SERVICES];
static hs_state g_state[HS_PLAN_SERVICES]; /* the states alone, as hs_compose.h wants them */
static unsigned char g_volume_used[HS_PLAN_MOUNTS];
static hs_share g_share;
static hs_agenda g_agenda;
static sigset_t g_mask;      /* the mask the supervisor was started with; the programs get it too */
static int g_seed_dir = -1;  /* the folder of the file with the present seed, which every service sees */
static int g_own_pids = -1;  /* the supervisor's own process namespace */
static pid_t g_skip[HS_PLAN_SERVICES];
static int g_trial;          /* after the restore */
static unsigned char g_cut[HS_PLAN_SERVICES][HS_PLAN_NETWORKS]; /* cables that are down on purpose, whether there is one now or not */
static unsigned long long g_seq;
static int g_vmstat = -1;
static long long g_oom_before;
static int g_kmsg = -1;             /* the kernel's log, read from the start of the services on */
static long long g_limit_kills; /* kills since then that were for a service's own limit */

static long long now_ns(void)
{
	struct timespec ts;

	(void)clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000000000LL + ts.tv_nsec;
}

static void set_state(int n, hs_state st)
{
	g_svc[n].state = st;
	g_state[n] = st;
}

static void event_about(const char *kind, const char *target, const char *detail)
{
	char line[128];

	if (!g_trial)
		return;
	(void)snprintf(line, sizeof(line), "HS_EVENT %llu %lld %s %s %s", ++g_seq, now_ns(), kind, target, detail);
	say(line);
}

static void event(const char *kind, int n, const char *detail)
{
	char target[16];

	(void)snprintf(target, sizeof(target), "%d", n);
	event_about(kind, target, detail);
}

static void event_link(const char *kind, int n, int network, const char *detail)
{
	char target[32];

	(void)snprintf(target, sizeof(target), "%d/%d", n, network);
	event_about(kind, target, detail);
}

/* ---- files ---- */

static int read_text(const char *path, char *buf, size_t cap, size_t *n)
{
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	ssize_t r = 1;

	*n = 0;
	if (fd < 0)
		return -1;
	while (r != 0 && *n < cap) {
		r = read(fd, buf + *n, cap - *n);
		if (r < 0 && errno != EINTR)
			break;
		*n += r > 0 ? (size_t)r : 0;
	}
	if (r > 0) { /* full: is there more? */
		char extra;

		r = read(fd, &extra, 1);
		if (r > 0) {
			errno = EFBIG;
			r = -1;
		}
	}
	{
		int e = errno;

		(void)close(fd);
		errno = e;
	}
	return r < 0 ? -1 : 0;
}

static int write_word(const char *path, const char *text)
{
	int fd = open(path, O_WRONLY | O_CLOEXEC);
	ssize_t n;
	int e;

	if (fd < 0)
		return -1;
	n = write(fd, text, strlen(text));
	e = errno;
	(void)close(fd);
	errno = e;
	return n < 0 ? -1 : 0;
}

static int load_plan(void)
{
	static const char MODE[] = "compose";
	hs_plan_error e;
	char mode[16];
	size_t n;

	if (read_text(DATA "/ready", mode, sizeof(mode), &n) != 0)
		return report_fail("ready-mode", errno);
	if (n > 0 && mode[n - 1] == '\n')
		n--;
	if (n != sizeof(MODE) - 1 || memcmp(mode, MODE, n) != 0)
		return report_fail("ready-mode", EINVAL);
	if (read_text(DATA "/plan.txt", g_text, HS_PLAN_TEXT_MAX, &n) != 0)
		return report_fail("plan-read", errno);
	if (hs_plan_parse(g_text, n, &g_plan, &e) != 0)
		return report_fail(e.stage, (int)e.line);
	return 0;
}

/* The kernel drops, without an error, what does not fit when it unpacks the archive: recount what arrived. */
static int check_trees(void)
{
	char text[HS_TREE_TEXT_MAX];
	hs_tree_totals want;
	hs_tree_totals got;
	size_t n;

	if (read_text(DATA "/tree", text, sizeof(text), &n) != 0)
		return report_fail("tree", errno);
	if (hs_tree_parse(text, n, &want) != 0)
		return report_fail("tree", EINVAL);
	if (hs_tree_count(HS_TREES, &got) != 0)
		return report_fail("unpack", errno != 0 ? errno : EIO);
	return got.entries != want.entries || got.bytes != want.bytes ? report_fail("unpack", 0) : 0;
}

static int part_missing(int n, const char *what, int err)
{
	char line[96];

	(void)snprintf(line, sizeof(line), "HS_SVC_FAIL %d %s %d", n, what, err);
	say(line);
	return report_fail("service-setup", err);
}

static int check_parts(void)
{
	char path[64];
	struct stat st;
	int i;
	int k;

	for (i = 0; i < g_plan.nservices; i++) {
		const hs_service *s = &g_plan.services[i];

		(void)snprintf(path, sizeof(path), HS_TREES "/images/%d", s->image);
		if (lstat(path, &st) != 0)
			return part_missing(i, "image", errno);
		if (!S_ISDIR(st.st_mode))
			return part_missing(i, "image", ENOTDIR);
		for (k = 0; k < s->nmounts; k++) {
			const hs_mount *m = &s->mounts[k];
			int file = m->kind == HS_MOUNT_FILE;

			if (!file && m->kind != HS_MOUNT_BIND)
				continue;
			(void)snprintf(path, sizeof(path), HS_TREES "/%s/%d", file ? "files" : "binds", m->source);
			if (lstat(path, &st) != 0)
				return part_missing(i, file ? "file" : "bind", errno);
			if (!S_ISREG(st.st_mode) && (file || !S_ISDIR(st.st_mode)))
				return part_missing(i, file ? "file" : "bind", EINVAL);
		}
	}
	return 0;
}

/* In the order they need each other. sch_netem is not used yet: it is loaded so that a later use does not change the start. */
static const char *const MODULE[] = {"llc", "stp", "bridge", "veth", "overlay", "sch_netem"};
#define NMODULES (sizeof(MODULE) / sizeof(MODULE[0]))

static int check_mode(void)
{
	char line[96];
	char path[64];
	hs_fail f;
	size_t i;
	int rc;

	(void)snprintf(line, sizeof(line), "HS_IMAGE features=both off=%s", HS_BUILD_OFF[0] != '\0' ? HS_BUILD_OFF : "-");
	say(line);
	if (hs_root_resize(&f) != 0)
		return report_fail(f.stage, f.err);
	rc = load_plan();
	if (rc != 0)
		return rc;
	for (i = 0; i < NMODULES; i++) {
		(void)snprintf(path, sizeof(path), MODULES "/%s.ko.zst", MODULE[i]);
		if (access(path, R_OK) != 0)
			return report_fail("modules", errno);
	}
	rc = check_trees();
	return rc != 0 ? rc : check_parts();
}

/* ---- output ---- */

/* One frame of service n: its number goes after the letter, and the line counts against the service's share. */
static void emit(void *ctx, const char *frame, size_t len)
{
	int n = (int)((service *)ctx - g_svc);
	char line[HS_FRAME_MAX + 8];
	int head = snprintf(line, 8, "%c%u", frame[0], (unsigned)n & 0xffu);
	size_t total = (size_t)head + len; /* the frame without its letter, and a newline */
	int was_cut = g_share.cut[n];

	if (!hs_share_take(&g_share, n, total)) {
		if (!was_cut) {
			(void)snprintf(line, sizeof(line), "HS_CUT %d", n);
			say(line);
		}
		return;
	}
	memcpy(line + head, frame + 1, len - 1);
	line[total - 1] = '\n';
	(void)write_all(1, line, total);
}

static void read_output(service *s, int i)
{
	unsigned char buf[4096];
	int k;

	for (k = 0; k < PUMP_READS && s->fd[i] >= 0; k++) {
		ssize_t r = read(s->fd[i], buf, sizeof(buf));

		if (r > 0) {
			hs_lines_feed(&s->lines[i], buf, (size_t)r);
			continue;
		}
		if (r < 0 && (errno == EINTR || errno == EAGAIN))
			return;
		(void)close(s->fd[i]);
		s->fd[i] = -1;
	}
}

/* Keeps the last HEALTH_KEEP bytes of what a health check says. */
static void read_check(service *s)
{
	char buf[1024];
	int k;

	for (k = 0; k < PUMP_READS && s->check_fd >= 0; k++) {
		ssize_t r = read(s->check_fd, buf, sizeof(buf));
		size_t n;

		if (r < 0 && (errno == EINTR || errno == EAGAIN))
			return;
		if (r <= 0) {
			(void)close(s->check_fd);
			s->check_fd = -1;
			return;
		}
		n = (size_t)r;
		if (s->nsaid + n > HEALTH_KEEP) {
			size_t drop = s->nsaid + n - HEALTH_KEEP;

			memmove(s->said, s->said + drop, s->nsaid - drop);
			s->nsaid -= drop;
		}
		memcpy(s->said + s->nsaid, buf, n);
		s->nsaid += n;
	}
}

static void look_at_memory(int n);
static void say_if_short(void);

/* Waits up to ns for output, for a process to end or for a memory kill, and reads what is there. 1 when there was something to read. */
static int pump(long long ns)
{
	struct pollfd pf[HS_PLAN_SERVICES * 4];
	struct {
		int n;
		int i; /* 0 output, 1 errors, 2 health check, 3 memory kills */
	} who[HS_PLAN_SERVICES * 4];
	struct timespec ts = {(time_t)(ns / 1000000000LL), (long)(ns % 1000000000LL)};
	nfds_t count = 0;
	nfds_t k;
	int got = 0;
	int n;
	int i;

	for (n = 0; n < g_plan.nservices; n++)
		for (i = 0; i < 4; i++) {
			int fd = i < 2 ? g_svc[n].fd[i] : i == 2 ? g_svc[n].check_fd : g_svc[n].events_fd;

			if (fd < 0)
				continue;
			pf[count].fd = fd;
			pf[count].events = i < 3 ? POLLIN : POLLPRI;
			pf[count].revents = 0;
			who[count].n = n;
			who[count++].i = i;
		}
	if (ppoll(pf, count, &ts, &g_mask) <= 0)
		return 0;
	for (k = 0; k < count; k++)
		if (pf[k].revents != 0) {
			if (who[k].i == 3) { /* at once: the service may remove its files in a moment */
				look_at_memory(who[k].n);
				say_if_short();
				continue;
			}
			got = 1;
			if (who[k].i < 2)
				read_output(&g_svc[who[k].n], who[k].i);
			else
				read_check(&g_svc[who[k].n]);
		}
	return got;
}

static void finish_output(service *s)
{
	int i;

	for (i = 0; i < 2; i++) {
		if (s->fd[i] >= 0) {
			int k;

			for (k = 0; k < PIPE_ROUNDS && s->fd[i] >= 0; k++)
				read_output(s, i);
			if (s->fd[i] >= 0)
				(void)close(s->fd[i]);
			s->fd[i] = -1;
		}
		hs_lines_finish(&s->lines[i]);
	}
}

/* ---- memory kills ---- */

/* The bytes of its files now. When they cannot be read: as many as its limit, so that nobody blames the service on a guess. */
static unsigned long long file_bytes(int n)
{
	static char text[16384];
	char path[64];
	size_t got;
	long long files = -1;

	(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/memory.stat", n);
	if (read_text(path, text, sizeof(text) - 1, &got) == 0) {
		text[got] = '\0';
		files = hs_memory_files(text);
	}
	return files >= 0 ? (unsigned long long)files : g_plan.services[n].memory;
}

/* At most OOMS_SAID lines for a service before the save and as many after it. The first kill with many files is always said: without that line
 * the host takes what follows for the service's own doing. */
static void say_oom(int n, const char *line, int has_many_files)
{
	service *s = &g_svc[n];
	int is_first = has_many_files && !s->many_files_said;

	if (s->ooms_said >= OOMS_SAID && !is_first)
		return;
	s->ooms_said++;
	s->many_files_said |= has_many_files;
	say(line);
}

/* What a service's cgroup says about kills since the last look: says it, one line of each kind for each look. */
static void look_at_memory(int n)
{
	char path[64];
	char text[512];
	char line[96];
	hs_memory now;
	size_t got;
	long long own;
	long long guests;

	if (!g_svc[n].prepared)
		return;
	(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/memory.events", n);
	if (g_svc[n].events_fd >= 0) { /* a read of this one also makes it wait for the next event */
		ssize_t r = pread(g_svc[n].events_fd, text, sizeof(text) - 1, 0);

		if (r < 0)
			return;
		got = (size_t)r;
	} else if (read_text(path, text, sizeof(text) - 1, &got) != 0) {
		return;
	}
	text[got] = '\0';
	if (hs_memory_parse(text, &now) != 0)
		return;
	hs_memory_look(&g_svc[n].memory, &now, now_ns(), &own, &guests);
	g_limit_kills += own;
	g_svc[n].own_kills += own;
	if (own != 0) {
		unsigned long long files = file_bytes(n);
		unsigned long long limit = g_plan.services[n].memory;

		(void)snprintf(line, sizeof(line), "HS_SVC_OOM %d limit %llu %llu", n, files, limit);
		say_oom(n, line, files > limit / 10);
	}
	if (guests != 0) {
		(void)snprintf(line, sizeof(line), "HS_SVC_OOM %d guest", n);
		say_oom(n, line, 0);
	}
}

/* Reads on in the kernel's log. 1 when it has said, now or before, that it killed for want of memory in the whole guest, or when records
 * were lost and it may have. */
static int kernel_said_short(void)
{
	static int said;
	char record[8192];
	ssize_t n;

	for (;;) {
		n = read(g_kmsg, record, sizeof(record) - 1);
		if (n < 0 && errno == EINTR)
			continue;
		if (n < 0 && errno == EPIPE) { /* overwritten before it was read; the next read goes on after the gap */
			said = 1;
			continue;
		}
		if (n < 0 && errno != EAGAIN)
			said = 1;
		if (n <= 0)
			return said;
		record[n] = '\0';
		said |= hs_kmsg_guest_kill(record);
	}
}

/* Something was killed because the whole guest was short of memory. Two witnesses, and one is enough: the kernel's count has more kills in
 * it than services met limits of their own (which are looked up first), or its log says so. The counts alone are not
 * enough: the kernel often counts the limit more than once for one kill, and when the guest takes a process of that service just then it
 * looks like another of its own. (The service's line can say `limit` for it; for the host HS_OOM counts more.) In doubt the
 * answer is yes: no verdict, never a pass. */
static int guest_was_short(void)
{
	long long now = hs_read_oom(g_vmstat);
	int n;

	if (g_oom_before < 0 || now == g_oom_before)
		return 0;
	for (n = 0; n < g_plan.nservices; n++)
		look_at_memory(n);
	return kernel_said_short() || now < 0 || now - g_oom_before > g_limit_kills;
}

/* HS_OOM, once in a trial, and as soon as it is known: a trial whose time runs out does not come to its end, and the host must not take a
 * service that the guest killed for one that failed. */
static void say_if_short(void)
{
	static int said;

	if (!g_trial || said || !guest_was_short())
		return;
	said = 1;
	say("HS_OOM");
}

/* ---- giving up ---- */

/* Everything but init and the supervisor goes, and what it wrote is read to its end. */
static void kill_all(void)
{
	int idle = 0;
	int n;

	(void)kill(-1, SIGKILL);
	for (;;) {
		int open_pipes = 0;

		for (n = 0; n < g_plan.nservices; n++)
			open_pipes += (g_svc[n].fd[0] >= 0) + (g_svc[n].fd[1] >= 0);
		if (open_pipes == 0 || idle >= DRAIN_TICKS)
			break;
		idle = pump(TICK_NS) ? 0 : idle + 1;
	}
	for (n = 0; n < g_plan.nservices; n++)
		finish_output(&g_svc[n]);
}

static int stop_run(const char *stage, int number)
{
	kill_all();
	return report_fail(stage, number);
}

static int stop_run_for(int n, const char *what, const char *stage, int number)
{
	char line[96];

	kill_all();
	(void)snprintf(line, sizeof(line), "HS_SVC_FAIL %d %s %d", n, what, number);
	say(line);
	return report_fail(stage, number);
}

/* ---- starting and stopping a service ---- */

static void never_pick_helpers(void)
{
	size_t k = 0;
	int n;

	for (n = 0; n < g_plan.nservices; n++)
		if (g_svc[n].pid > 0 && g_plan.services[n].init)
			g_skip[k++] = g_svc[n].pid;
	hs_preempt_skip(g_skip, k);
}

/* Reads one word of the new process. 1 a word, 0 the pipe closed without one, -1 an error. */
static int next_word(int fd, hs_word *w)
{
	ssize_t r;

	do {
		r = read(fd, w, sizeof(*w));
	} while (r < 0 && errno == EINTR);
	w->stage[sizeof(w->stage) - 1] = '\0';
	return r == 0 ? 0 : r == (ssize_t)sizeof(*w) ? 1 : -1;
}

static int remove_cables(int n)
{
	int i;

	for (i = 0; i < g_plan.services[n].nnets; i++)
		if (hs_net_cable_remove(g_plan.services[n].nets[i].network, n) != 0)
			return -1;
	return 0;
}

static int make_cables(int n, pid_t pid)
{
	int i;

	for (i = 0; i < g_plan.services[n].nnets; i++) {
		int network = g_plan.services[n].nets[i].network;

		if (hs_net_cable(network, n, i, pid) != 0)
			return -1;
	}
	return 0;
}

/* Cuts what is to be cut in a box that is set up and whose program has not started: by then the service's end of the cable is up. */
static int cut_again(int n)
{
	int i;

	for (i = 0; i < g_plan.services[n].nnets; i++) {
		int network = g_plan.services[n].nets[i].network;

		if (g_cut[n][network] && hs_net_cable_set(network, n, 0) != 0)
			return -1;
	}
	return 0;
}

/* Cuts or heals the cable of service n on a network. It holds until the other is asked for: a service that is not running has no
 * cable, and gets the state with its next one. */
static int set_cable(int n, int network, int up)
{
	g_cut[n][network] = !up;
	if (g_svc[n].pid == 0 || hs_net_cable_set(network, n, up) == 0 || errno == ENODEV /* it has just ended, not yet collected */)
		return 0;
	return -1;
}

/* Makes the box of service n and its first process, which then waits for start_program. Used for the first start and for any later
 * one. 0, or -1 with *w saying what failed. */
static int set_up_box(int n, hs_word *w)
{
	service *s = &g_svc[n];
	hs_go go;
	hs_box b;
	int gop[2];
	int wordp[2];
	int outp[2];
	int errp[2];
	char path[64];
	pid_t pid;
	int i;

	memset(w, 0, sizeof(*w));
	memset(&go, 0, sizeof(go));
	if (!s->prepared) {
		(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d", n);
		if (mkdir(path, 0755) != 0) {
			(void)snprintf(w->stage, sizeof(w->stage), "cgroup");
			w->err = errno;
			return -1;
		}
		if (g_plan.services[n].memory != 0) {
			char bytes[24];

			(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/memory.max", n);
			(void)snprintf(bytes, sizeof(bytes), "%llu", g_plan.services[n].memory);
			if (write_word(path, bytes) == 0) {
				(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/memory.events", n);
				s->events_fd = open(path, O_RDONLY | O_CLOEXEC);
			}
			if (s->events_fd < 0) {
				(void)snprintf(w->stage, sizeof(w->stage), "memory");
				w->err = errno;
				return -1;
			}
		}
		if (hs_box_prepare(&g_plan, n, w) != 0)
			return -1;
		s->prepared = 1;
	}
	(void)snprintf(w->stage, sizeof(w->stage), "pipe");
	if (pipe2(gop, O_CLOEXEC) != 0 || pipe2(wordp, O_CLOEXEC) != 0 || pipe2(outp, O_CLOEXEC) != 0 || pipe2(errp, O_CLOEXEC) != 0) {
		w->err = errno;
		return -1;
	}
	b.plan = &g_plan;
	b.n = n;
	b.go_fd = gop[0];
	b.word_fd = wordp[1];
	b.out_fd = outp[1];
	b.err_fd = errp[1];
	b.volume_used = g_volume_used;
	b.mask = &g_mask;
	pid = (pid_t)syscall(SYS_clone, CLONE_NEWNS | CLONE_NEWPID | CLONE_NEWNET | CLONE_NEWUTS | CLONE_NEWIPC | SIGCHLD, NULL, NULL, NULL, 0);
	if (pid == 0)
		hs_box_child(&b);
	w->err = errno;
	(void)close(gop[0]);
	(void)close(wordp[1]);
	(void)close(outp[1]);
	(void)close(errp[1]);
	if (pid < 0) {
		(void)snprintf(w->stage, sizeof(w->stage), "clone");
		return -1;
	}
	s->pid = pid;
	s->go_fd = gop[1];
	s->word_fd = wordp[0];
	s->fd[0] = outp[0];
	s->fd[1] = errp[0];
	hs_lines_init(&s->lines[0], 'O', emit, s);
	hs_lines_init(&s->lines[1], 'E', emit, s);
	(void)snprintf(w->stage, sizeof(w->stage), "cable");
	if (fcntl(outp[0], F_SETFL, O_NONBLOCK) != 0 || fcntl(errp[0], F_SETFL, O_NONBLOCK) != 0 || make_cables(n, pid) != 0 ||
	    write(s->go_fd, &go, sizeof(go)) != (ssize_t)sizeof(go)) {
		w->err = errno;
		return -1;
	}
	if (next_word(s->word_fd, w) != 1) {
		(void)snprintf(w->stage, sizeof(w->stage), "box");
		w->err = EIO;
		return -1;
	}
	if (w->stage[0] != '\0')
		return -1;
	if (cut_again(n) != 0) {
		(void)snprintf(w->stage, sizeof(w->stage), "cable");
		w->err = errno;
		return -1;
	}
	for (i = 0; i < g_plan.services[n].nmounts; i++)
		if (g_plan.services[n].mounts[i].kind == HS_MOUNT_VOLUME)
			g_volume_used[g_plan.services[n].mounts[i].source] = 1;
	never_pick_helpers();
	return 0;
}

/* Lets the program of a box that is set up start. 0, or -1 with *w saying what failed. */
static int start_program(int n, const char *seed, hs_word *w)
{
	service *s = &g_svc[n];
	char line[HS_PLAN_NAME_MAX + 24];
	hs_go go;
	int rc;

	memset(&go, 0, sizeof(go));
	memset(w, 0, sizeof(*w));
	(void)snprintf(go.seed, sizeof(go.seed), "%s", seed);
	(void)snprintf(line, sizeof(line), "HS_SVC %d %s", n, g_plan.services[n].name);
	say(line);
	event("start", n, "-");
	if (write(s->go_fd, &go, sizeof(go)) != (ssize_t)sizeof(go)) {
		(void)snprintf(w->stage, sizeof(w->stage), "go");
		w->err = errno;
		return -1;
	}
	rc = next_word(s->word_fd, w);
	(void)close(s->go_fd);
	(void)close(s->word_fd);
	if (rc != 0)
		return -1;
	s->started_ns = now_ns();
	s->failures = 0;
	s->last_check = -1;
	set_state(n, HS_RUNNING);
	return 0;
}

static void end_check(service *s);

/* No health check of service n is running or will be. One that was still running goes with the service. */
static void drop_checks(int n)
{
	hs_agenda_drop(&g_agenda, DO_HEALTH, n);
	hs_agenda_drop(&g_agenda, DO_HEALTH_LIMIT, n);
	if (g_svc[n].check != 0)
		end_check(&g_svc[n]);
}

/* Stops a service whatever it is doing. This is ours, so it is an event and not an end. What it wrote is shown. */
static int stop_service(int n)
{
	service *s = &g_svc[n];
	char path[64];
	int status;

	if (s->pid == 0)
		return 0;
	(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/cgroup.kill", n);
	if (write_word(path, "1") != 0)
		return -1;
	while (waitpid(s->pid, &status, 0) < 0)
		if (errno != EINTR)
			return -1;
	s->pid = 0;
	drop_checks(n);
	set_state(n, HS_WAITING);
	finish_output(s);
	never_pick_helpers();
	event("stop", n, "-");
	return remove_cables(n);
}

/* ---- health checks ---- */

/* 1 when a process of ours has ended and is not collected yet. */
static int has_ended(pid_t pid)
{
	siginfo_t si;

	memset(&si, 0, sizeof(si));
	return waitid(P_PID, (id_t)pid, &si, WEXITED | WNOHANG | WNOWAIT) == 0 && si.si_pid == pid;
}

static int check_result(int n, int code);

/* 0, -1 with errno set, or the status to leave with. */
static int start_check(int n)
{
	service *s = &g_svc[n];
	char path[64];
	hs_box b;
	int p[2];
	int theirs;
	pid_t pid;

	(void)snprintf(path, sizeof(path), "/proc/%d/ns/pid", (int)s->pid);
	theirs = open(path, O_RDONLY | O_CLOEXEC);
	if (theirs < 0)
		return has_ended(s->pid) ? 0 : -1; /* collected in a moment */
	if (pipe2(p, O_CLOEXEC) != 0)
		return -1;
	memset(&b, 0, sizeof(b));
	b.plan = &g_plan;
	b.n = n;
	b.go_fd = b.word_fd = -1;
	b.out_fd = b.err_fd = p[1];
	b.volume_used = g_volume_used;
	b.mask = &g_mask;
	/* Only the children of the supervisor go into the service's process namespace, and only this one. */
	if (setns(theirs, CLONE_NEWPID) != 0)
		return -1;
	pid = fork();
	if (pid == 0)
		hs_box_health_child(&b, s->pid);
	if (setns(g_own_pids, CLONE_NEWPID) != 0)
		return -1;
	(void)close(theirs);
	(void)close(p[1]);
	s->nsaid = 0;
	s->check_late = 0;
	s->check_ns = now_ns();
	if (pid < 0) {
		(void)close(p[0]);
		return has_ended(s->pid) ? 0 : check_result(n, HEALTH_NOT_STARTED); /* no room for another process: a failed check */
	}
	s->check = pid;
	s->check_fd = p[0];
	if (fcntl(p[0], F_SETFL, O_NONBLOCK) != 0)
		return -1;
	return hs_agenda_add(&g_agenda, s->check_ns + (long long)g_plan.services[n].health_timeout_ms * MS, DO_HEALTH_LIMIT, n);
}

static void end_check(service *s)
{
	read_check(s);
	if (s->check_fd >= 0)
		(void)close(s->check_fd);
	s->check_fd = -1;
	s->check = 0;
}

/* A check has ended. 0, or the status to leave with. */
static int check_ended(int n, int status)
{
	service *s = &g_svc[n];

	hs_agenda_drop(&g_agenda, DO_HEALTH_LIMIT, n);
	end_check(s);
	return check_result(n, s->check_late ? HEALTH_TIMED_OUT : WIFSIGNALED(status) ? 128 + WTERMSIG(status) : WEXITSTATUS(status));
}

/* What follows from the code of a check. 0, or the status to leave with. */
static int check_result(int n, int code)
{
	service *s = &g_svc[n];
	const hs_service *cfg = &g_plan.services[n];
	int before = s->last_check;
	int verdict;

	s->last_check = code;
	if (s->last_check != before) { /* so that a start that never ends can be explained from the console */
		char line[48];

		(void)snprintf(line, sizeof(line), "HS_SVC_CHECK %d %d", n, s->last_check);
		say(line);
	}
	if (s->state != HS_RUNNING)
		return 0;
	verdict = hs_health_result(cfg, &s->failures, (s->check_ns - s->started_ns) / MS, s->last_check);
	if (verdict > 0) {
		set_state(n, HS_HEALTHY); /* once is enough: the checks stop, so that none is running when the machine is saved */
		event("healthy", n, "-");
		return 0;
	}
	if (verdict < 0) {
		hs_lines said;

		if (!g_trial) {
			kill_all();
			hs_share_init(&g_share, g_plan.nservices, g_plan.test); /* these last words are shown even if the service was cut */
		}
		hs_lines_init(&said, 'H', emit, s);
		hs_lines_feed(&said, (const unsigned char *)s->said, s->nsaid);
		hs_lines_finish(&said);
		if (g_trial) { /* started again during the trial: the test goes on, and no more checks */
			char code[16];

			(void)snprintf(code, sizeof(code), "%d", s->last_check);
			event("unhealthy", n, code);
			return 0;
		}
		return stop_run_for(n, "unhealthy", "service-unhealthy", s->last_check);
	}
	return hs_agenda_add(&g_agenda, now_ns() + HEALTH_EVERY_NS, DO_HEALTH, n) != 0 ? stop_run("agenda", 0) : 0;
}

/* ---- ends ---- */

/* A service other than the test has ended by itself. 0, or the status to leave with. */
static int service_ended(int n, int status)
{
	service *s = &g_svc[n];
	int code = WIFSIGNALED(status) ? 128 + WTERMSIG(status) : WEXITSTATUS(status);
	char text[48];

	s->pid = 0;
	drop_checks(n);
	finish_output(s);
	never_pick_helpers();
	look_at_memory(n);
	say_if_short();
	(void)snprintf(text, sizeof(text), "HS_SVC_END %d %d", n, code);
	say(text);
	(void)snprintf(text, sizeof(text), "%d", code);
	event("end", n, text);
	if (remove_cables(n) != 0)
		return stop_run("network", errno);
	set_state(n, HS_DONE);
	if (g_trial)
		return 0;
	if (guest_was_short())
		return stop_run_for(n, "oom", "oom-before-ready", 0);
	if (code != 0 || !hs_is_job(&g_plan, n))
		return stop_run_for(n, "ended", "service-ended", code);
	return 0;
}

/* Collects every process that has ended. *test_done is set, with its status, when it was the test service's. 0, or the
 * status to leave with. */
static int reap(int *test_done, int *test_status)
{
	for (;;) {
		int status;
		int n;
		pid_t w = waitpid(-1, &status, WNOHANG);

		if (w == 0 || (w < 0 && errno == ECHILD))
			return 0;
		if (w < 0) {
			if (errno == EINTR)
				continue;
			return stop_run("wait", errno);
		}
		for (n = 0; n < g_plan.nservices; n++) {
			int rc = 0;

			if (w == g_svc[n].check)
				rc = check_ended(n, status);
			else if (w != g_svc[n].pid)
				continue;
			else if (n != g_plan.test)
				rc = service_ended(n, status);
			else {
				g_svc[n].pid = 0;
				*test_done = 1;
				*test_status = status;
			}
			if (rc != 0)
				return rc;
			break;
		}
	}
}

/* ---- the start ---- */

static int load_module(const char *name)
{
	char path[64];
	int fd;
	long rc;

	(void)snprintf(path, sizeof(path), MODULES "/%s.ko.zst", name);
	fd = open(path, O_RDONLY | O_CLOEXEC);
	if (fd < 0)
		return -1;
	rc = syscall(SYS_finit_module, fd, "", 4 /* the file is compressed: the kernel unpacks it */);
	if (rc != 0 && errno == EEXIST)
		rc = 0;
	(void)close(fd);
	return rc == 0 ? 0 : -1;
}

static int set_up_guest(void)
{
	size_t i;
	int n;

	for (i = 0; i < NMODULES; i++)
		if (load_module(MODULE[i]) != 0)
			return report_fail("modules", errno);
	/* Memory and processes only. The cpu controller would give every service a share of its own, and a thread that is held back
	 * in one service would then still run against another. */
	if (mount("cgroup2", HS_CGROUPS, "cgroup2", MS_NOSUID | MS_NODEV | MS_NOEXEC, NULL) != 0 ||
	    write_word(HS_CGROUPS "/cgroup.subtree_control", "+memory +pids") != 0)
		return report_fail("cgroup", errno);
	/* No forwarding and no IPv6 here, where the bridges are; every box does the same for itself. */
	if (write_word("/proc/sys/net/ipv4/ip_forward", "0") != 0 ||
	    (access("/proc/sys/net/ipv6", F_OK) == 0 && (write_word("/proc/sys/net/ipv6/conf/all/disable_ipv6", "1") != 0 ||
							 write_word("/proc/sys/net/ipv6/conf/default/disable_ipv6", "1") != 0)))
		return report_fail("network", errno);
	for (n = 0; n < g_plan.nnetworks; n++)
		if (hs_net_bridge(n) != 0)
			return report_fail("network", errno);
	if (mkdir(HS_RUN, 0755) != 0 || hs_box_shared() != 0)
		return report_fail("run-folder", errno);
	/* A file system of its own: a service can fill the one that its volumes are on. */
	if (mkdir(HS_BOX_SEED, 0755) != 0 ||
	    mount("tmpfs", HS_BOX_SEED, "tmpfs", MS_NOSUID | MS_NODEV | MS_NOEXEC, "mode=0755,size=64k") != 0 || (g_seed_dir = open(HS_BOX_SEED, O_RDONLY | O_DIRECTORY | O_CLOEXEC)) < 0 ||
	    hs_seedfile_put(g_seed_dir, HS_SEEDFILE_FIRST) != 0)
		return report_fail("seed-file", errno);
	return 0;
}

/* A box could not be set up. When its process went without a word it may have been for memory: what a volume starts with is copied by the
 * service's own process, and counts against its limit. */
static int box_failed(int n, hs_word *w)
{
	if (strcmp(w->stage, "box") == 0) {
		if (guest_was_short())
			return stop_run("oom-before-ready", 0);
		if (g_svc[n].own_kills != 0) {
			(void)snprintf(w->stage, sizeof(w->stage), "setup-memory");
			w->err = ENOMEM;
		}
	}
	return stop_run_for(n, w->stage, "service-setup", w->err);
}

static int start_or_fail(int n)
{
	hs_word w;

	if (set_up_box(n, &w) != 0)
		return box_failed(n, &w);
	if (start_program(n, "", &w) != 0)
		return stop_run_for(n, w.stage[0] != '\0' ? w.stage : "start", "service-setup", w.err);
	if (g_plan.services[n].has_health && hs_agenda_add(&g_agenda, now_ns() + HEALTH_EVERY_NS, DO_HEALTH, n) != 0)
		return stop_run("agenda", 0);
	return 0;
}

/* A step of the health checks. 0, or the status to leave with. */
static int health_step(const hs_item *it)
{
	service *s = &g_svc[it->arg];

	if (it->kind == DO_HEALTH && s->pid != 0) {
		int rc = start_check(it->arg);

		return rc < 0 ? stop_run_for(it->arg, "check", "service-setup", errno) : rc;
	}
	if (it->kind == DO_HEALTH_LIMIT && s->check != 0) {
		s->check_late = 1;
		(void)kill(-s->check, SIGKILL);
		(void)kill(s->check, SIGKILL); /* it may not have its session yet */
	}
	return 0;
}

/* The time until the next item, but never longer than a tick. */
static long long next_wait(void)
{
	long long next = hs_agenda_next(&g_agenda);
	long long left = next < 0 ? TICK_NS : next - now_ns();

	return left < 0 ? 0 : left > TICK_NS ? TICK_NS : left;
}

/* A service without a health check is taken to be up once it has started. One that cannot run (a wrong setting, a missing file)
 * mostly ends in its first moments: the save waits for those, or every seed would report that end. */
static int settled(void)
{
	int n;

	for (n = 0; n < g_plan.nservices; n++)
		if (g_state[n] == HS_RUNNING && now_ns() < g_svc[n].started_ns + SETTLE_NS)
			return 0;
	return 1;
}

/* Once a minute: which services the start still waits for, so that whoever gives up on it can name them. */
static void say_who_waits(long long *next)
{
	char line[32];
	int n;

	if (now_ns() < *next)
		return;
	*next += WAIT_SAID_NS;
	for (n = 0; n < g_plan.nservices; n++)
		if (g_state[n] == HS_RUNNING && (g_plan.services[n].has_health || hs_is_job(&g_plan, n))) {
			(void)snprintf(line, sizeof(line), "HS_SVC_WAIT %d", n);
			say(line);
		}
}

/* Starts the services in their order and waits until all are up. */
static int bring_up(void)
{
	long long next_words = now_ns() + WAIT_SAID_NS;
	int unused = 0;
	int status = 0;

	while (!hs_all_up(&g_plan, g_state) || !settled()) {
		hs_item it;
		int n;
		int rc;

		for (n = 0; n < g_plan.nservices; n++) {
			if (n == g_plan.test || g_state[n] != HS_WAITING || !hs_may_start(&g_plan, g_state, n))
				continue;
			rc = start_or_fail(n);
			if (rc != 0)
				return rc;
		}
		(void)pump(next_wait());
		say_who_waits(&next_words);
		rc = reap(&unused, &status);
		if (rc != 0)
			return rc;
		if (guest_was_short())
			return stop_run("oom-before-ready", 0);
		while (hs_agenda_take(&g_agenda, now_ns(), &it)) {
			rc = health_step(&it);
			if (rc != 0)
				return rc;
		}
	}
	return 0;
}

/* Everything is up: the test's box, a last look at the others, and the line at which the machine is saved. */
static int reach_ready(void)
{
	hs_word w;
	int done = 0;
	int status = 0;
	int n;
	int rc;

	if (set_up_box(g_plan.test, &w) != 0)
		return box_failed(g_plan.test, &w);
	(void)pump(0);
	rc = reap(&done, &status);
	if (rc != 0)
		return rc;
	for (n = 0; n < g_plan.nservices; n++)
		look_at_memory(n);
	if (guest_was_short())
		return stop_run("oom-before-ready", 0);
	if (done)
		return stop_run_for(g_plan.test, "box", "service-setup", WIFSIGNALED(status) ? 128 + WTERMSIG(status) : WEXITSTATUS(status));
	hs_share_init(&g_share, g_plan.nservices, g_plan.test); /* the shares count a trial */
	say("HS_READY");
	(void)tcdrain(1);
	return 0;
}

/* ---- the trial ---- */

/* TEST ONLY, from the kernel command line, which the host never sets: HS_SUPERVISE_TEST=restart:<service>:<ms>:<ms> stops a service
 * and starts it again at those moments after the save; cut:<service>:<network>:<ms>:<ms> takes a cable down and up; several are
 * joined with `+`. It keeps the parts that faults will use in working order. */
#define CABLE(n, network) ((n) + (network) * HS_PLAN_SERVICES) /* the argument of DO_CUT and DO_HEAL */

static int on_network(int n, int network)
{
	int i;

	for (i = 0; i < g_plan.services[n].nnets; i++)
		if (g_plan.services[n].nets[i].network == network)
			return 1;
	return 0;
}

static int plan_test_steps(void)
{
	const char *text = getenv("HS_SUPERVISE_TEST");
	long long now = now_ns();
	int n;
	int net;
	int from;
	int to;
	int rc = 0;

	for (; text != NULL && rc == 0; text = strchr(text, '+') != NULL ? strchr(text, '+') + 1 : NULL) {
		if (sscanf(text, "restart:%d:%d:%d", &n, &from, &to) == 3 && n >= 0 && n < g_plan.nservices && n != g_plan.test)
			rc = hs_agenda_add(&g_agenda, now + from * MS, DO_STOP, n) | hs_agenda_add(&g_agenda, now + to * MS, DO_START, n);
		else if (sscanf(text, "cut:%d:%d:%d:%d", &n, &net, &from, &to) == 4 && n >= 0 && n < g_plan.nservices && on_network(n, net))
			rc = hs_agenda_add(&g_agenda, now + from * MS, DO_CUT, CABLE(n, net)) |
			     hs_agenda_add(&g_agenda, now + to * MS, DO_HEAL, CABLE(n, net));
		else
			rc = -1;
	}
	return rc;
}

static int trial_step(const hs_item *it, hs_rng *rng, hs_point *pt)
{
	int status;

	switch (it->kind) {
	case DO_HEALTH:
	case DO_HEALTH_LIMIT:
		return health_step(it);
	case DO_PREEMPT:
		hs_burn(pt->burn_branches);
		if (hs_preempt_point(pt) != 0)
			return stop_run("preempt", errno);
		hs_plan_point(rng, pt);
		return hs_agenda_add(&g_agenda, now_ns() + (long long)pt->interval_ns, DO_PREEMPT, 0) != 0 ? stop_run("agenda", 0) : 0;
	case DO_STOP:
		/* One that has just ended by itself did not end because of us. */
		if (g_svc[it->arg].pid != 0 && waitpid(g_svc[it->arg].pid, &status, WNOHANG) == g_svc[it->arg].pid)
			return service_ended(it->arg, status);
		return stop_service(it->arg) != 0 ? stop_run_for(it->arg, "stop", "service-stop", errno) : 0;
	case DO_START:
		return g_svc[it->arg].pid != 0 ? 0 : start_or_fail(it->arg); /* its cut cables stay cut, and its checks begin again */
	case DO_CUT:
	case DO_HEAL:
	{
		int n = it->arg % HS_PLAN_SERVICES;
		int net = it->arg / HS_PLAN_SERVICES;

		if (set_cable(n, net, it->kind == DO_HEAL) != 0)
			return stop_run_for(n, "cable", "service-setup", errno);
		event_link(it->kind == DO_CUT ? "cut" : "heal", n, net, "-");
		return 0;
	}
	default:
		return 0;
	}
}

#if HS_BRANCH_POINTS
static hs_branch g_look;
static int g_look_on;

/* The second look at the seed, as in hs-launch. With a new number every seeded part starts again from the seed now given, in the
 * order of a start; the services go on as they are and keep the seed they have read. The ports are ours only while we look.
 * What else is planned from the seed (faults) has to be planned anew here too, after the random stream. */
static int look_again(unsigned off, hs_rng *rng, hs_point *pt)
{
	char seed[HS_BRANCH_SEED_TEXT];
	hs_prelude pre;
	int fresh;

	if (!g_look_on || now_ns() < g_look.next_ns)
		return 0;
	if (iopl(3) != 0)
		return stop_run("ports", errno);
	fresh = hs_branch_look(&g_look, seed);
	if (iopl(0) != 0)
		return stop_run("ports", errno);
	if (fresh <= 0)
		return fresh < 0 ? stop_run("branch", EIO) : 0;
	if (hs_seedfile_put(g_seed_dir, seed) != 0)
		return stop_run("seed-file", errno);
	hs_rng_seed(rng, g_look.seed);
	hs_plan_prelude(rng, &pre);
	if (!(off & HS_OFF_RNG) && add_entropy(&pre) != 0)
		return stop_run("entropy", errno);
	if (!(off & HS_OFF_PHASE))
		hs_burn(pre.phase_branches);
	if (off & HS_OFF_PREEMPT)
		return 0;
	hs_agenda_drop(&g_agenda, DO_PREEMPT, -1);
	hs_plan_point(rng, pt);
	return hs_agenda_add(&g_agenda, now_ns() + (long long)pt->interval_ns, DO_PREEMPT, 0) != 0 ? stop_run("agenda", 0) : 0;
}
#endif

/* How long the loop of the trial may sleep. */
static long long trial_wait(void)
{
	long long wait_ns = next_wait();

#if HS_BRANCH_POINTS
	if (g_look_on && wait_ns > HS_BRANCH_LOOK_NS)
		return HS_BRANCH_LOOK_NS;
#endif
	return wait_ns;
}

/* From the restore to the end of the test service. */
static int trial(unsigned off)
{
	hs_rng rng;
	hs_point pt;
	hs_word w;
	char seed[HS_ENV_SCRATCH];
	char line[64];
	int done = 0;
	int status = 0;
	int code = 0;
	int sig = 0;
	int n;
	int rc;

	g_trial = 1;
	for (n = 0; n < g_plan.nservices; n++) /* the host reads a trial from the save on */
		g_svc[n].ooms_said = g_svc[n].many_files_said = 0;
	rc = after_restore(off, &rng, seed);
	if (rc != 0) {
		(void)kill(-1, SIGKILL);
		return rc;
	}
#if HS_BRANCH_POINTS
	if (g_look_on && hs_branch_start(&g_look, &hs_real_ops, seed) != 0)
		return stop_run("branch", EPERM);
#endif
	/* These reads took the I/O ports. A health check or a service that is started from now on would have them too. */
	if (iopl(0) != 0)
		return stop_run("ports", errno);
	if (hs_seedfile_put(g_seed_dir, seed) != 0)
		return stop_run("seed-file", errno);
	if (start_program(g_plan.test, seed, &w) != 0) {
		(void)stop_run_for(g_plan.test, w.stage[0] != '\0' ? w.stage : "start", "service-setup", w.err);
		return RC_NOSTART;
	}
	if (!(off & HS_OFF_PREEMPT)) {
		hs_plan_point(&rng, &pt);
		if (hs_agenda_add(&g_agenda, now_ns() + (long long)pt.interval_ns, DO_PREEMPT, 0) != 0)
			return stop_run("agenda", 0);
	}
	if (plan_test_steps() != 0)
		return stop_run("test-steps", EINVAL);
	for (;;) {
		hs_item it;

		(void)pump(trial_wait());
#if HS_BRANCH_POINTS
		rc = look_again(off, &rng, &pt);
		if (rc != 0)
			return rc;
#endif
		rc = reap(&done, &status);
		if (rc != 0)
			return rc;
		if (done)
			break;
		while (hs_agenda_take(&g_agenda, now_ns(), &it)) {
			rc = trial_step(&it, &rng, &pt);
			if (rc != 0)
				return rc;
		}
	}
	/* Every service that had ended by now has been reported: what follows is our own doing. */
	kill_all();
	for (n = 0; n < g_plan.nservices; n++)
		look_at_memory(n);
	say_if_short();
	if (WIFSIGNALED(status))
		sig = WTERMSIG(status);
	else
		code = WEXITSTATUS(status);
	(void)snprintf(line, sizeof(line), "HS_EXIT %d %d", code, sig);
	say(line);
	return sig != 0 ? 128 + sig : code;
}

static void no_op(int sig)
{
	(void)sig;
}

static int run_mode(unsigned off)
{
	struct sigaction sa;
	sigset_t block;
	hs_rng rng;
	hs_prelude pre;
	int n;
	int rc = load_plan();

	if (rc != 0)
		return rc;
#if HS_BRANCH_POINTS
	g_look_on = hs_branch_wanted(HS_BRANCH_FILE);
	if (g_look_on < 0)
		return report_fail("branch", errno);
#endif
	for (n = 0; n < HS_PLAN_SERVICES; n++)
		g_svc[n].fd[0] = g_svc[n].fd[1] = g_svc[n].check_fd = g_svc[n].events_fd = -1;
	hs_share_init(&g_share, g_plan.nservices, g_plan.test);
	if (hs_autogroup_off(HS_AUTOGROUP_PATH) != 0)
		return report_fail("autogroup", errno);
	/* The start has a fixed random stream; the seed is read after the restore. */
	hs_rng_seed(&rng, 0);
	hs_plan_prelude(&rng, &pre);
	if (!(off & HS_OFF_RNG) && add_entropy(&pre) != 0)
		return report_fail("entropy", errno);
	g_vmstat = open("/proc/vmstat", O_RDONLY | O_CLOEXEC);
	g_own_pids = open("/proc/self/ns/pid", O_RDONLY | O_CLOEXEC);
	if (g_vmstat < 0 || g_own_pids < 0)
		return report_fail("proc", errno);
	g_kmsg = open("/dev/kmsg", O_RDONLY | O_NONBLOCK | O_CLOEXEC);
	if (g_kmsg < 0 || lseek(g_kmsg, 0, SEEK_END) < 0)
		return report_fail("kernel-log", errno);
	g_oom_before = hs_read_oom(g_vmstat);
	if (g_oom_before < 0)
		return report_fail("proc", EIO);
	if (write_word("/proc/self/oom_score_adj", "-1000") != 0) /* a memory kill takes a service, never the one who reports it */
		return report_fail("oom-score", errno);
	rc = set_up_guest();
	if (rc != 0)
		return rc;
	sigemptyset(&block);
	sigaddset(&block, SIGCHLD);
	memset(&sa, 0, sizeof(sa));
	sa.sa_handler = no_op; /* so that a process that ends wakes the loop */
	sigemptyset(&sa.sa_mask);
	if (sigaction(SIGCHLD, &sa, NULL) != 0 || sigprocmask(SIG_BLOCK, &block, &g_mask) != 0 || signal(SIGPIPE, SIG_IGN) == SIG_ERR)
		return report_fail("signal", errno);
	if (!(off & HS_OFF_PREEMPT) && hs_preempt_enter() != 0)
		return report_fail("sched", errno);
	rc = bring_up();
	if (rc == 0)
		rc = reach_ready();
	return rc != 0 ? rc : trial(off);
}

int main(int argc, char **argv)
{
	unsigned off = 0;
	unsigned extra = 0;

	if (hs_parse_off(HS_BUILD_OFF, &off) != 0) {
		(void)report_fail("build", EINVAL);
		return RC_USAGE;
	}
	if (argc == 2 && strcmp(argv[1], "check") == 0)
		return check_mode();
	if (argc >= 2 && strcmp(argv[1], "ready-run") == 0) {
		if (argc == 2)
			return run_mode(off);
		if (argc == 4 && strcmp(argv[2], "--off") == 0 && hs_parse_off(argv[3], &extra) == 0)
			return run_mode(off | extra);
	}
	(void)report_fail("usage", EINVAL);
	return RC_USAGE;
}
