/* Recount of an unpacked tree, against the fixtures the host's walk is tested with (tests/tree_fixtures.txt).
 * Usage: test_tree FIXTURES. Builds each fixture in a scratch folder, counts it and compares with the `expect` line. */
#define _DEFAULT_SOURCE
#define _DARWIN_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#include "../src/hs_tree.h"
#include "hs_test.h"

#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static void remove_tree(const char *path)
{
	char cmd[1200];

	snprintf(cmd, sizeof(cmd), "rm -rf '%s'", path);
	if (system(cmd) != 0)
		fprintf(stderr, "could not remove %s\n", path);
}

static void make_file(const char *path, unsigned long size)
{
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0644);
	char block[1024];
	unsigned long left = size;

	memset(block, 'x', sizeof(block));
	CHECK(fd >= 0);
	while (fd >= 0 && left > 0) {
		unsigned long n = left < sizeof(block) ? left : sizeof(block);

		CHECK(write(fd, block, n) == (ssize_t)n);
		left -= n;
	}
	if (fd >= 0)
		close(fd);
}

static void mkdirs(const char *path)
{
	char buf[1100];
	char *p;

	snprintf(buf, sizeof(buf), "%s", path);
	for (p = buf + 1; *p; p++) {
		if (*p == '/') {
			*p = '\0';
			if (mkdir(buf, 0755) != 0 && errno != EEXIST)
				CHECK(0);
			*p = '/';
		}
	}
	if (mkdir(buf, 0755) != 0 && errno != EEXIST)
		CHECK(0);
}

static void apply(const char *root, char *line)
{
	char *w[4] = {0};
	int n = 0;
	char *tok;
	char a[1100];
	char b[1100];

	for (tok = strtok(line, " "); tok && n < 4; tok = strtok(NULL, " "))
		w[n++] = tok;
	if (n == 0)
		return;
	if (strcmp(w[0], "mounts") == 0) {
		const char *const names[] = {"proc", "sys", "dev", "tmp"};
		size_t i;

		for (i = 0; i < 4; i++) {
			snprintf(a, sizeof(a), "%s/%s", root, names[i]);
			mkdirs(a);
		}
		return;
	}
	if (strcmp(w[0], "etc") == 0) {
		const char *const names[] = {"etc/hosts", "etc/passwd", "etc/group"};
		size_t i;

		snprintf(a, sizeof(a), "%s/etc", root);
		mkdirs(a);
		for (i = 0; i < 3; i++) {
			snprintf(a, sizeof(a), "%s/%s", root, names[i]);
			make_file(a, 40);
		}
		return;
	}
	snprintf(a, sizeof(a), "%s/%s", root, w[1]);
	if (strcmp(w[0], "d") == 0)
		mkdirs(a);
	else if (strcmp(w[0], "f") == 0)
		make_file(a, strtoul(w[2], NULL, 10));
	else if (strcmp(w[0], "l") == 0)
		CHECK(symlink(w[2], a) == 0);
	else if (strcmp(w[0], "h") == 0) {
		snprintf(b, sizeof(b), "%s/%s", root, w[2]);
		CHECK(link(b, a) == 0);
	} else
		CHECK(!"unknown fixture line");
}

static void count_checks(void)
{
	hs_tree_totals t;
	hs_tree_totals p;

	CHECK(hs_tree_parse("entries=12 bytes=1617920\n", 25, &p) == 0 && p.entries == 12 && p.bytes == 1617920);
	CHECK(hs_tree_parse("entries=0 bytes=0\n", 18, &p) == 0 && p.entries == 0 && p.bytes == 0);
	CHECK(hs_tree_parse("entries=1 bytes=2", 17, &p) != 0);          /* no newline */
	CHECK(hs_tree_parse("entries=1 bytes=2\n\n", 19, &p) != 0);      /* more after it */
	CHECK(hs_tree_parse("entries=-1 bytes=2\n", 19, &p) != 0);
	CHECK(hs_tree_parse("entries= 1 bytes=2\n", 19, &p) != 0);
	CHECK(hs_tree_parse("bytes=2 entries=1\n", 18, &p) != 0);
	CHECK(hs_tree_parse("entries=99999999999999999999 bytes=2\n", 36, &p) != 0);
	CHECK(hs_tree_count("/definitely/not/here", &t) != 0);
}

