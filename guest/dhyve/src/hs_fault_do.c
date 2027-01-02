#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_fault_do.h"

#include "hs_box.h"
#include "hs_branch.h"
#include "hs_fault_run.h"
#include "hs_ready_run.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int g_marked;
static hs_fault_run g_run;
static const hs_plan *g_plan;
static const hs_fault_hands *g_hands;
static int g_ask_fd = -1;
static int g_done_fd = -1;
static hs_ask g_ask;
static hs_ask_word g_asked; /* a whole line of the test that is not carried out yet */
static int g_owed;          /* it has asked for quiet and has no answer yet */
static hs_faults g_new;     /* a new seed's schedule that is not taken yet */
static char g_new_seed[HS_BRANCH_SEED_TEXT]; /* empty: there is none */
static unsigned char g_skipped[HS_FAULT_NUMBER_MAX + 1]; /* by the fault's number: it was left out, so its end is no news */

int hs_fault_do_marked(const char *path)
{
	static const char WORD[] = "schedule\n";
	char text[sizeof(WORD)];
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	ssize_t n;

	if (fd < 0)
		return errno == ENOENT ? 0 : -1;
	n = read(fd, text, sizeof(text));
	(void)close(fd);
	if (n != (ssize_t)sizeof(WORD) - 1 || memcmp(text, WORD, (size_t)n) != 0) {
		errno = EINVAL;
		return -1;
	}
	g_marked = 1;
	return 0;
}

int hs_fault_do_is_marked(void)
{
	return g_marked;
}

static int is_on(int service, int network)
{
	const hs_service *s = &g_plan->services[service];
	int i;

	for (i = 0; i < s->nnets; i++)
		if (s->nets[i].network == network)
			return 1;
	return 0;
}

/* The schedule that the machine was given, checked against the plan. 0, or the status to leave with. *number: that of its seed. A machine
 * that is saved in the middle of this reads the end of another schedule, and then reads it all again. */
static int read_schedule(hs_faults *faults, uint64_t *number)
{
	static char text[HS_FAULTS_FIELD + 1];
	uint64_t before;
	size_t i;
	int line;
	int rc;

	*number = g_hands->given();
	do {
		before = *number;
		rc = hs_fw_wide("opt/hs/faults", HS_FAULTS_FIELD, text);
		*number = g_hands->given();
	} while (*number != before);
	if (rc != 0)
		return g_hands->fail("faults-field", 0);
	line = hs_faults_read(text, HS_FAULTS_FIELD, faults);
	if (line != 0)
		return g_hands->fail("faults-text", line);
	for (i = 0; i < faults->n; i++) {
		const hs_fault *f = &faults->f[i];

		if (f->kind == HS_CLOCK) {
			if (!g_hands->may_clock(f->amount))
				return g_hands->fail("faults-clock", f->number);
			continue;
		}
		if (f->kind == HS_PARTITION) {
			if (g_plan->nservices < 32 && (f->group[0] | f->group[1]) >> g_plan->nservices != 0)
				return g_hands->fail("faults-target", f->number);
			continue;
		}
		if (f->service >= g_plan->nservices || (f->network < 0 ? f->service == g_plan->test : !is_on(f->service, f->network)))
			return g_hands->fail("faults-target", f->number);
	}
	return 0;
}

int hs_fault_do_read(const hs_plan *plan, const hs_fault_hands *hands)
{
	static hs_faults faults;
	uint64_t number;
	int rc;

	if (!g_marked)
		return 0;
	g_plan = plan;
	g_hands = hands;
	rc = read_schedule(&faults, &number);
	if (rc == 0)
		hs_fault_run_init(&g_run, &faults);
	return rc;
}

int hs_fault_do_renew(const char *seed, uint64_t number)
{
	uint64_t given;
	int rc;

	if (!g_marked)
		return 0;
	rc = read_schedule(&g_new, &given);
	(void)snprintf(g_new_seed, sizeof(g_new_seed), "%s", given == number ? seed : "");
	return rc;
}

static void say_taken(const char *at)
{
	char detail[64];

	(void)snprintf(detail, sizeof(detail), "seed:%s,at:%s", g_new_seed, at);
	g_hands->event("branch", "-", detail);
	g_new_seed[0] = '\0';
}

/* Nothing of the old schedule is due at now. */
static int take_new(int64_t now)
{
	char at[24] = "-";
	uint64_t at_ns;
	int begun;

	if (hs_fault_take(&g_run, now, &g_new, &begun, &at_ns) != 0)
		return g_hands->fail("faults-next", 0); /* it has another window */
	if (begun)
		(void)snprintf(at, sizeof(at), "%llu", (unsigned long long)at_ns);
	say_taken(at);
	return 0;
}

