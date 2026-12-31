/* A recount of the user's unpacked tree. The kernel unpacks the archive into memory and, when it runs short, drops what
 * does not fit without an error, so the host writes the totals it expects in hs/tree and the guest counts what arrived
 * before it starts anything. Pure POSIX C: built for the guest and for host unit tests.
 *
 * What is counted, below the root (the root itself is not): one entry for each directory, regular file and symbolic link
 * and for each name of a hard link. Bytes: a regular file's size rounded up to whole pages, a link one page, a directory
 * nothing. The same rule is in crates/hairspring-dhyve/src/rootwalk.rs and tests/tree_fixtures.txt. */
#ifndef HS_TREE_H
#define HS_TREE_H

#include <stddef.h>

#define HS_TREE_PAGE 4096ull
#define HS_TREE_TEXT_MAX 64 /* the longest hs/tree: two 20-digit numbers and their words */

typedef struct {
	unsigned long long entries;
	unsigned long long bytes;
} hs_tree_totals;

/* Built with HS_TREE_SHARED (the Compose supervisor), the names of a hard link are an entry each and its bytes count once: the
 * archives of a pack keep such files shared. The ordinary launcher is built without it and its host counts every name in full. */

/* Count the tree at root without following links. Returns 0, or -1 with errno set. */
int hs_tree_count(const char *root, hs_tree_totals *out);

/* Read "entries=<n> bytes=<m>\n", exactly, with plain digits. Returns 0, or -1 when the text is anything else. */
int hs_tree_parse(const char *text, size_t n, hs_tree_totals *out);

#endif