/* The kernel sets a file's size before it writes the data, so a file cut short has a size the pages do not cover. */
static void short_file_checks(const char *scratch)
{
	hs_tree_totals t;
	char dir[300];
	char file[400];
	int fd;

	snprintf(dir, sizeof(dir), "%s/short", scratch);
	CHECK(mkdir(dir, 0755) == 0);
	snprintf(file, sizeof(file), "%s/cut", dir);
	fd = open(file, O_WRONLY | O_CREAT, 0644);
	CHECK(fd >= 0);
	if (fd >= 0) {
		CHECK(ftruncate(fd, 1024 * 1024) == 0); /* size set, nothing written */
		close(fd);
	}
	errno = 0;
	CHECK(hs_tree_count(dir, &t) != 0 && errno == EIO);
	snprintf(file, sizeof(file), "%s/empty", scratch);
	CHECK(mkdir(file, 0755) == 0);
	snprintf(dir, sizeof(dir), "%s/empty/zero", scratch);
	fd = open(dir, O_WRONLY | O_CREAT, 0644);
	if (fd >= 0)
		close(fd);
	CHECK(hs_tree_count(file, &t) == 0 && t.entries == 1 && t.bytes == 0); /* an empty file is whole */
}

int main(int argc, char **argv)
{
	FILE *fx;
	char line[1200];
	char root[256];
	char name[200] = "";
	char scratch[256];
	int active = 0;
	int fixtures = 0;

	if (argc != 2) {
		fprintf(stderr, "usage: test_tree FIXTURES\n");
		return 2;
	}
	fx = fopen(argv[1], "r");
	if (fx == NULL) {
		fprintf(stderr, "cannot open %s\n", argv[1]);
		return 2;
	}
	snprintf(scratch, sizeof(scratch), "%s/hs-tree.XXXXXX", getenv("TMPDIR") ? getenv("TMPDIR") : "/tmp");
	if (mkdtemp(scratch) == NULL)
		return 2;
	while (fgets(line, sizeof(line), fx) != NULL) {
		size_t len = strlen(line);

		while (len > 0 && (line[len - 1] == '\n' || line[len - 1] == '\r'))
			line[--len] = '\0';
		if (len == 0 || line[0] == '#')
			continue;
		if (strncmp(line, "fixture ", 8) == 0) {
			size_t name_len = strlen(line + 8);

			/* A fixture name or path that does not fit is an error in the fixture file, not something to cut. */
			if (name_len >= sizeof(name) || strlen(scratch) + 1 + name_len >= sizeof(root)) {
				fprintf(stderr, "fixture name too long: %s\n", line + 8);
				return 2;
			}
			memcpy(name, line + 8, name_len + 1);
			memcpy(root, scratch, strlen(scratch));
			root[strlen(scratch)] = '/';
			memcpy(root + strlen(scratch) + 1, name, name_len + 1);
			mkdirs(root);
			active = 1;
			fixtures++;
		} else if (strncmp(line, "expect ", 7) == 0 && active) {
			hs_tree_totals t;
			unsigned long long e;
			unsigned long long b;

			CHECK(sscanf(line + 7, "%llu %llu", &e, &b) == 2);
			CHECK(hs_tree_count(root, &t) == 0);
			if (t.entries != e || t.bytes != b)
				fprintf(stderr, "fixture %s: got %llu %llu, expected %llu %llu\n", name, t.entries, t.bytes, e, b);
			CHECK(t.entries == e && t.bytes == b);
		} else if (active) {
			apply(root, line);
		}
	}
	fclose(fx);
	CHECK(fixtures >= 7);
	count_checks();
	short_file_checks(scratch);
	remove_tree(scratch);
	TEST_DONE("tree");
}
