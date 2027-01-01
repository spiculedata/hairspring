/* Ready mode's part of the launcher. See hs_ready_run.h. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_ready_run.h"

#include "hs_burn.h"
#include "hs_entropy.h"
#include "hs_fields.h"
#include "hs_oom.h"
#include "hsctl3_core.h"
#include "hsctl3_real.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef HS_RNG_PHASE
#define HS_RNG_PHASE 1
#endif
#define PRE_TICK_NS 10000000L /* before ready: how often to look for a reader of the seed pipe */

static int exit_status_of(int status)
{
	return WIFSIGNALED(status) ? 128 + WTERMSIG(status) : WEXITSTATUS(status);
}

int ready_fail(const char *stage, int err)
{
	(void)kill(-1, SIGKILL);
	return report_fail(stage, err);
}

/* A word on the ready pipe that is not the first `ready`. 0 when the event is not one. */
static int ready_event_fail(int event)
{
	if (event == HS_WORD_TWICE)
		return ready_fail("ready-twice", 0);
	if (event == HS_WORD_BAD)
		return ready_fail("ready-word", EINVAL);
	return 0;
}

/* The program is gone or must not be saved: kill what is left, read what it wrote so that the log has it, and say why. */
static int end_run(const char *stage, int err, pipes *pp, sink *out, const sigset_t *orig)
{
	(void)kill(-1, SIGKILL);
	if (drain(pp, orig))
		out->cut = 1;
	return report_fail(stage, err);
}

static int memory_kill_since(const oom_watch *oom)
{
	return oom->before >= 0 && hs_read_oom(oom->vmstat) > oom->before;
}

/* The program has said `ready`. The machine is saved at the line HS_READY, so what is saved must be a program that is still
 * there and was not killed for memory: a program that is gone would give every seed the same answer, and one the guest killed
 * for memory would make every seed a finding. 0 when the machine may be saved. */
static int may_save(pipes *pp, sink *out, pid_t pid, const sigset_t *orig, int *status, int *reaped, const oom_watch *oom)
{
	if (!*reaped) {
		pid_t w = waitpid(pid, status, WNOHANG);

		if (w == pid)
			*reaped = 1;
		else if (w < 0 && errno != EINTR)
			return ready_fail("wait", errno);
	}
	if (memory_kill_since(oom))
		return end_run("oom-before-ready", 0, pp, out, orig);
	if (*reaped)
		return end_run("ended-at-ready", exit_status_of(*status), pp, out, orig);
	return 0;
}

int wait_ready(ready_state *rs, pipes *pp, sink *out, pid_t pid, const sigset_t *orig, int *status, int *reaped,
	       const oom_watch *oom)
{
	for (;;) {
		int event;
		int waiting;
		pid_t w;

		(void)wait_and_pump(pp, PRE_TICK_NS, orig);
		event = hs_ready_pipes_poll(&rs->rp);
		if (event < 0)
			return ready_fail("ready-read", errno);
		if (event == HS_WORD_TWICE || event == HS_WORD_BAD)
			return ready_event_fail(event);
		if (event == HS_WORD_READY) {
			(void)wait_and_pump(pp, 0, orig); /* what it printed up to the word */
			return may_save(pp, out, pid, orig, status, reaped, oom);
		}
		w = waitpid(pid, status, WNOHANG);
		if (w == pid) {
			*reaped = 1;
			(void)kill(-1, SIGKILL);
			if (drain(pp, orig))
				out->cut = 1;
			event = hs_ready_pipes_poll(&rs->rp);
			if (event == HS_WORD_READY)
				return may_save(pp, out, pid, orig, status, reaped, oom); /* it said ready and then ended */
			if (event == HS_WORD_TWICE || event == HS_WORD_BAD)
				return ready_event_fail(event);
			if (memory_kill_since(oom))
				return ready_fail("oom-before-ready", 0);
			return ready_fail("ended-before-ready", exit_status_of(*status));
		}
		if (w < 0 && errno != EINTR)
			return ready_fail("wait", errno);
		waiting = hs_ready_reader_waiting(&rs->rp);
		if (waiting < 0)
			return ready_fail("seed-probe", errno);
		if (waiting > 0)
			return ready_fail("seed-before-ready", 0);
	}
}

