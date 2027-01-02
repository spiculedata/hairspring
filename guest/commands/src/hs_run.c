/* hs-run: runs a user's test commands in an order, at moments and side by side as a seed decides.
 *
 *   hs-run [--for TIME] [--width N] [--wait TIME] [--dir DIR] [--every-check yes]
 *          [--number-in NAME] [--no-answer CODE] [--KIND COMMAND]...
 *
 * KIND is first, parallel, serial, anytime, eventually or finally; COMMAND is a line for /bin/sh. Without any, the executable
 * files DIR/<kind>_<name> are used (DIR is /hairspring/test). It exits 0 when all went well, 1 when a command failed that must
 * not, and 2 when it was called wrongly. The same seed and list give the same order. See docs/experimental-commands.md. */
#include "hs_setup.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#define NS_PER_MS 1000000LL
#define FOREVER_NS (1LL << 62)
#define DEFAULT_FOR_MS 5000u
#define DEFAULT_WAIT_MS 5000u
#define DEFAULT_WIDTH 4u
#define DEFAULT_DIR "/hairspring/test"
#define RETRY_MS 200
#define ANYTIME_PLACE HS_MAX_WIDTH
#define FAULTS "/dev/hs/faults"
#define FAULTS_DONE "/dev/hs/faults-done"

enum { ALL_WELL = 0, FAILED = 1, MISUSED = 2, STOPPED = 143 };

/* Whether an ended command counts, and says so; the first that does is kept for the last line. A command that was killed by hs-run says nothing about the system. */
static int counts(hs_run *r, const hs_job *job)
{
	char how[32];
	int hint = r->with_faults && (job->command->kind == HS_PARALLEL || job->command->kind == HS_SERIAL);

	if (job->killed || job->status == 0)
		return 0;
	if (r->no_answer != 0 && WIFEXITED(job->status) && WEXITSTATUS(job->status) == r->no_answer &&
	    job->command->kind != HS_EVENTUALLY && job->command->kind != HS_FINALLY) {
		r->unanswered++;
		return 0;
	}
	hs_say(&r->jobs, "%s: %s `%s` ended with %s", hint ? "hint, faults are on" : "failed",
	       hs_kind_name(job->command->kind), job->command->name, hs_ending(job->status, how, sizeof(how)));
	if (!hint && r->culprit == NULL) {
		r->culprit = job->command;
		r->culprit_status = job->status;
	}
	return !hint;
}

/* Runs one command alone to its end, or until `until_ns`, when it is killed. Gives its waitpid status, or -1 when it could not be
 * started or hs-run was told to stop. */
static int run_alone(hs_run *r, int command, uint64_t start, int64_t until_ns)
{
	hs_job *job = &r->jobs.job[0];

	if (hs_look_for_new_seed(r) < 0)
		return -1;
	if (hs_jobs_start(&r->jobs, 0, &r->command[command], start) != 0)
		return hs_misused("cannot start a process", strerror(errno));
	while (!job->ended && !hs_jobs_told_to_stop() && hs_now_ns() < until_ns)
		hs_jobs_wait(&r->jobs, until_ns);
	if (!job->ended && !hs_jobs_told_to_stop())
		hs_jobs_kill(&r->jobs);
	return job->ended ? job->status : -1;
}

static int run_first(hs_run *r)
{
	for (size_t i = 0; i < r->count; i++) {
		if (r->command[i].kind != HS_FIRST)
			continue;
		if (run_alone(r, (int)i, 0, FOREVER_NS) == -1)
			return hs_jobs_told_to_stop() ? STOPPED : FAILED;
		if (counts(r, &r->jobs.job[0]))
			return FAILED;
	}
	return ALL_WELL;
}

/* One lane, or the `anytime` commands: what comes next there, and when. */
typedef struct {
	hs_step next;
	int64_t due_ns;
	unsigned done; /* steps that were started */
	int busy;
} lane;

typedef struct {
	hs_round round;
	uint64_t number;
	lane lanes[HS_MAX_WIDTH];
	lane any;
	int has_any;
	int64_t end_ns;
} middle;

static void lane_next(lane *l, hs_step step, int64_t now)
{
	l->next = step;
	l->due_ns = now + step.pause_ms * NS_PER_MS;
	l->busy = 0;
}

static void open_round(hs_run *r, middle *m, int64_t now)
{
	hs_mix_round(&r->mix, m->number, &m->round);
	for (unsigned i = 0; i < m->round.lanes; i++) {
		m->lanes[i].done = 0;
		lane_next(&m->lanes[i], m->round.step[i][0], now);
	}
}

