/* The plan of a Compose guest: what is taken, and where a wrong one is stopped. */
#include "../src/hs_plan.h"
#include "hs_test.h"

#include <stdlib.h>
#include <string.h>

static hs_plan g_plan;
static hs_plan_error g_err;
static char *g_text;

static int parse_n(const char *text, size_t n)
{
	free(g_text);
	g_text = malloc(n + 1);
	if (g_text == NULL)
		abort();
	memcpy(g_text, text, n);
	g_text[n] = '\0';
	g_err.stage = "none";
	g_err.line = 0;
	return hs_plan_parse(g_text, n, &g_plan, &g_err);
}

static int parse(const char *text)
{
	return parse_n(text, strlen(text));
}

/* Refused at that stage and line. */
static int stops(const char *text, const char *stage, unsigned line)
{
	if (parse(text) == 0) {
		fprintf(stderr, "  taken, wanted %s %u\n", stage, line);
		return 0;
	}
	if (strcmp(g_err.stage, stage) == 0 && g_err.line == line)
		return 1;
	fprintf(stderr, "  got %s %u, wanted %s %u\n", g_err.stage, g_err.line, stage, line);
	return 0;
}

#define HEAD "hs-plan 1\nnetwork 0 front\nnetwork 1 back\n"
#define DB "service 0 db service\nimage 0\narg /db\nnet 1\nhealth 1000 3 0\nharg /ok\n"
#define TEST "service 1 check test\nimage 0\narg /t\n"

static void whole(void)
{
	const hs_service *s;

	CHECK(parse("hs-plan 1\nnetwork 0 front%20net\nnetwork 1 back\n"
		    "service 0 db service\nimage 2\narg /bin/sh\narg -c\narg echo%20%22hi%22%0a100%25\nenv A=b%3dc\nenv EMPTY=\ncwd /var/lib\n"
		    "user 70 71\ngroups 1,2,3\nhostname db-host\nnet 1 data,store.local\nnet 0\nhost api 192.0.2.7\nhost six 2001:db8::1\nvolume v1 /data rw\nvolume v2 /ro ro\n"
		    "bind 4 /conf ro\nfile 5 /run/secrets/x 0400 70 71\ntmpfs /scratch 4096 0700 ro\ntmpfs /s2 - - rw\nreadonly\ninit\nmemory 67108864\nhealth 2500 7 1000\nharg /ok\nharg x\n"
		    "service 1 web service\nimage 0\narg /w\nvolume v1 /shared ro\nafter 0 healthy\n"
		    "service 2 check test\nimage 0\narg /t\narg \nafter 0 started\nafter 1 completed\nend\n") == 0);
	CHECK(g_plan.nnetworks == 2 && strcmp(g_plan.networks[0], "front net") == 0);
	CHECK(g_plan.nservices == 3 && g_plan.test == 2 && g_plan.services[2].is_test);
	s = &g_plan.services[0];
	CHECK(s->image == 2 && s->argc == 3 && strcmp(s->argv[2], "echo \"hi\"\n100%") == 0 && s->argv[3] == NULL);
	CHECK(s->envc == 2 && strcmp(s->env[0], "A=b=c") == 0 && strcmp(s->env[1], "EMPTY=") == 0 && s->env[2] == NULL);
	CHECK(strcmp(s->cwd, "/var/lib") == 0 && s->uid == 70 && s->gid == 71 && s->ngroups == 3 && s->groups[2] == 3);
	CHECK(strcmp(s->hostname, "db-host") == 0 && s->nnets == 2 && s->nets[0].network == 1 && s->nets[1].aliases == NULL);
	CHECK(strcmp(s->nets[0].aliases, "data,store.local") == 0);
	CHECK(s->nmounts == 6 && s->mounts[1].readonly && s->mounts[2].kind == HS_MOUNT_BIND && s->mounts[2].source == 4);
	CHECK(s->mounts[3].kind == HS_MOUNT_FILE && s->mounts[3].mode == 0400 && s->mounts[3].uid == 70 && s->mounts[3].gid == 71 && s->mounts[3].readonly);
	CHECK(s->mounts[4].kind == HS_MOUNT_TMPFS && strcmp(s->mounts[4].path, "/scratch") == 0 && s->mounts[4].size == 4096 &&
	      s->mounts[4].mode == 0700 && s->mounts[4].readonly && !s->mounts[5].readonly && s->memory == 67108864 && s->mounts[5].size == 0 && s->mounts[5].mode == 01777);
	CHECK(s->nhosts == 2 && strcmp(s->hosts[0].name, "api") == 0 && strcmp(s->hosts[1].address, "2001:db8::1") == 0);
	CHECK(s->readonly && s->init && s->has_health && s->health_timeout_ms == 2500 && s->health_retries == 7 && s->health_start_ms == 1000);
	CHECK(s->hargc == 2 && strcmp(s->hargv[1], "x") == 0 && s->hargv[2] == NULL);
	s = &g_plan.services[1];
	CHECK(s->nmounts == 1 && s->mounts[0].source == g_plan.services[0].mounts[0].source && g_plan.nvolumes == 2);
	CHECK(s->env != NULL && s->env[0] == NULL && strcmp(s->cwd, "/") == 0 && strcmp(s->hostname, "web") == 0 && s->uid == 0);
	CHECK(s->after[0] == HS_AFTER_HEALTHY);
	s = &g_plan.services[2];
	CHECK(s->argc == 2 && s->argv[1][0] == '\0' && s->after[1] == HS_AFTER_COMPLETED);
}

