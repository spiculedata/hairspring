// hsctl3 core (see hsctl3_core.h): fw_cfg reads, the QEMU-only port verbs, the dhyve-only hypercall verbs and the runner refusal
// rule. Standard C only.
#include "hsctl3_core.h"

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define FW_CFG_SEL 0x510
#define FW_CFG_DATA 0x511
#define FW_CFG_FILE_DIR 0x19
#define FW_NAME_BYTES 56
#ifdef HS_FW_WIDE
#define MAX_WIDTH HS_FW_WIDE
#else
#define MAX_WIDTH 256
#endif
#define LINE_BYTES 8192
#define RUNNER_FIELD "opt/hs/runner"
#define RUNNER_WIDTH 20
#define PVPANIC_PORT 0x505
#define DEBUGCON_PORT 0xe9
#define VMCALL_READY_NR 0x100UL
#define VMCALL_EXIT_NR 0xFFUL
#define MAX_EXIT_RC 255

enum verb_class { V_NONE, V_FWCFG, V_PORT, V_HYPER };

static uint32_t be32(const unsigned char *p)
{
	return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3];
}

static uint16_t be16(const unsigned char *p)
{
	return (uint16_t)((p[0] << 8) | p[1]);
}

static void fw_read(const struct hs_ops *ops, unsigned char *buf, size_t n)
{
	for (size_t i = 0; i < n; i++)
		buf[i] = ops->inb(FW_CFG_DATA);
}

// Walk every directory entry; remember the match without branching out of the loop early (fixed cost).
static int fw_find(const struct hs_ops *ops, const char *name, uint16_t *select, uint32_t *size)
{
	unsigned char hdr[4], ent[64];
	int found = 0;
	ops->outw(FW_CFG_FILE_DIR, FW_CFG_SEL);
	fw_read(ops, hdr, sizeof hdr);
	uint32_t count = be32(hdr);
	for (uint32_t i = 0; i < count; i++) {
		fw_read(ops, ent, sizeof ent);
		int eq = strncmp((const char *)ent + 8, name, FW_NAME_BYTES) == 0;
		uint32_t s = be32(ent);
		uint16_t k = be16(ent + 4);
		*size = eq ? s : *size;
		*select = eq ? k : *select;
		found |= eq;
	}
	return found;
}

// Reads the whole field into buf (width bytes); 0 on success, HS_EXIT_FWCFG if absent or not width bytes.
static int fw_field(const struct hs_ops *ops, const char *name, unsigned long width, unsigned char *buf)
{
	uint16_t sel = 0;
	uint32_t size = 0;
	if (!fw_find(ops, name, &sel, &size) || size != width)
		return HS_EXIT_FWCFG;
	ops->outw(sel, FW_CFG_SEL);
	fw_read(ops, buf, width);
	return 0;
}

static int cmd_get(const struct hs_ops *ops, FILE *out, const char *name, const char *width_s)
{
	char *end = NULL;
	unsigned long width = strtoul(width_s, &end, 10);
	if (!end || *end || width == 0 || width > MAX_WIDTH)
		return HS_EXIT_USAGE;
	unsigned char buf[MAX_WIDTH + 1];
	int rc = fw_field(ops, name, width, buf);
	if (rc != 0)
		return rc;
	buf[width] = '\n';
	fwrite(buf, 1, width + 1, out);
	fflush(out);
	return 0;
}

// The runner: 19 ASCII zeros then '1' or '2'. Returns 1 or 2, or 0 when the field is missing, mis-sized or not of that form.
static int read_runner(const struct hs_ops *ops)
{
	unsigned char buf[RUNNER_WIDTH];
	if (fw_field(ops, RUNNER_FIELD, RUNNER_WIDTH, buf) != 0)
		return 0;
	for (int i = 0; i < RUNNER_WIDTH - 1; i++)
		if (buf[i] != '0')
			return 0;
	if (buf[RUNNER_WIDTH - 1] == '1')
		return 1;
	if (buf[RUNNER_WIDTH - 1] == '2')
		return 2;
	return 0;
}

// Port verbs: the only functions that touch 0x505 and 0xe9.
static int cmd_pause(const struct hs_ops *ops, FILE *out)
{
	fflush(out);
	ops->outb(1, PVPANIC_PORT);
	return 0;
}

static int cmd_tee(const struct hs_ops *ops, FILE *in, FILE *out)
{
	static char line[LINE_BYTES];
	while (fgets(line, sizeof line, in)) {
		size_t n = strlen(line);
		fwrite(line, 1, n, out);
		fflush(out);
		for (size_t i = 0; i < n; i++)
			ops->outb((unsigned char)line[i], DEBUGCON_PORT);
	}
	return 0;
}

static int cmd_ready(const struct hs_ops *ops)
{
	(void)ops->vmcall(VMCALL_READY_NR, 0);   // RAX ignored: without the Director dhyve answers -2 and the guest continues
	return 0;
}

static int cmd_exit(const struct hs_ops *ops, unsigned long rc)
{
	(void)ops->vmcall(VMCALL_EXIT_NR, rc);
	return HS_EXIT_VMCALL_RETURNED;
}

static enum verb_class classify_verb(const char *v)
{
	if (strcmp(v, "vtime") == 0)
		return V_NONE;
	if (strcmp(v, "get") == 0)
		return V_FWCFG;
	if (strcmp(v, "pause") == 0 || strcmp(v, "tee") == 0)
		return V_PORT;
	if (strcmp(v, "ready") == 0 || strcmp(v, "exit") == 0)
		return V_HYPER;
	return (enum verb_class)-1;
}

static int parse_rc(const char *s, unsigned long *rc)
{
	char *end = NULL;
	if (!*s)
		return -1;
	*rc = strtoul(s, &end, 10);
	return (*end || *rc > MAX_EXIT_RC) ? -1 : 0;
}

int hsctl3_run(const struct hs_ops *ops, int argc, char **argv, FILE *in, FILE *out)
{
	unsigned long rc = 0;
	if (argc < 2)
		return HS_EXIT_USAGE;
	const char *verb = argv[1];
	enum verb_class cls = classify_verb(verb);
	if ((int)cls < 0)
		return HS_EXIT_USAGE;
	// arity, checked before any hardware access
	if (strcmp(verb, "get") == 0 ? argc != 4 : strcmp(verb, "exit") == 0 ? argc != 3 : argc != 2)
		return HS_EXIT_USAGE;
	if (strcmp(verb, "exit") == 0 && parse_rc(argv[2], &rc) != 0)
		return HS_EXIT_USAGE;
	if (cls == V_NONE) {
		fprintf(out, "%lld\n", ops->vtime_ns());
		return 0;
	}
	if (ops->iopl_all() != 0)
		return HS_EXIT_IOPL;
	if (cls == V_FWCFG)
		return cmd_get(ops, out, argv[2], argv[3]);
	int runner = read_runner(ops);
	if (runner == 0)
		return HS_EXIT_FWCFG;
	if ((cls == V_PORT && runner == 2) || (cls == V_HYPER && runner == 1)) {
		fprintf(stderr, "hsctl3: %s refused on runner %d\n", verb, runner);
		return HS_EXIT_REFUSED;
	}
	if (strcmp(verb, "pause") == 0)
		return cmd_pause(ops, out);
	if (strcmp(verb, "tee") == 0)
		return cmd_tee(ops, in, out);
	if (strcmp(verb, "ready") == 0)
		return cmd_ready(ops);
	return cmd_exit(ops, rc);
}
