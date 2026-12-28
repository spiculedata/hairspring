#define _POSIX_C_SOURCE 200809L
#include "hs_tree.h"

#include <dirent.h>
#include <errno.h>
#include <string.h>
#include <sys/stat.h>

#define PATH_CAP 8192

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
			} else if (S_ISREG(st.st_mode))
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