void hs_fault_do_leave(void)
{
	if (g_new_seed[0] != '\0')
		say_taken("end");
}

/* Opened for both ways, so that neither end is ever waited for and the pipe never looks closed. */
static int open_pipe(pid_t test, const char *name)
{
	char path[96];
	struct stat st;
	int fd;

	(void)snprintf(path, sizeof(path), "/proc/%d/root%s", (int)test, name);
	fd = open(path, O_RDWR | O_NONBLOCK | O_NOFOLLOW | O_CLOEXEC);
	if (fd >= 0 && (fstat(fd, &st) != 0 || !S_ISFIFO(st.st_mode))) {
		(void)close(fd);
		errno = ENOTSUP;
		return -1;
	}
	return fd;
}

int hs_fault_do_open(pid_t test, const hs_fault_hands *hands)
{
	if (!g_marked)
		return 0;
	g_ask_fd = open_pipe(test, HS_ASK_PIPE);
	if (g_ask_fd >= 0)
		g_done_fd = open_pipe(test, HS_ASK_DONE_PIPE);
	return g_done_fd < 0 ? hands->fail("faults-pipe", errno) : 0;
}

int hs_fault_do_fd(void)
{
	return g_ask_fd;
}

void hs_fault_do_close(void)
{
	if (g_ask_fd >= 0)
		(void)close(g_ask_fd);
	g_ask_fd = -1;
}

void hs_fault_do_go(void)
{
	if (!g_marked || g_run.plan.asked)
		return;
	(void)hs_fault_go(&g_run, g_hands->now()); /* it only refuses when something is due, and nothing is before the first go */
	g_hands->event("go", "-", "-");
}

int hs_fault_do_deadline(int64_t *when)
{
	return hs_fault_deadline(&g_run, when);
}