/* One fw_cfg field, as hsctl3 reads it: exactly width bytes. 0, or hsctl3's own status. The program's root has no hsctl3, so
 * the launcher reads the device itself, with the same code. */
static int fw_get(const char *name, unsigned width, char *out)
{
	char wtext[8];
	char *argv[4];
	char *mem = NULL;
	size_t size = 0;
	FILE *o = open_memstream(&mem, &size);
	int rc;

	out[0] = '\0';
	if (o == NULL)
		return HS_EXIT_FWCFG;
	(void)snprintf(wtext, sizeof(wtext), "%u", width);
	argv[0] = (char *)"hsctl3";
	argv[1] = (char *)"get";
	argv[2] = (char *)name;
	argv[3] = wtext;
	rc = hsctl3_run(&hs_real_ops, 4, argv, stdin, o);
	if (fclose(o) != 0 && rc == 0)
		rc = HS_EXIT_FWCFG;
	if (rc == 0 && (size != (size_t)width + 1 || mem[width] != '\n'))
		rc = HS_EXIT_FWCFG;
	if (rc == 0) {
		memcpy(out, mem, width);
		out[width] = '\0';
	}
	free(mem);
	return rc;
}

#ifdef HS_FW_WIDE
int hs_fw_wide(const char *name, unsigned width, char *out)
{
	return fw_get(name, width, out);
}
#endif

/* What init.sh does after HS_READY, for ready mode: the five reads in order and the HS_JOB line. seedtxt gets the seed as
 * decimal text. 0, or RC_FWCFG with the failure line printed. */
static int fw_field(void *ctx, const char *name, unsigned width, char *out)
{
	(void)ctx;
	return fw_get(name, width, out);
}

static int read_job(char *seedtxt)
{
	char line[96];
	int rc = hs_fields_read(fw_field, NULL, line, sizeof(line), seedtxt);

	say(line);
	if (rc == HS_FIELDS_OK)
		return 0;
	(void)report_fail(rc == HS_FIELDS_FWCFG ? "fwcfg" : "seed", 0);
	return RC_FWCFG;
}

/* The seeded parts, switched on at the restore: the random stream, then the start phase. */
int after_restore(unsigned off, hs_rng *rng, char *seedtxt)
{
	hs_prelude pre;
	uint64_t seed;
	int rc = read_job(seedtxt);

	if (rc != 0)
		return rc;
	if (hs_parse_seed(seedtxt, &seed) != 0)
		return report_fail("seed", EINVAL);
	hs_rng_seed(rng, seed);
	hs_plan_prelude(rng, &pre);
#if HS_RNG_PHASE
	if (!(off & HS_OFF_RNG) && add_entropy(&pre) != 0)
		return report_fail("entropy", errno);
	if (!(off & HS_OFF_PHASE))
		hs_burn(pre.phase_branches);
#else
	(void)pre;
	(void)off;
#endif
	return 0;
}

/* After the restore, each time round: a second `ready` or nonsense on the pipe is an error, and the seed goes to a reader
 * that is waiting for it (once; a program that wants it in several places keeps it). */
int ready_service(ready_state *rs, const char *seedtxt)
{
	int event = hs_ready_pipes_poll(&rs->rp);
	int given;

	if (event < 0)
		return ready_fail("ready-read", errno);
	if (event == HS_WORD_TWICE || event == HS_WORD_BAD)
		return ready_event_fail(event);
	if (rs->offered)
		return 0;
	given = hs_ready_offer_seed(&rs->rp, seedtxt);
	if (given < 0)
		return ready_fail("seed-offer", errno);
	rs->offered = given;
	return 0;
}

