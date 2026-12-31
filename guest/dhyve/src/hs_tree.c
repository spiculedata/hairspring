#define _POSIX_C_SOURCE 200809L
#include "hs_tree.h"

#include <dirent.h>
#include <errno.h>
#include <string.h>
#include <sys/stat.h>

#define PATH_CAP 8192

#ifdef HS_TREE_SHARED
#include <stdlib.h>

/* The inodes of files with several names, for one count. All of the tree is in one file system. */
static ino_t *g_shared;
static size_t g_nshared;
static size_t g_room;

static int add_shared(ino_t ino)
{
	if (g_nshared == g_room) {
		size_t room = g_room == 0 ? 256 : g_room * 2;
		ino_t *more = realloc(g_shared, room * sizeof(*more));

		if (more == NULL)
			return -1;
		g_shared = more;
		g_room = room;
	}
	g_shared[g_nshared++] = ino;
	return 0;
}

static int cmp_ino(const void *a, const void *b)
{
	ino_t x = *(const ino_t *)a;
	ino_t y = *(const ino_t *)b;

	return (x > y) - (x < y);
}

/* 1 when an earlier name of the file has been counted, 0 when this is the first, -1 with errno set. */
static int seen_before(const struct stat *st)
{
	size_t sorted;
	size_t i;

	if (st->st_nlink < 2)
		return 0;
	/* Sorted in full every so often, with a short unsorted end: thousands of links stay cheap. */
	sorted = g_nshared & ~(size_t)255;
	if (sorted > 0 && bsearch(&st->st_ino, g_shared, sorted, sizeof(*g_shared), cmp_ino) != NULL)
		return 1;
	for (i = sorted; i < g_nshared; i++)
		if (g_shared[i] == st->st_ino)
			return 1;
	if (add_shared(st->st_ino) != 0)
		return -1;
	if ((g_nshared & 255) == 0)
		qsort(g_shared, g_nshared, sizeof(*g_shared), cmp_ino);
	return 0;
}
#endif

static int count_dir(char *path, size_t len, hs_tree_totals *t)
{
	DIR *d = opendir(path);
	struct dirent *e;
	int rc = 0;

	if (d == NULL)
		return -1;
	while (rc == 0 && (e = readdir(d)) != NULL) {
		size_t n;
		struct stat st;

		if (strcmp(e->d_name, ".") == 0 || strcmp(e->d_name, "..") == 0)
			continue;
		n = strlen(e->d_name);
		if (len + 1 + n + 1 > PATH_CAP) {
			errno = ENAMETOOLONG;
			rc = -1;
			break;
		}
		path[len] = '/';
		memcpy(path + len + 1, e->d_name, n + 1);
		if (lstat(path, &st) != 0) {
			rc = -1;
		} else {
			t->entries++;
			if (S_ISREG(st.st_mode) && (unsigned long long)st.st_blocks * 512ull < (unsigned long long)st.st_size) {
				/* The kernel sets a file's size before it writes the data, so a file cut short by a failed unpack has a
				 * size its pages do not cover. The archive stores the zeros of a file with holes, so a whole file always
				 * has the pages. */
				errno = EIO;
				rc = -1;
			}
#ifdef HS_TREE_SHARED
			else if (S_ISREG(st.st_mode) && (rc = seen_before(&st)) != 0)
				rc = rc > 0 ? 0 : -1;
#endif
			else if (S_ISREG(st.st_mode))
				t->bytes += ((unsigned long long)st.st_size + HS_TREE_PAGE - 1) / HS_TREE_PAGE * HS_TREE_PAGE;
			else if (S_ISLNK(st.st_mode))
				t->bytes += HS_TREE_PAGE;
			else if (S_ISDIR(st.st_mode))
				rc = count_dir(path, len + 1 + n, t);
		}
		path[len] = '\0';
	}
	if (closedir(d) != 0 && rc == 0)
		rc = -1;
	return rc;
}

int hs_tree_count(const char *root, hs_tree_totals *out)
{
	static char path[PATH_CAP];
	size_t len = strlen(root);

	out->entries = 0;
	out->bytes = 0;
	if (len == 0 || len >= PATH_CAP / 2) {
		errno = ENAMETOOLONG;
		return -1;
	}
	memcpy(path, root, len + 1);
#ifdef HS_TREE_SHARED
	g_nshared = 0;
#endif
	return count_dir(path, len, out);
}

static int digits(const char **p, const char *end, unsigned long long *v)
{
	unsigned long long x = 0;
	size_t n = 0;

	while (*p < end && **p >= '0' && **p <= '9') {
		unsigned d = (unsigned)(**p - '0');

		if (x > (~0ull - d) / 10)
			return -1;
		x = x * 10 + d;
		(*p)++;
		n++;
	}
	if (n == 0)
		return -1;
	*v = x;
	return 0;
}

int hs_tree_parse(const char *text, size_t n, hs_tree_totals *out)
{
	static const char A[] = "entries=";
	static const char B[] = " bytes=";
	const char *p = text;
	const char *end = text + n;

	if (n < sizeof(A) - 1 || memcmp(p, A, sizeof(A) - 1) != 0)
		return -1;
	p += sizeof(A) - 1;
	if (digits(&p, end, &out->entries) != 0)
		return -1;
	if ((size_t)(end - p) < sizeof(B) - 1 || memcmp(p, B, sizeof(B) - 1) != 0)
		return -1;
	p += sizeof(B) - 1;
	if (digits(&p, end, &out->bytes) != 0)
		return -1;
	if (end - p != 1 || *p != '\n')
		return -1;
	return 0;
}