static void open_any(hs_run *r, middle *m, int64_t now)
{
	hs_step step;

	m->has_any = hs_mix_anytime(&r->mix, m->any.done, &step) == 0;
	if (m->has_any)
		lane_next(&m->any, step, now);
}

/* Starts what is due in a lane, or takes up what has ended there. 1 when a command failed that must not. */
static int serve_lane(hs_run *r, lane *l, unsigned place, uint64_t start, int64_t now, int over, int *ended)
{
	hs_job *job = &r->jobs.job[place];

	*ended = 0;
	if (l->busy) {
		if (!job->ended)
			return 0;
		*ended = 1;
		l->busy = 0;
		return counts(r, job);
	}
	if (over || now < l->due_ns)
		return 0;
	if (hs_jobs_start(&r->jobs, place, &r->command[l->next.command], start) != 0) {
		(void)hs_misused("cannot start a process", strerror(errno));
		return 1;
	}
	l->busy = 1;
	l->done++;
	return 0;
}

/* The number of a start comes from its place in the plan and not from the clock, so that its choices are the same each time. */
static uint64_t start_number(const middle *m, unsigned at)
{
	return (m->number * HS_MAX_WIDTH + at) * HS_LANE_MAX + m->lanes[at].done;
}

/* Another seed: what runs may end, nothing more of the old round is started, and the next round comes from the new plan. */
static void follow_new_seed(hs_run *r, middle *m, int64_t now)
{
	for (unsigned i = 0; i < m->round.lanes; i++)
		m->round.steps[i] = m->lanes[i].done;
	if (!m->any.busy)
		open_any(r, m, now);
}

static int serve_round(hs_run *r, middle *m, int64_t now, int over)
{
	int open = 0, ended;

	for (unsigned i = 0; i < m->round.lanes; i++) {
		lane *l = &m->lanes[i];

		if (l->done == m->round.steps[i] && !l->busy)
			continue;
		if (serve_lane(r, l, i, start_number(m, i), now, over, &ended))
			return 1;
		if (ended && l->done < m->round.steps[i])
			lane_next(l, m->round.step[i][l->done], now);
		open |= l->busy || l->done < m->round.steps[i];
	}
	if (!open && m->round.lanes > 0 && !over) {
		m->number++;
		open_round(r, m, now);
	}
	return 0;
}

static int64_t next_due(const middle *m, int over)
{
	int64_t due = over ? FOREVER_NS : m->end_ns;

	for (unsigned i = 0; i < m->round.lanes && !over; i++)
		if (!m->lanes[i].busy && m->lanes[i].done < m->round.steps[i] && m->lanes[i].due_ns < due)
			due = m->lanes[i].due_ns;
	if (!over && m->has_any && !m->any.busy && m->any.due_ns < due)
		due = m->any.due_ns;
	return due;
}

static int something_is_due(const middle *m, int64_t now, int over)
{
	return !over && next_due(m, over) <= now;
}

static int kills_at_end(const hs_run *r)
{
	return r->mix.end >= 0 && r->command[r->mix.end].kind == HS_EVENTUALLY;
}

/* Kills what runs. A command that had ended by itself before that counts as at any other time. */
static int end_middle(hs_run *r, const middle *m)
{
	int failed = 0;

	hs_jobs_kill(&r->jobs);
	for (unsigned i = 0; i < m->round.lanes; i++)
		failed |= m->lanes[i].busy && counts(r, &r->jobs.job[i]);
	failed |= m->any.busy && counts(r, &r->jobs.job[ANYTIME_PLACE]);
	return failed ? FAILED : ALL_WELL;
}

/* Runs the middle part until its time is over; then nothing is started, and what runs is killed or finishes, by the end chosen. */
static int run_middle(hs_run *r)
{
	middle m = {0};
	int ended, over = 0, seen;

	m.end_ns = hs_now_ns() + r->for_ms * NS_PER_MS;
	open_round(r, &m, hs_now_ns());
	open_any(r, &m, hs_now_ns());
	if (m.round.lanes == 0 && !m.has_any)
		return ALL_WELL;
	for (;;) {
		int64_t now = hs_now_ns();

		if (hs_jobs_told_to_stop())
			return STOPPED;
		over = now >= m.end_ns;
		seen = something_is_due(&m, now, over) ? hs_look_for_new_seed(r) : 0;
		if (seen < 0)
			return FAILED;
		if (seen > 0)
			follow_new_seed(r, &m, now);
		if (serve_round(r, &m, now, over))
			return FAILED;
		if (m.has_any && serve_lane(r, &m.any, ANYTIME_PLACE, m.any.done, now, over, &ended))
			return FAILED;
		if (m.has_any && ended)
			open_any(r, &m, now);
		if (over && (kills_at_end(r) || hs_jobs_running(&r->jobs) == 0))
			break;
		hs_jobs_wait(&r->jobs, next_due(&m, over));
	}
	hs_say(&r->jobs, "the middle part is over after %llu whole rounds", (unsigned long long)m.number);
	return end_middle(r, &m);
}

