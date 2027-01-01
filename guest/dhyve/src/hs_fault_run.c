#include "hs_fault_run.h"

#include <string.h>

enum { WAITING, ACTIVE, STOPPING, DONE };

hs_ask_word hs_ask_feed(hs_ask *a, char c)
{
	size_t n = a->n;

	if (c != '\n') {
		if (n == sizeof(a->text))
			return HS_ASK_WRONG;
		a->text[a->n++] = c;
		return HS_ASK_NOTHING;
	}
	a->n = 0;
	if (n == 5 && memcmp(a->text, "quiet", n) == 0)
		return HS_ASK_QUIET;
	return n == 2 && memcmp(a->text, "go", n) == 0 ? HS_ASK_GO : HS_ASK_WRONG;
}

void hs_fault_run_init(hs_fault_run *r, const hs_faults *plan)
{
	memset(r, 0, sizeof(*r));
	r->plan = *plan;
}

static uint64_t position(const hs_fault_run *r, int64_t now)
{
	uint64_t at = r->stood_ns;

	if (r->running && now > r->since)
		at += (uint64_t)(now - r->since);
	return at < r->plan.window_ns ? at : r->plan.window_ns;
}

/* The earliest thing that is still to come: 1 with its moment in the window, or 0. An end comes before a beginning at the same
 * moment: what is active stands before what waits. index is HS_FAULTS_MAX for the end of the window. */
static int earliest(const hs_fault_run *r, uint64_t *moment, size_t *index)
{
	size_t i;

	if (!r->begun || r->over)
		return 0;
	*moment = r->plan.window_ns;
	*index = HS_FAULTS_MAX;
	for (i = 0; i < r->plan.n; i++) {
		const hs_fault *f = &r->plan.f[i];

		if (r->state[i] == ACTIVE && f->kind != HS_KILL && f->start_ns + f->length_ns <= *moment &&
		    (*index == HS_FAULTS_MAX || f->start_ns + f->length_ns < *moment)) {
			*moment = f->start_ns + f->length_ns;
			*index = i;
		} else if (r->state[i] == WAITING && (*index == HS_FAULTS_MAX || f->start_ns < *moment)) {
			*moment = f->start_ns;
			*index = i;
		}
	}
	return 1;
}

int hs_fault_next(hs_fault_run *r, int64_t now, hs_fault_act *act)
{
	uint64_t moment;
	size_t i;

	for (i = 0; i < r->plan.n; i++) {
		if (r->state[i] == STOPPING) {
			r->state[i] = DONE;
			act->what = HS_FAULT_END_ASKED;
			act->fault = &r->plan.f[i];
			return 1;
		}
	}
	if (!r->running || !earliest(r, &moment, &i) || moment > position(r, now))
		return 0;
	if (i == HS_FAULTS_MAX) {
		r->over = 1;
		act->what = HS_FAULT_OVER;
		act->fault = NULL;
		return 1;
	}
	act->fault = &r->plan.f[i];
	act->what = r->state[i] == WAITING ? HS_FAULT_BEGIN : HS_FAULT_END;
	r->state[i] = r->state[i] == WAITING ? ACTIVE : DONE;
	return 1;
}

int hs_fault_deadline(const hs_fault_run *r, int64_t *when)
{
	uint64_t moment;
	size_t i;

	if (!r->running || !earliest(r, &moment, &i))
		return 0;
	*when = r->since + (int64_t)(moment - r->stood_ns);
	return 1;
}

/* Whether hs_fault_next would have something to say. */
static int is_due(const hs_fault_run *r, int64_t now)
{
	hs_fault_run copy = *r;
	hs_fault_act act;

	return hs_fault_next(&copy, now, &act);
}

int hs_fault_go(hs_fault_run *r, int64_t now)
{
	if (is_due(r, now))
		return -1;
	if (!r->running) {
		r->begun = 1;
		r->running = 1;
		r->since = now;
	}
	return 0;
}

int hs_fault_quiet(hs_fault_run *r, int64_t now)
{
	size_t i;

	if (is_due(r, now))
		return -1;
	r->stood_ns = position(r, now);
	r->running = 0;
	for (i = 0; i < r->plan.n; i++)
		if (r->state[i] == ACTIVE && r->plan.f[i].kind != HS_KILL)
			r->state[i] = STOPPING;
	return 0;
}

int hs_fault_take(hs_fault_run *r, int64_t now, const hs_faults *next, int *begun, uint64_t *at_ns)
{
	hs_faults merged;
	uint64_t at = position(r, now);

	if (is_due(r, now) || hs_faults_branch(&r->plan, r->begun, at, next, &merged) != 0)
		return -1;
	/* Faults begin in the order of the list, so what stays is its front, and every state after that is WAITING already. */
	r->plan = merged;
	*begun = r->begun;
	*at_ns = at;
	return 0;
}
