#include "../src/hs_fields.h"
#include "hs_test.h"

#include <stdio.h>
#include <string.h>

typedef struct {
	const char *seed;
	const char *fail_name; /* the read of this field fails */
	char order[8][32];
	int n;
} fake;

static int get(void *ctx, const char *name, unsigned width, char *out)
{
	fake *f = ctx;
	char fill = name[7] == 'j' ? 'J' : name[7] == 'p' ? 'P' : name[7] == 'o' ? 'O' : 't';

	snprintf(f->order[f->n++], sizeof(f->order[0]), "%s/%u", name, width);
	if (f->fail_name != NULL && strcmp(f->fail_name, name) == 0) {
		out[0] = '\0';
		return 3;
	}
	if (strcmp(name, "opt/hs/seed") == 0) {
		strcpy(out, f->seed);
		return 0;
	}
	memset(out, name[7] == 'j' ? '1' : fill, width);
	out[width] = '\0';
	return 0;
}

int main(void)
{
	fake f = {"00000000000000000042", NULL, {{0}}, 0};
	char line[96];
	char seed[21];

	CHECK(hs_fields_read(get, &f, line, sizeof(line), seed) == HS_FIELDS_OK);
	CHECK(strcmp(seed, "42") == 0);
	CHECK(strcmp(line, "HS_JOB 11111111111111111111 rc=0") == 0);
	CHECK(f.n == 5);
	CHECK(strcmp(f.order[0], "opt/hs/job/20") == 0 && strcmp(f.order[1], "opt/hs/plan/64") == 0);
	CHECK(strcmp(f.order[2], "opt/hs/override/34") == 0 && strcmp(f.order[3], "opt/hs/trigger/20") == 0);
	CHECK(strcmp(f.order[4], "opt/hs/seed/20") == 0);

	/* a failed read still reads the rest, prints the line with the sum, and is a field failure */
	memset(&f, 0, sizeof(f));
	f.seed = "00000000000000000042";
	f.fail_name = "opt/hs/plan";
	CHECK(hs_fields_read(get, &f, line, sizeof(line), seed) == HS_FIELDS_FWCFG);
	CHECK(f.n == 5 && strcmp(line, "HS_JOB 11111111111111111111 rc=3") == 0);
	memset(&f, 0, sizeof(f));
	f.seed = "00000000000000000042";
	f.fail_name = "opt/hs/job";
	CHECK(hs_fields_read(get, &f, line, sizeof(line), seed) == HS_FIELDS_FWCFG);
	CHECK(strcmp(line, "HS_JOB  rc=3") == 0);

	/* a seed that is not 20 digits is a seed failure */
	memset(&f, 0, sizeof(f));
	f.seed = "4242";
	CHECK(hs_fields_read(get, &f, line, sizeof(line), seed) == HS_FIELDS_SEED);
	memset(&f, 0, sizeof(f));
	f.seed = "0000000000000000004x";
	CHECK(hs_fields_read(get, &f, line, sizeof(line), seed) == HS_FIELDS_SEED);
	TEST_DONE("fields");
}
