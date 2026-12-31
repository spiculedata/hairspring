/* plan.txt: what the supervisor of a Compose guest starts (experimental). ASCII lines, `key word word...`, one space between
 * words, every word percent-encoded. First line `hs-plan 1`, last line `end`. Pure C: built for the guest and for host tests.
 *
 *   network <n> <name>                       n counts from 0, without gaps
 *   service <n> <name> <service|test>        n counts from 0, without gaps; its own lines follow, in this order:
 *     image <k> | arg <word> ... | env <NAME=value> ... | cwd <path> | user <uid> <gid> | groups <gid,...> | hostname <name> |
 *     net <network> [<name,...>] ... | host <name> <address> ... | volume <id> <path> <rw|ro> ... | bind <k> <path> <rw|ro> ... |
 *     file <k> <path> <octal> <uid> <gid> ... | tmpfs <path> <bytes or -> <octal or -> <rw|ro> ... | readonly | init | memory <bytes> | health <timeout_ms> <retries> <start_period_ms> | harg <word> ... |
 *     after <service> <started|healthy|completed> ...
 *   end
 *
 * A line that is not right stops the parse with a stage name and the number of the line. */
#ifndef HS_PLAN_H
#define HS_PLAN_H

#include <stddef.h>

#define HS_PLAN_TEXT_MAX (1024u * 1024u)
#define HS_PLAN_WORD_MAX (64u * 1024u)
#define HS_PLAN_SERVICES 32
#define HS_PLAN_NETWORKS 16
#define HS_PLAN_WORDS 4096  /* arg, env and harg of all services together */
#define HS_PLAN_MOUNTS 512  /* volume, bind, file and tmpfs lines of all services together */
#define HS_PLAN_HOSTS 256   /* host lines of all services together */
#define HS_PLAN_GROUPS 64   /* for one service */
#define HS_PLAN_NAME_MAX 128
#define HS_PLAN_HOSTNAME_MAX 64
#define HS_PLAN_PATH_MAX 4095

enum { HS_AFTER_NONE = 0, HS_AFTER_STARTED, HS_AFTER_HEALTHY, HS_AFTER_COMPLETED };
enum { HS_MOUNT_VOLUME = 0, HS_MOUNT_BIND, HS_MOUNT_FILE, HS_MOUNT_TMPFS };

typedef struct {
	int kind;
	int source; /* volume: its place in hs_plan.volumes; bind and file: k; tmpfs: 0 */
	char *path;
	int readonly;
	unsigned mode; /* file and tmpfs */
	unsigned uid;  /* file only */
	unsigned gid;
	unsigned long long size; /* tmpfs only: bytes, 0 for the usual half of the memory */
} hs_mount;

typedef struct {
	int network;
	char *aliases; /* comma separated, or NULL */
} hs_attach;

typedef struct {
	char *name;
	char *address;
} hs_extra_host;

typedef struct {
	char *name;
	unsigned line; /* where its service line is */
	int is_test;
	int image;
	char **argv; /* NULL-terminated */
	int argc;
	char **env; /* NULL-terminated */
	int envc;
	char *cwd;
	unsigned uid;
	unsigned gid;
	unsigned groups[HS_PLAN_GROUPS];
	int ngroups;
	char *hostname;
	hs_attach nets[HS_PLAN_NETWORKS];
	int nnets;
	hs_extra_host *hosts;
	int nhosts;
	hs_mount *mounts; /* in the order of the plan */
	int nmounts;
	int readonly;
	unsigned long long memory; /* the most it may have, in bytes; 0 for no limit of its own */
	int init;
	int has_health;
	unsigned health_timeout_ms;
	unsigned health_retries;
	unsigned health_start_ms;
	char **hargv; /* NULL-terminated */
	int hargc;
	unsigned char after[HS_PLAN_SERVICES]; /* HS_AFTER_* for each service */
} hs_service;

typedef struct {
	int nnetworks;
	char *networks[HS_PLAN_NETWORKS];
	int nservices;
	hs_service services[HS_PLAN_SERVICES];
	int test; /* the number of the test service */
	int nvolumes;
	char *volumes[HS_PLAN_MOUNTS];
	/* storage */
	char *words[HS_PLAN_WORDS + 3 * HS_PLAN_SERVICES];
	int nwords; /* with the closing NULLs */
	int ncounted;
	hs_mount mounts[HS_PLAN_MOUNTS];
	int nmounts;
	hs_extra_host hosts[HS_PLAN_HOSTS];
	int nhosts;
} hs_plan;

typedef struct {
	const char *stage; /* plan-version, plan-byte, plan-word, plan-key, plan-order, plan-value, plan-limit, plan-service, plan-end */
	unsigned line;
} hs_plan_error;

/* Parses n bytes of text, which is changed (words are decoded in place) and must outlive the plan; text[n] must be
 * writable. 0, or -1 with *e filled in. */
int hs_plan_parse(char *text, size_t n, hs_plan *p, hs_plan_error *e);

#endif