static void shape(void)
{
	CHECK(parse(HEAD DB TEST "end\n") == 0);
	CHECK(stops("", "plan-end", 0));
	CHECK(stops("hs-plan 2\nend\n", "plan-version", 1));
	CHECK(stops("hs-plan 1 \nend\n", "plan-version", 1));
	CHECK(stops(HEAD DB TEST, "plan-end", 12));
	CHECK(stops(HEAD DB TEST "end", "plan-end", 12));
	CHECK(stops(HEAD DB TEST "end\nend\n", "plan-end", 14));
	CHECK(stops(HEAD DB TEST "end\n\n", "plan-end", 14));
	CHECK(stops(HEAD "\n" DB TEST "end\n", "plan-key", 4));
	CHECK(stops(HEAD DB TEST "colour red\nend\n", "plan-key", 13));
	CHECK(stops(HEAD "image 0\n" DB TEST "end\n", "plan-order", 4));
	CHECK(stops(HEAD DB "network 2 late\n" TEST "end\n", "plan-order", 10));
	CHECK(stops("hs-plan 1\nnetwork 1 a\nend\n", "plan-order", 2));
	CHECK(stops("hs-plan 1\nservice 1 a test\nend\n", "plan-order", 2));
	CHECK(stops(HEAD "service 0 a test\narg /x\nimage 0\nend\n", "plan-order", 6));
	CHECK(stops(HEAD "service 0 a test\nimage 0\nimage 0\nend\n", "plan-order", 6));
	CHECK(stops(HEAD "service 0 a test\nimage 0\narg /x\nharg /x\nend\n", "plan-order", 7));
	CHECK(stops(HEAD "service 0 a test\nimage 0\narg /x\ttab\nend\n", "plan-byte", 6));
	CHECK(parse_n("hs-plan 1\nend\0\n", 15) != 0 && strcmp(g_err.stage, "plan-byte") == 0 && g_err.line == 2);
}