/* Asks the machine to end every fault and waits until that is done. */
static int stop_faults(hs_run *r)
{
	char answer[64];
	int fd, ok;

	if (!r->with_faults)
		return 0;
	fd = open(FAULTS, O_WRONLY | O_CLOEXEC);
	ok = fd >= 0 && write(fd, "quiet\n", 6) == 6;
	(void)close(fd);
	fd = ok ? open(FAULTS_DONE, O_RDONLY | O_CLOEXEC) : -1;
	ok = fd >= 0 && read(fd, answer, sizeof(answer)) > 0;
	(void)close(fd);
	if (!ok)
		return hs_misused("the faults could not be stopped", strerror(errno));
	hs_say(&r->jobs, "faults are stopped");
	return 0;
}

/* Asks one check; an `eventually` check again until it is true or the time is over. */
static int ask(hs_run *r, int check)
{
	int64_t until = hs_now_ns() + r->wait_ms * NS_PER_MS;
	int again = r->command[check].kind == HS_EVENTUALLY;
	uint64_t start = 0;

	for (;;) {
		int status = run_alone(r, check, start++, again ? until : FOREVER_NS);

		if (hs_jobs_told_to_stop())
			return STOPPED;
		if (status != -1 && r->jobs.job[0].killed) {
			hs_say(&r->jobs, "failed: eventually `%s` had not ended when --wait was over", r->command[check].name);
			return FAILED;
		}
		if (status == 0)
			return ALL_WELL;
		if (status == -1 || !again || hs_now_ns() + RETRY_MS * NS_PER_MS >= until)
			break;
		hs_jobs_wait(&r->jobs, hs_now_ns() + RETRY_MS * NS_PER_MS);
	}
	(void)counts(r, &r->jobs.job[0]);
	return FAILED;
}

static int run_end(hs_run *r)
{
	int rc = ALL_WELL, check;

	/* The plan is read again each time: a new seed may choose other checks. */
	for (unsigned i = 0; rc == ALL_WELL && (check = hs_mix_end(&r->mix, i)) >= 0 && (i == 0 || r->every_check); i++)
		rc = ask(r, check);
	return rc;
}

/* The last line: a verdict quotes the start of it, and by now other commands were stopped. So the ending comes before the command,
 * and a line break in a command is written as \n. */
static void say_what_failed(const hs_run *r)
{
	char how[32], name[256];
	size_t n = 0;

	for (const char *c = r->culprit->name; *c != '\0' && n + 2 < sizeof(name); c++) {
		if (*c == '\n')
			name[n++] = '\\';
		name[n++] = *c == '\n' ? 'n' : *c;
	}
	name[n] = '\0';
	hs_say(&r->jobs, "the test failed with %s: %s `%s`", hs_ending(r->culprit_status, how, sizeof(how)), hs_kind_name(r->culprit->kind), name);
}

static int run_all(hs_run *r)
{
	int rc;

	hs_say(&r->jobs, "seed %llu, %zu commands", (unsigned long long)r->seed, r->count);
	rc = run_first(r);
	if (rc == ALL_WELL)
		rc = run_middle(r);
	if (rc == ALL_WELL && r->mix.end >= 0)
		rc = stop_faults(r) == 0 ? run_end(r) : FAILED;
	hs_jobs_kill(&r->jobs);
	if (rc == ALL_WELL && r->unanswered > 0)
		hs_say(&r->jobs, "all went well; %llu commands could not do their work", (unsigned long long)r->unanswered);
	else if (rc == ALL_WELL)
		hs_say(&r->jobs, "all went well");
	else if (rc == FAILED && r->culprit != NULL)
		say_what_failed(r);
	return rc;
}

int main(int argc, char **argv)
{
	static hs_run r = {.for_ms = DEFAULT_FOR_MS, .wait_ms = DEFAULT_WAIT_MS, .width = DEFAULT_WIDTH, .dir = DEFAULT_DIR};

	if (hs_read_options(&r, argc, argv) != 0 || (r.count == 0 && hs_read_dir(&r) != 0) || hs_read_seed(&r) != 0)
		return MISUSED;
	if (hs_mix_init(&r.mix, r.command, r.count, r.width, r.seed) != 0 || hs_jobs_open(&r.jobs) != 0)
		return MISUSED;
	r.with_faults = access(FAULTS, F_OK) == 0;
	return run_all(&r);
}
