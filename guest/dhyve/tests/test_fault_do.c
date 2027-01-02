/* What a new seed does to the faults of a trial that goes on (hs_fault_do.c), with stand-ins for the supervisor and for what the
 * machine was given. Only faults of a clock and partitions: they need nothing but a hand. */
#include "../src/hs_fault_do.h"
#include "../src/hs_faults.h"
#include "../src/hs_ready_run.h"
#include "hs_test.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define MS 1000000ll

static char g_field[HS_FAULTS_FIELD + 1];
static char g_next[HS_FAULTS_FIELD + 1]; /* not empty: the machine is saved in the middle of the next read, and given this */
static uint64_t g_number;
static int g_reads;
static long long g_now;
static char g_said[1024];
static char g_failed[64];
static char g_split[64];

int hs_fw_wide(const char *name, unsigned width, char *out)
{
	CHECK(strcmp(name, "opt/hs/faults") == 0 && width == HS_FAULTS_FIELD);
	memcpy(out, g_field, sizeof(g_field));
	g_reads++;
	if (g_next[0] != '\0') {
		memcpy(out + 60, g_next + 60, sizeof(g_next) - 60);
		memcpy(g_field, g_next, sizeof(g_field));
		g_next[0] = '\0';
		g_number++;
	}
	return 0;
}

static long long now(void)
{
	return g_now;
}

static void event(const char *kind, const char *target, const char *detail)
{
	size_t n = strlen(g_said);

	(void)snprintf(g_said + n, sizeof(g_said) - n, "%s %s %s;", kind, target, detail);
}

static int set_clock(int step_ms)
{
	(void)step_ms;
	return 0;
}

static int may_clock(int step_ms)
{
	return step_ms != -3600000;
}

static int split(uint32_t first, uint32_t second)
{
	(void)snprintf(g_split, sizeof(g_split), "%u %u", (unsigned)first, (unsigned)second);
	return 0;
}

static uint64_t given(void)
{
	return g_number;
}

static int settled(void)
{
	return 1;
}

static int fail(const char *stage, int number)
{
	(void)snprintf(g_failed, sizeof(g_failed), "%s %d", stage, number);
	return 7;
}

/* What is in the field now comes after a save in the middle of the next read; until then it is what was there before. */
static void only_after_a_save(const char *before)
{
	memcpy(g_next, g_field, sizeof(g_next));
	memcpy(g_field, before, sizeof(g_field));
}

static const hs_fault_hands HANDS = {.now = now, .event = event, .clock = set_clock, .may_clock = may_clock, .split = split, .given = given, .settled = settled, .fail = fail};

/* body: the lines after the first two. */
static void give(const char *run, const char *body)
{
	int n;

	memset(g_field, ' ', HS_FAULTS_FIELD);
	n = snprintf(g_field, sizeof(g_field), "hs-faults 1\nrun 100000000 %s\n%s", run, body);
	g_field[n] = ' ';
}

/* Everything that is done at this moment. */
static const char *at(long long ms)
{
	int did = 1;
	int rc = 0;

	g_said[0] = '\0';
	g_now = ms * MS;
	while (did && rc == 0)
		rc = hs_fault_do_next(&did);
	return g_said;
}

#define OLD "fault 1 clock - - 10000000 20000000 100 0\nfault 2 clock - - 50000000 10000000 200 0\nend 2\n"
#define NEW "fault 1 clock - - 12000000 1000000 300 0\nfault 2 clock - - 25000000 1000000 400 0\nfault 3 clock - - 70000000 10000000 500 0\nend 3\n"

static void test_saved_in_the_read(void)
{
	static hs_plan plan;
	static char old[HS_FAULTS_FIELD + 1];

	/* at the start: all of the new seed's, which the first look then takes before the window */
	give("asked", OLD);
	memcpy(old, g_field, sizeof(old));
	give("asked", NEW);
	only_after_a_save(old);
	g_number = 0;
	g_reads = 0;
	g_failed[0] = '\0';
	CHECK(hs_fault_do_read(&plan, &HANDS) == 0 && g_failed[0] == '\0');
	CHECK(g_reads == 2 && g_number == 1);
	CHECK(hs_fault_do_renew("5", 1) == 0 && strcmp(at(300), "branch - seed:5,at:-;") == 0);

	/* when a seed is taken: that one is not, and the next look brings the seed that the machine is given now */
	give("asked", OLD);
	only_after_a_save(g_field);
	CHECK(hs_fault_do_renew("6", 1) == 0 && g_failed[0] == '\0' && strcmp(at(301), "") == 0);
	CHECK(hs_fault_do_renew("7", 2) == 0 && strcmp(at(302), "branch - seed:7,at:-;") == 0);

	/* saved after the look and before the read */
	g_number = 3;
	CHECK(hs_fault_do_renew("8", 2) == 0 && strcmp(at(303), "") == 0);
	g_number = 0;
}

