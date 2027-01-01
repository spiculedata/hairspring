#include "../src/hs_branch.h"
#include "hs_test.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

/* ---- a stand-in fw_cfg device with three files ---- */
static char g_seed[21];
static char g_look[21];
static unsigned char g_dir[4 + 3 * 64];
static const unsigned char *g_from;
static size_t g_len;
static int g_selects;
static int g_dir_reads;
static long long g_now;
static int g_iopl;
static char g_said[256];
static unsigned g_moved; /* a machine that was given one more file may have the others under other keys */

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
	if (v == 0x21 && g_moved) {
		g_from = (const unsigned char *)"00000000000000000002";
		g_len = 20;
		return;
	}
	if (v > 0x21)
		v = (unsigned short)(v - g_moved);
	if (v == 0x19) {
		g_from = g_dir;
		g_len = sizeof(g_dir);
		g_dir_reads++;
	} else if (v == 0x21) {
		g_from = (const unsigned char *)g_seed;
		g_len = 20;
	} else if (v == 0x22) {
		g_from = (const unsigned char *)g_look;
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

	g_dir[3] = 3;
	entry(0, 0x20, "opt/hs/looks"); /* a longer name is another field */
	entry(1, 0x21, "opt/hs/seed");
	entry(2, 0x22, "opt/hs/look");
	strcpy(g_seed, "00000000000000000042");
	strcpy(g_look, "00000000000000000000");
	wanted_reads_the_file();

	CHECK(hs_branch_start(&b, &OPS, "x") == -1);
	g_iopl = -1;
	CHECK(hs_branch_start(&b, &OPS, "42") == -1);
	g_iopl = 0;
	CHECK(hs_branch_start(&b, &OPS, "00000000000000000042") == 0);
	CHECK(b.seed == 42 && b.number == 0);

	/* the same number says nothing, and the directory is walked once */
	CHECK(hs_branch_look(&b, text) == 0);
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 0);
	CHECK(g_dir_reads == 1 && g_selects == 3 && g_said[0] == '\0');

	/* another number is not looked for too early, then taken once, with the seed there is */
	strcpy(g_seed, "18446744073709551615");
	strcpy(g_look, "00000000000000000001");
	CHECK(hs_branch_look(&b, text) == 0 && g_selects == 3);
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 1);
	CHECK(b.seed == UINT64_MAX && b.number == 1 && strcmp(text, "18446744073709551615") == 0);
	CHECK(strcmp(g_said, "HS_BRANCH 18446744073709551615\n") == 0);
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 0);
	CHECK(strcmp(g_said, "HS_BRANCH 18446744073709551615\n") == 0);

	/* a branch of a branch, which has the same seed: it is told by its number alone */
	g_said[0] = '\0';
	strcpy(g_look, "00000000000000000002");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 1 && b.seed == UINT64_MAX);
	CHECK(strcmp(g_said, "HS_BRANCH 18446744073709551615\n") == 0);

	/* another seed under the old number is not taken */
	strcpy(g_seed, "00000000000000000000");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 0 && b.seed == UINT64_MAX);
	strcpy(g_look, "00000000000000000003");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 1 && b.seed == 0 && strcmp(text, "0") == 0);

	/* a machine saved before its first look notices all the same */
	CHECK(hs_branch_start(&b, &OPS, "42") == 0);
	CHECK(hs_branch_look(&b, text) == 1 && b.number == 3);

	/* the keys found before the save are not those of the restored machine */
	g_moved = 1;
	entry(1, 0x22, "opt/hs/seed");
	entry(2, 0x23, "opt/hs/look");
	strcpy(g_seed, "00000000000000000077");
	strcpy(g_look, "00000000000000000005");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 1 && b.number == 5 && b.seed == 77 && strcmp(text, "77") == 0);
	strcpy(g_look, "00000000000000000003");
	strcpy(g_seed, "00000000000000000000");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == 1);

	/* what is not a number is an error and leaves what is in use alone */
	strcpy(g_look, "0000000000000000004x");
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == -1 && b.number == 3 && b.seed == 0);
	strcpy(g_look, "00000000000000000004");
	strcpy(g_seed, "0000000000000000004x");
	CHECK(hs_branch_look(&b, text) == 0);
	g_now += HS_BRANCH_LOOK_NS;
	CHECK(hs_branch_look(&b, text) == -1 && b.number == 3 && strcmp(text, "0") == 0);
	CHECK(hs_branch_given(&b) == 4 && b.number == 3); /* nothing is taken */
	g_dir[3] = 2;
	CHECK(hs_branch_start(&b, &OPS, "1") == 0);
	CHECK(hs_branch_look(&b, text) == -1); /* no such field */
	CHECK(hs_branch_given(&b) == UINT64_MAX);
	TEST_DONE("branch");
}
