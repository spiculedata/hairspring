#include "../src/hs_args.h"
#include "hs_test.h"

#include <string.h>

int main(void)
{
	char buf[64];
	char *v[8];
	char scratch[HS_ENV_SCRATCH];
	char *out[16];
	int n;

	memcpy(buf, "a\0bc\0", 5);
	n = hs_split_nul(buf, 5, v, 8);
	CHECK(n == 2 && strcmp(v[0], "a") == 0 && strcmp(v[1], "bc") == 0);
	CHECK(hs_split_nul(buf, 0, v, 8) == 0);
	CHECK(hs_split_nul(buf, 4, v, 8) == -1); /* last string has no NUL */
	CHECK(hs_split_nul(buf, 5, v, 1) == -1); /* too many */
	memcpy(buf, "\0\0", 2);
	CHECK(hs_split_nul(buf, 2, v, 8) == 2); /* empty strings are counted; hs_check_* judge them */
	{
		char *argv_empty[] = {(char *)""};
		char *argv_ok[] = {(char *)"/bin/x", (char *)""};
		CHECK(hs_check_argv(argv_empty, 1) == -1);
		CHECK(hs_check_argv(argv_ok, 2) == 0);
		CHECK(hs_check_argv(argv_ok, 0) == -1);
	}
	{
		char *e1[] = {(char *)"A=1", (char *)"B="};
		char *e2[] = {(char *)"=1"};
		char *e3[] = {(char *)"NOEQ"};
		CHECK(hs_check_env(e1, 2) == 0);
		CHECK(hs_check_env(e2, 1) == -1);
		CHECK(hs_check_env(e3, 1) == -1);
	}
	{
		/* ready mode: no seed in the environment at all, the rest as before */
		char *user[] = {(char *)"X=1", (char *)"HAIRSPRING_SEED=9", (char *)"HAIRSPRING_PROC=p9"};
		n = hs_env_build(user, 3, NULL, scratch, out, 16);
		CHECK(n == 3 && strcmp(out[0], "X=1") == 0 && strcmp(out[1], "HAIRSPRING_PROC=p1") == 0);
		CHECK(strcmp(out[2], "HOME=/") == 0 && out[3] == NULL);
		n = hs_env_build(user, 0, NULL, scratch, out, 16);
		CHECK(n == 2 && strcmp(out[0], "HAIRSPRING_PROC=p1") == 0);
	}
	CHECK(hs_check_cwd("/") == 0 && hs_check_cwd("/a/b") == 0);
	CHECK(hs_check_cwd("") == -1 && hs_check_cwd("a") == -1);
	{
		char longp[HS_ARGS_PATH_MAX + 3];
		memset(longp, 'x', sizeof(longp));
		longp[0] = '/';
		longp[HS_ARGS_PATH_MAX] = '\0';
		CHECK(hs_check_cwd(longp) == 0);
		longp[HS_ARGS_PATH_MAX] = 'x';
		longp[HS_ARGS_PATH_MAX + 1] = '\0';
		CHECK(hs_check_cwd(longp) == -1);
	}
	{
		char *user[] = {(char *)"X=1", (char *)"HAIRSPRING_SEED=9", (char *)"HAIRSPRING_PROC=p9", (char *)"HAIRSPRING_SEEDY=k"};
		n = hs_env_build(user, 4, "42", scratch, out, 16);
		CHECK(n == 5);
		CHECK(strcmp(out[0], "X=1") == 0 && strcmp(out[1], "HAIRSPRING_SEEDY=k") == 0);
		CHECK(strcmp(out[2], "HAIRSPRING_SEED=42") == 0 && strcmp(out[3], "HAIRSPRING_PROC=p1") == 0);
		CHECK(strcmp(out[4], "HOME=/") == 0 && out[5] == NULL);
		{
			char *withhome[] = {(char *)"HOME=/root"};
			n = hs_env_build(withhome, 1, "7", scratch, out, 16);
			CHECK(n == 3 && strcmp(out[0], "HOME=/root") == 0 && out[3] == NULL);
		}
		CHECK(hs_env_build(user, 4, "4x", scratch, out, 16) == -1);
		CHECK(hs_env_build(user, 4, "", scratch, out, 16) == -1);
		CHECK(hs_env_build(user, 4, "123456789012345678901", scratch, out, 16) == -1);
		CHECK(hs_env_build(user, 4, "1", scratch, out, 5) == -1); /* does not fit: room for the entries, three more and a NULL */
		CHECK(hs_env_build(user, 4, "18446744073709551615", scratch, out, 16) == 5 &&
		      strcmp(out[2], "HAIRSPRING_SEED=18446744073709551615") == 0);
	}
	TEST_DONE("test_args");
}
