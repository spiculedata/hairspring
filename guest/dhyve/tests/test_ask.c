#include "../src/hs_ask.h"
#include "hs_test.h"

#include <stdio.h>
#include <string.h>

/* ---- a stand-in fw_cfg device: a directory of two files, the second one the field ---- */
static unsigned char g_dir[4 + 2 * 64];
static unsigned char g_field[HS_ASK_BYTES];
static const unsigned char *g_from;
static size_t g_len;

static void f_outw(unsigned short v, unsigned short port)
{
	CHECK(port == 0x510);
	g_from = v == 0x19 ? g_dir : v == 0x31 ? g_field : NULL;
	g_len = v == 0x19 ? sizeof(g_dir) : v == 0x31 ? sizeof(g_field) : 0;
}

static unsigned char f_inb(unsigned short port)
{
	CHECK(port == 0x511);
	if (g_len == 0)
		return 0;
	g_len--;
	return *g_from++;
}

static const struct hs_ops OPS = {NULL, f_inb, NULL, f_outw, NULL, NULL};

static void device(const char *name, unsigned size)
{
	memset(g_dir, 0, sizeof(g_dir));
	g_dir[3] = 2;
	strcpy((char *)g_dir + 4 + 8, "opt/hs/look");
	g_dir[4 + 64 + 2] = (unsigned char)(size >> 8);
	g_dir[4 + 64 + 3] = (unsigned char)size;
	g_dir[4 + 64 + 5] = 0x31;
	strcpy((char *)g_dir + 4 + 64 + 8, name);
}

static char g_buf[HS_ASK_BYTES + 1];

static int parse(const char *text, hs_ask *ask)
{
	memset(g_buf, ' ', HS_ASK_BYTES);
	g_buf[HS_ASK_BYTES] = '\0';
	memcpy(g_buf, text, strlen(text));
	return hs_ask_parse(g_buf, ask);
}

static void reads_the_field(void)
{
	static char buf[HS_ASK_BYTES + 1];

	memset(g_field, ' ', sizeof(g_field));
	g_field[0] = 'h';
	device("opt/hs/ask", HS_ASK_BYTES);
	CHECK(hs_ask_read(&OPS, buf) == 1);
	CHECK(buf[0] == 'h' && buf[HS_ASK_BYTES - 1] == ' ' && buf[HS_ASK_BYTES] == '\0');
	device("opt/hs/asks", HS_ASK_BYTES);
	CHECK(hs_ask_read(&OPS, buf) == 0);
	device("opt/hs/ask", HS_ASK_BYTES - 1);
	CHECK(hs_ask_read(&OPS, buf) == -1);
}

static void takes_a_command_apart(void)
{
	hs_ask a;

	CHECK(parse("hs-ask 1\nrun\narg psql\narg -c\narg select%201%0A\narg \ntime 5000\noutput 65536\nend\n", &a) == 0);
	CHECK(a.path == NULL && a.argc == 4 && a.argv[4] == NULL);
	CHECK(strcmp(a.argv[0], "psql") == 0 && strcmp(a.argv[2], "select 1\n") == 0 && a.argv[3][0] == '\0');
	CHECK(a.time_ms == 5000 && a.limit == 65536 && a.service == -1);
	CHECK(parse("hs-ask 1\nservice 0\nrun\narg a\ntime 1\noutput 1\nend\n", &a) == 0 && a.service == 0);
	CHECK(parse("hs-ask 1\nservice 31\ncopy /a\ntime 1\noutput 1\nend\n", &a) == 0 && a.service == 31 && a.path != NULL);
	CHECK(parse("hs-ask 1\ncopy /var/log/a%25b\ntime 1\noutput 1048576\nend\n", &a) == 0);
	CHECK(a.path != NULL && strcmp(a.path, "/var/log/a%b") == 0 && a.argc == 0);
}

static void refuses_everything_else(void)
{
	static const char *const BAD[] = {
		"",
		"hs-ask 2\nrun\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nservice \nrun\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nservice 32\nrun\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nservice 00\nrun\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nservice 1\nservice 1\nrun\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nrun\nservice 1\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nrun\ntime 1\noutput 1\nend\n",          /* no program */
		"hs-ask 1\nrun\narg \ntime 1\noutput 1\nend\n",     /* an empty one */
		"hs-ask 1\nrun x\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\narg a\ntime 1\noutput 1\nend\n",
		"hs-ask 1\ncopy a\ntime 1\noutput 1\nend\n",        /* a path that is not absolute */
		"hs-ask 1\ncopy /a\narg b\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a\noutput 1\ntime 1\nend\n",    /* another order */
		"hs-ask 1\nrun\narg a\ntime 0\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a\ntime 10001\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a\ntime 01\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a\ntime -1\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a\ntime 99999999999999999999\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a\ntime 1\noutput 262145\nend\n",
		"hs-ask 1\ncopy /a\ntime 1\noutput 1048577\nend\n",
		"hs-ask 1\nrun\narg a b\ntime 1\noutput 1\nend\n",  /* a byte that must be encoded */
		"hs-ask 1\nrun\narg a%0\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a%zz\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a%00\ntime 1\noutput 1\nend\n",
		"hs-ask 1\nrun\narg a%2F\ntime 1\noutput 1\nend\n", /* encoded for no reason: there is one way to write a word */
		"hs-ask 1\nrun\narg a%2a\ntime 1\noutput 1\nend\n", /* small letters */
		"hs-ask 1\nrun\narg a\ntime 1\noutput 1\nend",
		"hs-ask 1\nrun\narg a\ntime 1\noutput 1\nend\nmore",
	};
	hs_ask a;
	char many[1024] = "hs-ask 1\nrun\n";
	size_t i;

	for (i = 0; i < sizeof(BAD) / sizeof(BAD[0]); i++) {
		int rc = parse(BAD[i], &a);

		if (rc != -1)
			fprintf(stderr, "taken: %s\n", BAD[i]);
		CHECK(rc == -1);
	}
	for (i = 0; i < HS_ASK_ARGS_MAX; i++)
		strcat(many, "arg a\n");
	strcat(many, "time 1\noutput 1\nend\n");
	CHECK(parse(many, &a) == 0 && a.argc == HS_ASK_ARGS_MAX);
	strcpy(strstr(many, "time"), "arg a\ntime 1\noutput 1\nend\n");
	CHECK(parse(many, &a) == -1);
}

static void writes_base64(void)
{
	char out[HS_ASK_B64_MAX];
	unsigned char raw[HS_ASK_B64_RAW];

	hs_ask_base64((const unsigned char *)"", 0, out);
	CHECK(strcmp(out, "") == 0);
	hs_ask_base64((const unsigned char *)"f", 1, out);
	CHECK(strcmp(out, "Zg==") == 0);
	hs_ask_base64((const unsigned char *)"fo", 2, out);
	CHECK(strcmp(out, "Zm8=") == 0);
	hs_ask_base64((const unsigned char *)"\x00\xff\xfe", 3, out);
	CHECK(strcmp(out, "AP/+") == 0);
	memset(raw, 0xff, sizeof(raw));
	hs_ask_base64(raw, sizeof(raw), out);
	CHECK(strlen(out) == HS_ASK_B64_MAX - 1 && out[0] == '/');
}

int main(void)
{
	reads_the_field();
	takes_a_command_apart();
	refuses_everything_else();
	writes_base64();
	TEST_DONE("ask");
}
