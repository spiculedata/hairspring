#include "hs_fields.h"

#include "hs_ready.h"

#include <stdio.h>

#define JOB_WIDTH 20
#define PLAN_WIDTH 64
#define OVERRIDE_WIDTH 34
#define TRIGGER_WIDTH 20
#define SEED_WIDTH 20

int hs_fields_read(hs_field_get get, void *ctx, char *line, size_t cap, char *seedtxt)
{
	char job[HS_FIELD_WIDTH_MAX + 1];
	char plan[HS_FIELD_WIDTH_MAX + 1];
	char override[HS_FIELD_WIDTH_MAX + 1];
	char trigger[HS_FIELD_WIDTH_MAX + 1];
	char seed[HS_FIELD_WIDTH_MAX + 1];
	int sum = 0;

	/* plan, override and trigger are read for the fixed fw_cfg set; nothing here uses them */
	sum += get(ctx, "opt/hs/job", JOB_WIDTH, job);
	sum += get(ctx, "opt/hs/plan", PLAN_WIDTH, plan);
	sum += get(ctx, "opt/hs/override", OVERRIDE_WIDTH, override);
	sum += get(ctx, "opt/hs/trigger", TRIGGER_WIDTH, trigger);
	sum += get(ctx, "opt/hs/seed", SEED_WIDTH, seed);
	(void)snprintf(line, cap, "HS_JOB %s rc=%d", job, sum);
	if (sum != 0)
		return HS_FIELDS_FWCFG;
	return hs_ready_seed_text(seed, seedtxt) == 0 ? HS_FIELDS_OK : HS_FIELDS_SEED;
}
