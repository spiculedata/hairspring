#include "../src/hs_branch.h"
#include "hs_test.h"

#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

/* ---- a stand-in fw_cfg device with two files ---- */
static char g_seed[21];
static unsigned char g_dir[4 + 2 * 64];
static const unsigned char *g_from;
static size_t g_len;
static int g_selects;
static int g_dir_reads;
static long long g_now;
static int g_iopl;
static char g_said[256];

void say(const char *line)
{
	strncat(g_said, line, sizeof(g_said) - strlen(g_said) - 2);
	strcat(g_said, "\n");
}

static int f_iopl(void) { return g_iopl; }
static long long f_time(void) { return g_now; }
static void f_outb(unsigned char v, unsigned short p) { (void)v; (void)p; CHECK(0); }
static long f_vmcall(unsigned long n, unsigned long a) { (void)n; (void)a; CHECK(0); return 0; }

static void f_outw(unsigned short v, unsigned short port)
{
	CHECK(port == 0x510);
	g_selects++;
	g_from = NULL;
	g_len = 0;
	if (v == 0x19) {
		g_from = g_dir;
		g_len = sizeof(g_dir);
		g_dir_reads++;
	} else if (v == 0x21) {
		g_from = (const unsigned char *)g_seed;
		g_len = 20;
	}
}

static unsigned char f_inb(unsigned short port)
{
	CHECK(port == 0x511);
	if (g_len == 0)
		return 0;
	g_len--;
	return *g_from++;
}

static const struct hs_ops OPS = {f_iopl, f_inb, f_outb, f_outw, f_vmcall, f_time};

static void entry(int i, unsigned key, const char *name)
{
	unsigned char *e = g_dir + 4 + 64 * i;

	e[3] = 20;
	e[4] = (unsigned char)(key >> 8);
	e[5] = (unsigned char)key;
	strcpy((char *)e + 8, name);
}

static void wanted_reads_the_file(void)
{
	char path[] = "/tmp/hs-branch-test.XXXXXX";
	int fd = mkstemp(path);
	FILE *f;

	CHECK(fd >= 0);
	(void)close(fd);
	CHECK(hs_branch_wanted("/nonexistent/branch") == 0);
	CHECK(hs_branch_wanted(path) == -1); /* empty */
	f = fopen(path, "w");
	fputs("seed\n", f);
	fclose(f);
	CHECK(hs_branch_wanted(path) == 1);
	f = fopen(path, "w");
	fputs("seed\nmore", f);
	fclose(f);
	CHECK(hs_branch_wanted(path) == -1 && errno == EINVAL);
	(void)unlink(path);
}

int main(void)
{
	hs_branch b;
	char text[HS_BRANCH_SEED_TEXT] = "42";

	g_dir[3] = 2;
	entry(0, 0x20, "opt/hs/seeds"); /* a longer name is another field */
	entry(1, 0x21, "opt/hs/seed");
	strcpy(g_seed, "00000000000000000042");
	wanted_reads_the_file();

	CHECK(hs_branch_start(&b, &OPS, "x") == -1);
	g_iopl = -1;
	CHECK(hs_branch_start(&b, &OPS, "42") == -1);
	g_iopl = 0;
	CHECK(hs_branch_start(&b, &OPS, "00000000000000000042") == 0);
	CHECK(b.seed == 42);

	/* the same seed says nothing, and the directory is walked once */
	CHECK(hs_branch_look(&b, text) == 0);
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 0);
	CHECK(g_dir_reads == 1 && g_selects == 3 && g_said[0] == '\0');

	/* a new seed is not looked for too early, then taken once */
	strcpy(g_seed, "18446744073709551615");
	CHECK(hs_branch_look(&b, text) == 0 && g_selects == 3);
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 1);
	CHECK(b.seed == UINT64_MAX && strcmp(text, "18446744073709551615") == 0);
	CHECK(strcmp(g_said, "HS_BRANCH 18446744073709551615\n") == 0);
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 0);
	CHECK(strcmp(g_said, "HS_BRANCH 18446744073709551615\n") == 0);

	/* and another one after it: a branch of a branch */
	strcpy(g_seed, "00000000000000000000");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 1 && b.seed == 0 && strcmp(text, "0") == 0);

	/* what is not a seed is an error and leaves the seed in use alone */
	strcpy(g_seed, "0000000000000000004x");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == -1 && b.seed == 0 && strcmp(text, "0") == 0);
	g_dir[3] = 1;
	CHECK(hs_branch_start(&b, &OPS, "1") == 0);
	CHECK(hs_branch_look(&b, text) == -1); /* no such field */
	TEST_DONE("branch");
}
