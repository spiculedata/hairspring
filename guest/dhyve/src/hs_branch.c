/* The second look at the seed. See hs_branch.h. */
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
#define SEED_WIDTH 20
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

/* The key of the seed's field from the device's directory, or 0. */
static uint16_t find_seed(const struct hs_ops *ops)
{
	unsigned char head[4];
	unsigned char entry[FW_ENTRY_BYTES];
	uint32_t count;
	uint32_t i;
	uint16_t key = 0;

	ops->outw(FW_DIR, FW_SEL);
	read_bytes(ops, head, sizeof(head));
	count = ((uint32_t)head[0] << 24) | ((uint32_t)head[1] << 16) | ((uint32_t)head[2] << 8) | head[3];
	for (i = 0; i < count; i++) {
		read_bytes(ops, entry, sizeof(entry));
		if (strncmp((const char *)entry + FW_NAME_AT, SEED_NAME, FW_ENTRY_BYTES - FW_NAME_AT) == 0)
			key = (uint16_t)((entry[4] << 8) | entry[5]);
	}
	return key;
}

int hs_branch_look(hs_branch *b, char *seed_text)
{
	char field[SEED_WIDTH + 1];
	char text[HS_BRANCH_SEED_TEXT];
	char line[48];
	uint64_t seed;
	long long now = b->ops->vtime_ns();

	if (now < b->next_ns)
		return 0;
	b->next_ns = now + HS_BRANCH_LOOK_NS;
	/* The directory is walked once: a look costs one selection and the field's twenty bytes. */
	if (b->select == 0)
		b->select = find_seed(b->ops);
	if (b->select == 0)
		return -1;
	b->ops->outw(b->select, FW_SEL);
	read_bytes(b->ops, (unsigned char *)field, SEED_WIDTH);
	field[SEED_WIDTH] = '\0';
	if (hs_ready_seed_text(field, text) != 0 || hs_parse_seed(text, &seed) != 0)
		return -1;
	if (seed == b->seed)
		return 0;
	b->seed = seed;
	memcpy(seed_text, text, sizeof(text));
	(void)snprintf(line, sizeof(line), "HS_BRANCH %s", text);
	say(line);
	return 1;
}
