/* The supervisor's decisions: names, order, health, shares of the output, memory kills, the agenda. */
#include "../src/hs_compose.h"
#include "hs_test.h"

#include <stdlib.h>
#include <string.h>

static hs_plan g_plan;

static void load(const char *text)
{
	static char buf[8192];
	hs_plan_error e;

	(void)snprintf(buf, sizeof(buf), "%s", text);
	if (hs_plan_parse(buf, strlen(buf), &g_plan, &e) != 0) {
		fprintf(stderr, "the test's own plan is wrong: %s %u\n", e.stage, e.line);
		exit(1);
	}
}

static const char SHOP[] =
	"hs-plan 1\nnetwork 0 front\nnetwork 1 back\n"
	"service 0 db service\nimage 0\narg /x\nnet 1 db,store,data\nhealth 1000 2 5000\nharg /ok\n"
	"service 1 migrate service\nimage 0\narg /x\nnet 1\nafter 0 healthy\n"
	"service 2 web service\nimage 0\narg /x\nhostname www\nnet 0 site\nnet 1\nafter 0 healthy\nafter 1 completed\n"
	"service 3 check test\nimage 0\narg /x\nnet 0\nafter 2 started\n"
	"service 4 alone service\nimage 0\narg /x\nhost api 192.0.2.7\nend\n";

static char *hosts(int n)
{
	static char buf[4096];
	FILE *f = tmpfile();
	size_t got;

	if (f == NULL)
		abort();
	hs_hosts_write(f, &g_plan, n);
	rewind(f);
	got = fread(buf, 1, sizeof(buf) - 1, f);
	buf[got] = '\0';
	fclose(f);
	return buf;
}

#define LOCAL "127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n"

static void names(void)
{
	load(SHOP);
	CHECK(strcmp(hosts(0), LOCAL "10.77.1.2\tdb store data\n10.77.1.3\tmigrate\n10.77.1.4\tweb\n") == 0);
	CHECK(strcmp(hosts(2), LOCAL "10.77.0.4\tweb www site\n10.77.0.5\tcheck\n10.77.1.2\tdb store data\n10.77.1.3\tmigrate\n10.77.1.4\tweb\n") == 0);
	CHECK(strcmp(hosts(3), LOCAL "10.77.0.4\tweb site\n10.77.0.5\tcheck\n") == 0); /* nothing of the back network */
	CHECK(strcmp(hosts(4), LOCAL "192.0.2.7\tapi\n") == 0);
}

static void order(void)
{
	hs_state st[HS_PLAN_SERVICES] = {HS_WAITING};

	load(SHOP);
	CHECK(hs_is_job(&g_plan, 1) && !hs_is_job(&g_plan, 0) && !hs_is_job(&g_plan, 2));
	CHECK(hs_may_start(&g_plan, st, 0) && !hs_may_start(&g_plan, st, 1) && !hs_may_start(&g_plan, st, 2) && hs_may_start(&g_plan, st, 4));
	st[0] = HS_RUNNING;
	CHECK(!hs_may_start(&g_plan, st, 1));
	st[0] = HS_HEALTHY;
	CHECK(hs_may_start(&g_plan, st, 1) && !hs_may_start(&g_plan, st, 2));
	st[1] = HS_RUNNING;
	CHECK(!hs_may_start(&g_plan, st, 2));
	st[1] = HS_DONE;
	CHECK(hs_may_start(&g_plan, st, 2) && !hs_may_start(&g_plan, st, 3));
	st[2] = HS_RUNNING;
	CHECK(hs_may_start(&g_plan, st, 3) && !hs_all_up(&g_plan, st)); /* `alone` is not up yet */
	st[4] = HS_RUNNING;
	CHECK(hs_all_up(&g_plan, st));
	st[1] = HS_RUNNING; /* a job that has not ended keeps the save waiting */
	CHECK(!hs_all_up(&g_plan, st));
	st[1] = HS_DONE;
	st[0] = HS_RUNNING;
	CHECK(!hs_all_up(&g_plan, st));
}

static void health(void)
{
	const hs_service *s;
	unsigned failures = 0;

	load(SHOP);
	s = &g_plan.services[0]; /* 2 retries, 5000 ms of start period */
	CHECK(hs_health_result(s, &failures, 100, 1) == 0 && hs_health_result(s, &failures, 4999, 1) == 0 && failures == 0);
	CHECK(hs_health_result(s, &failures, 5000, 1) == 0 && failures == 1);
	CHECK(hs_health_result(s, &failures, 6000, 0) == 1 && failures == 0);
	CHECK(hs_health_result(s, &failures, 7000, 9) == 0 && hs_health_result(s, &failures, 8000, 9) == -1);
	failures = 0;
	CHECK(hs_health_result(s, &failures, 10, 0) == 1); /* a pass counts at any time */
}