static int freeze(int service, int on)
{
	char path[64];
	int fd;
	ssize_t n;

	(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/cgroup.freeze", service);
	fd = open(path, O_WRONLY | O_CLOEXEC);
	if (fd < 0)
		return g_hands->fail_for(service, "freeze", "service-freeze", errno);
	n = write(fd, on ? "1" : "0", 1);
	if (n != 1) {
		int e = errno;

		(void)close(fd);
		return g_hands->fail_for(service, "freeze", "service-freeze", e);
	}
	(void)close(fd);
	return 0;
}

static void say_it(const hs_fault *f, const char *kind, const char *detail)
{
	char target[32];

	if (f->service < 0)
		(void)snprintf(target, sizeof(target), "-");
	else if (f->network < 0)
		(void)snprintf(target, sizeof(target), "%d", f->service);
	else
		(void)snprintf(target, sizeof(target), "%d/%d", f->service, f->network);
	g_hands->event(kind, target, detail);
}

static int skip(const hs_fault *f)
{
	char detail[16];

	(void)snprintf(detail, sizeof(detail), "skip:%d", f->number);
	g_skipped[f->number] = 1;
	say_it(f, f->kind == HS_KILL || f->kind == HS_RESTART ? "stop" : hs_fault_name(f->kind), detail);
	return 0;
}

static int begin(const hs_fault *f)
{
	char detail[16];
	int rc = 0;

	if (f->service >= 0 && g_hands->gone(f->service))
		return skip(f);
	(void)snprintf(detail, sizeof(detail), "on:%d", f->number);
	switch (f->kind) {
	case HS_KILL: /* the same stop, and nothing starts it again */
	case HS_RESTART:
		rc = g_hands->stop(f->service, detail);
		return rc == 0 && g_hands->gone(f->service) ? skip(f) : rc; /* it was ending when we came */
	case HS_PAUSE:
		rc = g_hands->hold(f->service, 1);
		if (rc == 0)
			rc = freeze(f->service, 1);
		if (rc == 0)
			say_it(f, "pause", detail);
		return rc;
	case HS_CUT:
		rc = g_hands->cable(f->service, f->network, 0);
		if (rc == 0)
			say_it(f, "cut", detail);
		return rc;
	case HS_DELAY:
	case HS_LOSS:
		rc = g_hands->shape(f->service, f->network, f->kind == HS_DELAY ? (uint32_t)f->amount : 0, f->kind == HS_LOSS ? (uint32_t)f->amount : 0, f->seed);
		if (rc == 0)
			say_it(f, hs_fault_name(f->kind), detail);
		return rc;
	case HS_CLOCK:
		rc = g_hands->clock(f->amount);
		if (rc == 0)
			say_it(f, "clock", detail);
		return rc;
	case HS_PARTITION:
		rc = g_hands->split(f->group[0], f->group[1]);
		if (rc == 0)
			say_it(f, "partition", detail);
		return rc;
	default:
		return g_hands->fail("faults-kind", f->number);
	}
}

/* A service may have ended by itself since its fault began. The fault is over all the same. */
static int end(const hs_fault *f)
{
	char detail[16];
	int rc = 0;

	if (g_skipped[f->number])
		return 0;
	(void)snprintf(detail, sizeof(detail), "off:%d", f->number);
	switch (f->kind) {
	case HS_RESTART:
		return g_hands->start(f->service, detail);
	case HS_PAUSE:
		rc = freeze(f->service, 0);
		if (rc == 0)
			say_it(f, "resume", detail);
		if (rc == 0)
			rc = g_hands->hold(f->service, 0);
		return rc;
	case HS_CUT:
		rc = g_hands->cable(f->service, f->network, 1);
		if (rc == 0)
			say_it(f, "heal", detail);
		return rc;
	case HS_DELAY:
	case HS_LOSS:
		rc = g_hands->shape(f->service, f->network, 0, 0, 0);
		if (rc == 0)
			say_it(f, hs_fault_name(f->kind), detail);
		return rc;
	case HS_CLOCK:
		rc = g_hands->clock(0);
		if (rc == 0)
			say_it(f, "clock", detail);
		return rc;
	case HS_PARTITION:
		rc = g_hands->split(0, 0);
		if (rc == 0)
			say_it(f, "partition", detail);
		return rc;
	default:
		return g_hands->fail("faults-kind", f->number);
	}
}

/* The next whole line of the test, byte by byte: what follows it stays in the pipe until it is carried out. */
static int read_ask(void)
{
	while (g_ask_fd >= 0 && g_asked == HS_ASK_NOTHING) {
		char byte;
		ssize_t n = read(g_ask_fd, &byte, 1);

		if (n == 1)
			g_asked = hs_ask_feed(&g_ask, byte);
		else if (n == 0 || errno == EAGAIN)
			return 0;
		else if (errno != EINTR)
			return g_hands->fail("faults-pipe", errno);
	}
	return 0;
}

static void forget_answer(void)
{
	char old[64];

	g_owed = 0;
	while (read(g_done_fd, old, sizeof(old)) > 0)
		;
}

/* Carries out what the test asked for, if anything. Something may have come due since the last look: that is done first. */
static int do_asked(int *did)
{
	int rc = read_ask();
	int changes = !g_run.over;

	*did = g_asked != HS_ASK_NOTHING;
	if (rc != 0 || !*did)
		return rc;
	if (g_asked == HS_ASK_WRONG)
		return g_hands->fail("faults-ask", 0);
	if (g_asked == HS_ASK_QUIET) {
		changes &= g_run.running;
		if (changes && hs_fault_quiet(&g_run, g_hands->now()) != 0)
			return 0;
	} else {
		changes &= !g_run.running;
		if (changes && hs_fault_go(&g_run, g_hands->now()) != 0)
			return 0;
	}
	if (changes)
		g_hands->event(g_asked == HS_ASK_QUIET ? "quiet" : "go", "-", "-");
	forget_answer();
	g_owed = g_asked == HS_ASK_QUIET;
	g_asked = HS_ASK_NOTHING;
	return 0;
}

static int answer(void)
{
	static const char QUIET[] = "quiet\n";

	if (!g_owed || !g_hands->settled())
		return 0;
	g_owed = 0;
	return write(g_done_fd, QUIET, sizeof(QUIET) - 1) != (ssize_t)sizeof(QUIET) - 1 ? g_hands->fail("faults-pipe", errno) : 0;
}

int hs_fault_do_next(int *did)
{
	hs_fault_act act;
	int64_t now;
	int rc;

	*did = 0;
	if (!g_marked)
		return 0;
	now = g_hands->now();
	if (!hs_fault_next(&g_run, now, &act)) {
		if (g_new_seed[0] != '\0') {
			*did = 1;
			return take_new(now);
		}
		rc = do_asked(did);
		return rc != 0 || *did ? rc : answer();
	}
	*did = 1;
	if (act.what == HS_FAULT_OVER) {
		g_hands->event("over", "-", "-");
		return 0;
	}
	return act.what == HS_FAULT_BEGIN ? begin(act.fault) : end(act.fault);
}