static void values(void)
{
#define T HEAD "service 0 a test\nimage 0\narg /x\n"
	CHECK(parse(T "end\n") == 0);
	CHECK(stops(T "env A=%\nend\n", "plan-word", 7));
	CHECK(stops(T "env A=%0\nend\n", "plan-word", 7));
	CHECK(stops(T "env A=%00\nend\n", "plan-word", 7));
	CHECK(stops(T "env A=\"\nend\n", "plan-word", 7));
	CHECK(stops(T "env A\nend\n", "plan-value", 7));
	CHECK(stops(T "env =b\nend\n", "plan-value", 7));
	CHECK(stops(T "env\nend\n", "plan-value", 7));
	CHECK(stops(T "env A=1 B=2\nend\n", "plan-value", 7));
	CHECK(stops(T "cwd x\nend\n", "plan-value", 7));
	CHECK(stops(T "cwd /a/../b\nend\n", "plan-value", 7));
	CHECK(stops(T "cwd /a/%2e%2e\nend\n", "plan-value", 7));
	CHECK(parse(T "cwd /a/..b/...\nend\n") == 0);
	CHECK(stops(T "user 0\nend\n", "plan-value", 7));
	CHECK(stops(T "user -1 0\nend\n", "plan-value", 7));
	CHECK(stops(T "user 00 0\nend\n", "plan-value", 7));
	CHECK(stops(T "user 2147483648 0\nend\n", "plan-value", 7));
	CHECK(stops(T "groups 1,,2\nend\n", "plan-value", 7));
	CHECK(stops(T "hostname a%20b\nend\n", "plan-value", 7));
	CHECK(stops(T "hostname a%0ab\nend\n", "plan-value", 7));
	CHECK(stops(T "net 2\nend\n", "plan-value", 7));
	CHECK(stops(T "net 0 a,,b\nend\n", "plan-value", 7));
	CHECK(stops(T "net 0 a%20b\nend\n", "plan-value", 7));
	CHECK(stops(T "net 0\nnet 0\nend\n", "plan-value", 8));
	CHECK(stops(T "volume v /d wr\nend\n", "plan-value", 7));
	CHECK(stops(T "volume v / rw\nend\n", "plan-value", 7));
	CHECK(stops(T "bind x /d rw\nend\n", "plan-value", 7));
	CHECK(stops(T "file 0 /d 9 0 0\nend\n", "plan-value", 7));
	CHECK(stops(T "file 0 /d 04444 0 0\nend\n", "plan-value", 7));
	CHECK(stops(T "file 0 /d 0444\nend\n", "plan-value", 7));
	CHECK(stops(T "file 0 /d 0444 -1 0\nend\n", "plan-value", 7));
	{ /* one way to write a path */
		static const char *const PATHS[] = {"/", "//", "//a", "/a/", "/a//b", "/.", "/./a", "/a/.", "/..", "/a/../b", "a"};
		size_t i;

		for (i = 0; i < sizeof(PATHS) / sizeof(PATHS[0]); i++) {
			char t[256];

			(void)snprintf(t, sizeof(t), T "tmpfs %s - - rw\nend\n", PATHS[i]);
			CHECK(stops(t, "plan-value", 7));
			(void)snprintf(t, sizeof(t), T "cwd %s\nend\n", PATHS[i]);
			CHECK(i == 0 || stops(t, "plan-value", 7));
		}
	}
	CHECK(stops("hs-plan 1\nnetwork 0 a%0ab\n", "plan-value", 2));
	CHECK(stops(T "memory 0\nend\n", "plan-value", 7));
	CHECK(stops(T "memory 64m\nend\n", "plan-value", 7));
	CHECK(stops(T "tmpfs /d - -\nend\n", "plan-value", 7));
	CHECK(stops(T "tmpfs /d - - x\nend\n", "plan-value", 7));
	CHECK(stops(T "tmpfs /d\nend\n", "plan-value", 7));
	CHECK(stops(T "tmpfs /d 0 - rw\nend\n", "plan-value", 7));
	CHECK(stops(T "tmpfs /d 64m - rw\nend\n", "plan-value", 7));
	CHECK(stops(T "tmpfs /d - 8 rw\nend\n", "plan-value", 7));
	CHECK(stops(T "host a host-gateway\nend\n", "plan-value", 7));
	CHECK(stops(T "host a%20b 192.0.2.1\nend\n", "plan-value", 7));
	CHECK(stops(T "host a 192.0.2.1%0a\nend\n", "plan-value", 7));
	CHECK(stops(T "tmpfs d - - rw\nend\n", "plan-value", 7));
	CHECK(stops(T "health 0 1 0\nharg /x\nend\n", "plan-value", 7));
	CHECK(stops(T "health 1 0 0\nharg /x\nend\n", "plan-value", 7));
	CHECK(stops(T "after 0 done\nend\n", "plan-value", 7));
	CHECK(stops(HEAD "service 0 a%20b test\nend\n", "plan-value", 4));
	CHECK(stops(HEAD "service 0 a tester\nend\n", "plan-value", 4));
	CHECK(stops(HEAD "service 0 a test\nimage 0\narg \nend\n", "plan-value", 6));
#undef T
}