static void shares(void)
{
	hs_share sh;
	size_t n = 0;

	hs_share_init(&sh, 5, 3);
	while (hs_share_take(&sh, 0, 1000))
		n += 1000;
	CHECK(n >= HS_SHARE_TOTAL / 4 && n <= HS_SHARE_TOTAL / 4 + HS_SHARE_TOTAL / 16 && sh.cut[0]);
	CHECK(!hs_share_take(&sh, 0, 1)); /* cut is cut: nothing after the hole */
	n = 0;
	while (hs_share_take(&sh, 3, 1000))
		n += 1000;
	CHECK(n >= HS_SHARE_TOTAL / 2 - 1000); /* the test still has its half */
	CHECK(hs_share_take(&sh, 1, 20000) && hs_share_take(&sh, 2, 20000) && !sh.cut[1]); /* and the others their part */
	hs_share_init(&sh, 1, 0);
	CHECK(hs_share_take(&sh, 0, HS_SHARE_TOTAL) && !hs_share_take(&sh, 0, 1));
	hs_share_init(&sh, 32, 31);
	for (n = 0; n < 32; n++)
		CHECK(hs_share_take(&sh, (int)n, 4000));
}

static void memory(void)
{
	hs_memory a;

	CHECK(hs_memory_parse("low 0\nhigh 0\nmax 4\noom 1\noom_kill 2\noom_group_kill 0\n", &a) == 0 && a.limit == 1 && a.kills == 2);
	CHECK(hs_memory_parse("low 0\noom_kill 2\n", &a) != 0 && hs_memory_parse("", &a) != 0);
	CHECK(hs_memory_files("anon 10\nfile 104857600\nkernel 5\nfile_mapped 7\n") == 104857600 && hs_memory_files("file 0\n") == 0);
	CHECK(hs_memory_files("anon 10\nfile_mapped 7\n") == -1 && hs_memory_files("") == -1);
	{
		const long long S = 1000000000LL;
		hs_memory_watch w;
		long long own;
		long long guests;

#define LOOK(l, k, at) (a.limit = (l), a.kills = (k), hs_memory_look(&w, &a, (at), &own, &guests))
		memset(&w, 0, sizeof(w));
		LOOK(0, 0, 5 * S);
		CHECK(own == 0 && guests == 0);
		LOOK(0, 1, 6 * S);
		CHECK(own == 0 && guests == 1);
		LOOK(2, 3, 7 * S); /* both counts at once */
		CHECK(own == 2 && guests == 0);
		LOOK(3, 5, 8 * S); /* one for its limit, one that the guest took, in the same look */
		CHECK(own == 1 && guests == 1);
		LOOK(4, 5, 9 * S); /* the look fell between the two */
		CHECK(own == 0 && guests == 0);
		LOOK(4, 6, 9 * S + S / 10);
		CHECK(own == 1 && guests == 0);
		LOOK(4, 7, 9 * S + S / 5); /* a moment later, but that limit has had its kill */
		CHECK(own == 0 && guests == 1);
		LOOK(5, 7, 10 * S); /* met, and nothing was killed for it; much later the guest is short */
		LOOK(5, 8, 20 * S);
		CHECK(own == 0 && guests == 1);
#undef LOOK
		CHECK(hs_kmsg_guest_kill("3,812,9000,-;Out of memory: Killed process 71 (eat) total-vm:1kB\n"));
		CHECK(!hs_kmsg_guest_kill("3,812,9000,-;Memory cgroup out of memory: Killed process 71 (Out of memory) total-vm:1kB\n"));
		CHECK(!hs_kmsg_guest_kill("6,812,9000,-;Out of memory[71]: segfault at 0 ip 0 sp 0 error 6\n")); /* a process of that name */
		CHECK(!hs_kmsg_guest_kill("6,812,9000,-;Out of memory: [71]: segfault at 0 ip 0 sp 0 error 6\n"));
		CHECK(!hs_kmsg_guest_kill("12,812,9000,-;Out of memory: Killed process 71\n")); /* a program wrote it */
		CHECK(hs_kmsg_killed("3,812,9000,-;Out of memory: Killed process 71 (eat) total-vm:1kB\n") == 71);
		CHECK(hs_kmsg_killed("3,1,2,-;Memory cgroup out of memory: Killed process 72 (x: Killed process 9 ) total-vm:1kB\n") == 72);
		CHECK(hs_kmsg_killed("12,1,2,-;Memory cgroup out of memory: Killed process 72 (x)\n") == 0); /* a program wrote it */
		CHECK(hs_kmsg_killed("6,1,2,-;x: Killed process 72 (x)\n") == 0 && hs_kmsg_killed("6,1,2,-;Out of memory\n") == 0 && hs_kmsg_killed("") == 0);
		CHECK(hs_second_pid("Name:\tx\nPid:\t71\nNSpid:\t71\t2\nNSpgid:\t71\t2\n") == 2);
		CHECK(hs_second_pid("Name:\tx NSpid:\t9\t9\nNSpid:\t71\nNSpgid:\t71\t2\n") != 9 && hs_second_pid("") == 0);
		CHECK(hs_second_pid("Pid:\t71\nNSpid:\t71\nNSpgid:\t2\n") == 0);
		{
#define STAT(name, flags) "71 (" name ") S 1 71 71 0 -1 " flags " 100 0 0 0"
			const char *quiet = "Name:\tx\nSigPnd:\t0000000000000000\nShdPnd:\t0000000000000100\n";

			CHECK(!hs_thread_is_leaving(STAT("eat", "4194560"), quiet));
			CHECK(hs_thread_is_leaving(STAT("eat", "4194564"), quiet));
			CHECK(!hs_thread_is_leaving(STAT("a) S 1 1 1 0 -1 4 (b", "4194560"), quiet)); /* a name chosen to look like it */
			CHECK(hs_thread_is_leaving(STAT("eat", "4194560"), "Name:\tx\nSigPnd:\t0000000000000100\n"));
			CHECK(!hs_thread_is_leaving(STAT("eat", "4194560"), "Name:\tx\nSigPnd:\t0000000000004000\n")); /* SIGTERM */
			CHECK(!hs_thread_is_leaving("", "") && !hs_thread_is_leaving("71 (x", "x"));
#undef STAT
		}
		CHECK(!hs_kmsg_guest_kill("Out of memory") && !hs_kmsg_guest_kill("") && !hs_kmsg_guest_kill("3,1"));
	}
}