/* The groups of a partition go to the supervisor, and none when it is over. A service that is not in the plan stops the run. */
static void test_partition(void)
{
	static hs_plan plan;

	plan.nservices = 3;
	give("test", "fault 1 clock - - 5000000 20000000 100 0\nfault 2 partition 5 2 10000000 20000000 0 0\nend 2\n");
	CHECK(hs_fault_do_read(&plan, &HANDS) == 0);
	g_now = 0;
	hs_fault_do_go();
	CHECK(strcmp(at(10), "clock - on:1;partition - on:2;") == 0 && strcmp(g_split, "5 2") == 0);
	CHECK(strcmp(at(30), "clock - off:1;partition - off:2;") == 0 && strcmp(g_split, "0 0") == 0);
	plan.nservices = 2;
	CHECK(hs_fault_do_read(&plan, &HANDS) == 7 && strcmp(g_failed, "faults-target 2") == 0);
}

int main(void)
{
	static hs_plan plan;
	char path[] = "/tmp/hs-mark-XXXXXX";
	int fd = mkstemp(path);

	/* without the mark a new seed changes nothing and says nothing */
	give("test", OLD);
	CHECK(hs_fault_do_renew("77", 0) == 0);
	hs_fault_do_leave();
	CHECK(g_said[0] == '\0');

	CHECK(fd >= 0 && write(fd, "schedule\n", 9) == 9 && close(fd) == 0);
	CHECK(hs_fault_do_marked(path) == 0 && unlink(path) == 0);

	/* what has begun stays until its end; the new seed's that are past or clash with it do not come; the others are numbered on */
	CHECK(hs_fault_do_read(&plan, &HANDS) == 0);
	g_now = 0;
	hs_fault_do_go();
	CHECK(strcmp(at(5), "") == 0);
	give("test", NEW);
	CHECK(hs_fault_do_renew("77", 0) == 0);
	/* what was due by then is done first */
	CHECK(strcmp(at(11), "clock - on:1;branch - seed:77,at:11000000;") == 0);
	CHECK(strcmp(at(11), "") == 0);
	CHECK(strcmp(at(30), "clock - off:1;") == 0);
	CHECK(strcmp(at(70), "clock - on:4;") == 0);

	/* the test ended before the next one was taken */
	CHECK(hs_fault_do_renew("18446744073709551615", 0) == 0);
	g_said[0] = '\0';
	hs_fault_do_leave();
	CHECK(strcmp(g_said, "branch - seed:18446744073709551615,at:end;") == 0);
	g_said[0] = '\0';
	hs_fault_do_leave();
	CHECK(g_said[0] == '\0');
	CHECK(strcmp(at(100), "clock - off:4;over - -;") == 0);

	/* before the window everything is the new seed's */
	give("asked", OLD);
	CHECK(hs_fault_do_read(&plan, &HANDS) == 0);
	give("asked", NEW);
	CHECK(hs_fault_do_renew("5", 0) == 0 && strcmp(at(200), "branch - seed:5,at:-;") == 0);

	test_saved_in_the_read();
	test_partition();
	give("asked", OLD);
	CHECK(hs_fault_do_read(&plan, &HANDS) == 0);

	/* what cannot be used stops the run */
	give("test", NEW);
	CHECK(hs_fault_do_renew("6", 0) == 0);
	(void)at(201);
	CHECK(strcmp(g_failed, "faults-next 0") == 0);
	give("asked", "fault 1 clock - - 12000000 1000000 -3600000 0\nend 1\n");
	CHECK(hs_fault_do_renew("7", 0) == 7 && strcmp(g_failed, "faults-clock 1") == 0);
	give("asked", "nothing\n");
	CHECK(hs_fault_do_renew("7", 0) == 7 && strcmp(g_failed, "faults-text 3") == 0);
	TEST_DONE("fault_do");
}
