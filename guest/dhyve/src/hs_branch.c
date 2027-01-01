/* The second look at what the machine was given. See hs_branch.h. */
#include "hs_branch.h"

#include "hs_console.h"
#include "hs_ready.h"
#include "hs_rng.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#define FW_SEL 0x510
#define FW_DATA 0x511
#define FW_DIR 0x19
#define FW_ENTRY_BYTES 64
#define FW_NAME_AT 8
#define SEED_NAME "opt/hs/seed"
#define LOOK_NAME "opt/hs/look"
#define FIELD_WIDTH 20
#define WANTED "seed\n"

int hs_branch_wanted(const char *path)
{
	char text[sizeof(WANTED)];
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	ssize_t n;

	if (fd < 0)
		return errno == ENOENT ? 0 : -1;
	n = read(fd, text, sizeof(text));
	(void)close(fd);
	if (n < 0)
		return -1;
	if (n != (ssize_t)strlen(WANTED) || memcmp(text, WANTED, strlen(WANTED)) != 0) {
		errno = EINVAL;
		return -1;
	}
	return 1;
}

int hs_branch_start(hs_branch *b, const struct hs_ops *ops, const char *seed_text)
{
	memset(b, 0, sizeof(*b));
	b->ops = ops;
	if (hs_parse_seed(seed_text, &b->seed) != 0 || ops->iopl_all() != 0)
		return -1;
	return 0;
}

static void read_bytes(const struct hs_ops *ops, unsigned char *out, size_t n)
{
	size_t i;

	for (i = 0; i < n; i++)
		out[i] = ops->inb(FW_DATA);
}

/* The keys of the two fields from the device's directory; one that is not there stays 0. */
static void find_fields(hs_branch *b)
{
	unsigned char head[4];
	unsigned char entry[FW_ENTRY_BYTES];
	const char *name = (const char *)entry + FW_NAME_AT;
	uint32_t count;
	uint32_t i;

	b->select = 0;
	b->seed_select = 0;
	b->ops->outw(FW_DIR, FW_SEL);
	read_bytes(b->ops, head, sizeof(head));
	count = ((uint32_t)head[0] << 24) | ((uint32_t)head[1] << 16) | ((uint32_t)head[2] << 8) | head[3];
	for (i = 0; i < count; i++) {
		uint16_t key;

		read_bytes(b->ops, entry, sizeof(entry));
		key = (uint16_t)((entry[4] << 8) | entry[5]);
		if (strncmp(name, LOOK_NAME, FW_ENTRY_BYTES - FW_NAME_AT) == 0)
			b->select = key;
		else if (strncmp(name, SEED_NAME, FW_ENTRY_BYTES - FW_NAME_AT) == 0)
			b->seed_select = key;
	}
}

/* A field of twenty digits as a number and as text without the leading zeros. 0, or -1. */
static int read_number(const struct hs_ops *ops, uint16_t select, char *text, uint64_t *value)
{
	char field[FIELD_WIDTH + 1];

	if (select == 0)
		return -1;
	ops->outw(select, FW_SEL);
	read_bytes(ops, (unsigned char *)field, FIELD_WIDTH);
	field[FIELD_WIDTH] = '\0';
	return hs_ready_seed_text(field, text) != 0 || hs_parse_seed(text, value) != 0 ? -1 : 0;
}

uint64_t hs_branch_given(const hs_branch *b)
{
	hs_branch copy = *b;
	char text[HS_BRANCH_SEED_TEXT];
	uint64_t number;

	find_fields(&copy);
	return read_number(copy.ops, copy.select, text, &number) != 0 ? UINT64_MAX : number;
}

int hs_branch_look(hs_branch *b, char *seed_text)
{
	char text[HS_BRANCH_SEED_TEXT];
	char line[48];
	uint64_t number;
	uint64_t seed;
	long long now = b->ops->vtime_ns();

	if (now < b->next_ns)
		return 0;
	b->next_ns = now + HS_BRANCH_LOOK_NS;
	/* The directory is not walked at every look: one costs a selection and the field's twenty bytes. */
	if (b->select == 0)
		find_fields(b);
	if (read_number(b->ops, b->select, text, &number) == 0 && number == b->number)
		return 0;
	/* Another machine than the one the keys were found in. It may have been given more files, which can move the keys. */
	find_fields(b);
	if (read_number(b->ops, b->select, text, &number) != 0)
		return -1;
	if (number == b->number)
		return 0;
	if (read_number(b->ops, b->seed_select, text, &seed) != 0)
		return -1;
	b->number = number;
	b->seed = seed;
	memcpy(seed_text, text, sizeof(text));
	(void)snprintf(line, sizeof(line), "HS_BRANCH %s", text);
	say(line);
	return 1;
}