static void kernel(void)
{
	CHECK(hs_kernel_number("6.17.0-42-generic") == 6017 && hs_kernel_number("6.7.0") == 6007 && hs_kernel_number("7.0") == 7000);
	CHECK(hs_kernel_number("6.6.99") < 6007 && hs_kernel_number("5.15.0") < 6007 && hs_kernel_number("10.1") > 6007);
	CHECK(hs_kernel_number("") == 0 && hs_kernel_number("six") == 0 && hs_kernel_number("6") == 0 && hs_kernel_number("6.-1") == 0);
}

static void agenda(void)
{
	hs_agenda a;
	hs_item it;
	int i;

	memset(&a, 0, sizeof(a));
	CHECK(hs_agenda_next(&a) == -1 && !hs_agenda_take(&a, 100, &it));
	CHECK(hs_agenda_add(&a, 50, 1, 7) == 0 && hs_agenda_add(&a, 20, 2, 8) == 0 && hs_agenda_add(&a, 50, 1, 6) == 0 &&
	      hs_agenda_add(&a, 50, 3, 5) == 0);
	CHECK(hs_agenda_next(&a) == 20 && !hs_agenda_take(&a, 19, &it));
	CHECK(hs_agenda_take(&a, 60, &it) && it.arg == 8);
	CHECK(hs_agenda_take(&a, 60, &it) && it.arg == 7);
	hs_agenda_drop(&a, 1, 5); /* another kind has that number */
	CHECK(hs_agenda_take(&a, 60, &it) && it.arg == 6);
	hs_agenda_drop(&a, 3, -1);
	CHECK(hs_agenda_next(&a) == -1);
	for (i = 0; i < HS_AGENDA_MAX; i++)
		CHECK(hs_agenda_add(&a, i, 1, i) == 0);
	CHECK(hs_agenda_add(&a, 1, 1, 1) == -1);
}

int main(void)
{
	names();
	order();
	health();
	shares();
	memory();
	kernel();
	agenda();
	TEST_DONE("compose");
}