static void whole_checks(void)
{
	CHECK(stops("hs-plan 1\nend\n", "plan-service", 2));
	CHECK(stops(HEAD DB "end\n", "plan-service", 10));
	CHECK(stops(HEAD "service 0 a test\narg /x\nend\n", "plan-service", 4));
	CHECK(stops(HEAD "service 0 a test\nimage 0\nend\n", "plan-service", 4));
	CHECK(stops(HEAD "service 0 a test\nimage 0\narg /x\nhealth 1 1 0\nend\n", "plan-service", 4));
	CHECK(stops(HEAD DB "service 1 db test\nimage 0\narg /t\nend\n", "plan-value", 10));
	CHECK(stops(HEAD DB TEST "service 2 c test\nimage 0\narg /t\nend\n", "plan-value", 13));
	/* who may be waited for */
	CHECK(stops(HEAD DB TEST "after 1 started\nend\n", "plan-service", 10));
	CHECK(stops(HEAD DB TEST "after 7 started\nend\n", "plan-service", 10));
	CHECK(stops(HEAD "service 0 a service\nimage 0\narg /x\nafter 1 started\n" TEST "end\n", "plan-service", 4)); /* the test */
	CHECK(stops(HEAD "service 0 a service\nimage 0\narg /x\n" TEST "after 0 healthy\nend\n", "plan-service", 7)); /* no check */
	CHECK(stops(HEAD "service 0 a service\nimage 0\narg /x\nafter 2 started\n" TEST
			 "service 2 b service\nimage 0\narg /x\nafter 0 started\nend\n", "plan-service", 4)); /* a circle */
	CHECK(parse(HEAD "service 0 a service\nimage 0\narg /x\nafter 2 started\n" TEST
			 "service 2 b service\nimage 0\narg /x\nend\n") == 0); /* a later one may be waited for */
}

static char *many(const char *line, int n)
{
	static const char TOP[] = HEAD "service 0 a test\nimage 0\narg /x\n";
	size_t len = strlen(line);
	char *text = malloc(sizeof(TOP) + len * (size_t)n + 8);
	char *o = text;
	int i;

	if (text == NULL)
		abort();
	memcpy(o, TOP, sizeof(TOP) - 1);
	o += sizeof(TOP) - 1;
	for (i = 0; i < n; i++, o += len)
		memcpy(o, line, len);
	memcpy(o, "end\n", 5);
	return text;
}

static void limits(void)
{
	char big[4096];
	char *t = many("env A=1\n", HS_PLAN_WORDS - 1);
	size_t o;
	int i;

	CHECK(parse(t) == 0);
	free(t);
	t = many("env A=1\n", HS_PLAN_WORDS);
	CHECK(stops(t, "plan-limit", 6 + HS_PLAN_WORDS));
	free(t);
	t = many("tmpfs /a - - rw\n", HS_PLAN_MOUNTS);
	CHECK(parse(t) == 0);
	free(t);
	t = many("tmpfs /a - - rw\n", HS_PLAN_MOUNTS + 1);
	CHECK(stops(t, "plan-limit", 7 + HS_PLAN_MOUNTS));
	free(t);
	t = many("host a 192.0.2.1\n", HS_PLAN_HOSTS + 1);
	CHECK(stops(t, "plan-limit", 7 + HS_PLAN_HOSTS));
	free(t);
	/* a word of exactly the limit, and one byte more; encoded bytes count as one */
	for (i = 0; i < 2; i++) {
		size_t n = HS_PLAN_WORD_MAX - 2 + (size_t)i;
		char *line = malloc(n + 16);

		if (line == NULL)
			abort();
		memcpy(line, "env A=", 6);
		memset(line + 6, 'x', n - 1);
		memcpy(line + 6 + n - 1, "%20\n", 5);
		t = many(line, 1);
		CHECK(i == 0 ? parse(t) == 0 : stops(t, "plan-limit", 7));
		free(t);
		free(line);
	}
	t = malloc(HS_PLAN_TEXT_MAX + 2);
	if (t == NULL)
		abort();
	memset(t, 'x', HS_PLAN_TEXT_MAX + 1);
	CHECK(parse_n(t, HS_PLAN_TEXT_MAX + 1) != 0 && strcmp(g_err.stage, "plan-limit") == 0 && g_err.line == 0);
	free(t);
	o = (size_t)snprintf(big, sizeof(big), "hs-plan 1\n");
	for (i = 0; i < 17; i++)
		o += (size_t)snprintf(big + o, sizeof(big) - o, "network %d n%d\n", i, i);
	(void)snprintf(big + o, sizeof(big) - o, "end\n");
	CHECK(stops(big, "plan-limit", 18));
	o = (size_t)snprintf(big, sizeof(big), "hs-plan 1\n");
	for (i = 0; i < 33; i++)
		o += (size_t)snprintf(big + o, sizeof(big) - o, "service %d s%d %s\nimage 0\narg /x\n", i, i, i == 0 ? "test" : "service");
	(void)snprintf(big + o, sizeof(big) - o, "end\n");
	CHECK(stops(big, "plan-limit", 2 + 32 * 3));
}

int main(void)
{
	whole();
	shape();
	values();
	whole_checks();
	limits();
	free(g_text);
	TEST_DONE("plan");
}
