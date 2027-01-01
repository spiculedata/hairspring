#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_box.h"

#include "hs_compose.h"
#include "hs_copy.h"
#include "hs_filter.h"
#include "hs_net.h"
#include "hs_preempt.h"
#include "hs_root.h"
#include "hs_seedfile.h"

#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#include <linux/capability.h>

/* The new mount calls. musl has no functions for them, and its sys/mount.h cannot be used together with the kernel's header. */
#ifndef SYS_open_tree
#define SYS_open_tree 428
#define SYS_move_mount 429
#endif
#ifndef SYS_mount_setattr
#define SYS_mount_setattr 442
#endif
#define TREE_CLONE 1u
#define MOVE_FROM_FD 0x04u
#define MOVE_TO_LINKS 0x10u
#define ATTR_RDONLY 1u
#define ATTR_NODEV 4u
struct attr_change {
	uint64_t set;
	uint64_t clear;
	uint64_t propagation;
	uint64_t userns_fd;
};

#define FD_SCAN_MAX 1024
#define OPEN_FILES_SOFT 1024
#define OPEN_FILES_HARD 524288
static const char DEFAULT_PATH[] = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/* The rights a container has when nothing else is asked for, but one: CAP_MKNOD. A container has it together with a list of the
 * devices that can be opened. There is no such list here, and who can make the serial line's device can write our lines and stop them.
 * For the same reason no file system of a box but its own /dev can hold a device that works. */
static const int KEEP_CAPS[] = {CAP_CHOWN, CAP_DAC_OVERRIDE, CAP_FSETID, CAP_FOWNER, CAP_NET_RAW, CAP_SETGID, CAP_SETUID,
				CAP_SETFCAP, CAP_SETPCAP, CAP_NET_BIND_SERVICE, CAP_SYS_CHROOT, CAP_KILL, CAP_AUDIT_WRITE};
#define NKEEP (sizeof(KEEP_CAPS) / sizeof(KEEP_CAPS[0]))

/* ---- words to the supervisor ---- */

static void tell(int fd, const char *stage, int err)
{
	hs_word w;

	memset(&w, 0, sizeof(w));
	(void)snprintf(w.stage, sizeof(w.stage), "%s", stage);
	w.err = err;
	if (write(fd, &w, sizeof(w)) != (ssize_t)sizeof(w))
		_exit(125);
}

static void __attribute__((noreturn)) give_up(const hs_box *b, const char *stage)
{
	tell(b->word_fd, stage, errno);
	_exit(126);
}

static void wait_go(const hs_box *b, hs_go *go)
{
	ssize_t n;

	do {
		n = read(b->go_fd, go, sizeof(*go));
	} while (n < 0 && errno == EINTR);
	if (n != (ssize_t)sizeof(*go))
		_exit(125); /* the supervisor is gone */
}

/* ---- small file helpers ---- */

static int make_dirs(const char *path)
{
	char buf[HS_PLAN_PATH_MAX + 1];
	char *c;

	(void)snprintf(buf, sizeof(buf), "%s", path);
	for (c = buf + 1;; c++) {
		if (*c == '/' || *c == '\0') {
			char was = *c;

			*c = '\0';
			if (mkdir(buf, 0755) != 0 && errno != EEXIST)
				return -1;
			*c = was;
			if (was == '\0')
				return 0;
		}
	}
}

static int write_text(const char *path, const char *text)
{
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
	size_t n = strlen(text);
	int bad;

	if (fd < 0)
		return -1;
	bad = write(fd, text, n) != (ssize_t)n;
	return close(fd) != 0 || bad ? -1 : 0;
}

static int set_kernel(const char *path, const char *text)
{
	int fd = open(path, O_WRONLY | O_CLOEXEC);
	ssize_t n;

	if (fd < 0)
		return errno == ENOENT ? 0 : -1; /* a kernel without that part has nothing to set */
	n = write(fd, text, strlen(text));
	return close(fd) != 0 || n < 0 ? -1 : 0;
}

/* ---- in the supervisor ---- */

static int word(hs_word *w, const char *stage)
{
	(void)snprintf(w->stage, sizeof(w->stage), "%s", stage);
	w->err = errno;
	return -1;
}

static int own_files(const hs_plan *p, int n)
{
	const hs_service *s = &p->services[n];
	char path[128];
	char text[HS_PLAN_HOSTNAME_MAX + 2];
	FILE *f;
	int i;

	(void)snprintf(path, sizeof(path), HS_RUN "/s%d/hosts", n);
	f = fopen(path, "we");
	if (f == NULL)
		return -1;
	hs_hosts_write(f, p, n);
	if (fclose(f) != 0)
		return -1;
	(void)snprintf(path, sizeof(path), HS_RUN "/s%d/hostname", n);
	(void)snprintf(text, sizeof(text), "%s\n", s->hostname);
	if (write_text(path, text) != 0)
		return -1;
	/* There is no name server. A name that is not in the hosts file is asked for once, on loopback, where nobody answers. */
	(void)snprintf(path, sizeof(path), HS_RUN "/s%d/resolv", n);
	if (write_text(path, "nameserver 127.0.0.1\noptions timeout:1 attempts:1\n") != 0)
		return -1;
	for (i = 0; i < s->nmounts; i++) {
		char from[128];

		if (s->mounts[i].kind != HS_MOUNT_FILE)
			continue;
		(void)snprintf(from, sizeof(from), HS_TREES "/files/%d", s->mounts[i].source);
		(void)snprintf(path, sizeof(path), HS_RUN "/s%d/f%d", n, i);
		if (hs_copy_file(from, path, s->mounts[i].uid, s->mounts[i].gid, s->mounts[i].mode) != 0)
			return -1;
	}
	return 0;
}

#define CONTROLLERS "/sys/fs/cgroup/cgroup.controllers"
#define CONTROLLERS_SAID HS_RUN "/controllers"

/* What a box reads as its cgroup.controllers. The guest has `memory` and `pids` only (see the supervisor), but a Java machine takes no
 * notice of a memory limit unless `cpuset` and `cpu` are named too. Their own files are not there, which reads as no limit: true. */
int hs_box_shared(void)
{
	return write_text(CONTROLLERS_SAID, "cpuset cpu memory pids\n");
}

int hs_box_prepare(const hs_plan *p, int n, hs_word *w)
{
	const hs_service *s = &p->services[n];
	static const char *const PARTS[] = {"", "/up", "/work", "/root"};
	char image[64];
	char up[64];
	char path[64];
	char opts[320];
	struct stat st;
	size_t i;

	for (i = 0; i < sizeof(PARTS) / sizeof(PARTS[0]); i++) {
		(void)snprintf(path, sizeof(path), HS_RUN "/s%d%s", n, PARTS[i]);
		if (mkdir(path, 0755) != 0)
			return word(w, "box-folder");
	}
	for (i = 0; i < (size_t)s->nmounts; i++) {
		if (s->mounts[i].kind != HS_MOUNT_VOLUME)
			continue;
		(void)snprintf(path, sizeof(path), HS_RUN "/v%d", s->mounts[i].source);
		if (mkdir(path, 0755) != 0 && errno != EEXIST)
			return word(w, "box-folder");
	}
	/* The root folder of the joined tree shows the owner and mode of the upper one. */
	(void)snprintf(image, sizeof(image), HS_TREES "/images/%d", s->image);
	(void)snprintf(up, sizeof(up), HS_RUN "/s%d/up", n);
	if (stat(image, &st) != 0 || chown(up, st.st_uid, st.st_gid) != 0 || chmod(up, st.st_mode & 07777) != 0)
		return word(w, "image");
	(void)snprintf(opts, sizeof(opts), "lowerdir=%s,upperdir=%s,workdir=" HS_RUN "/s%d/work,index=off,metacopy=off,redirect_dir=off,uuid=null",
		       image, up, n);
	(void)snprintf(path, sizeof(path), HS_RUN "/s%d/root", n);
	if (mount("overlay", path, "overlay", MS_NODEV, opts) != 0)
		return word(w, "overlay");
	return own_files(p, n) != 0 ? word(w, "box-files") : 0;
}

/* ---- in the new process: the file system ---- */

static int tree_fd(const char *path)
{
	return (int)syscall(SYS_open_tree, AT_FDCWD, path, TREE_CLONE | (unsigned)O_CLOEXEC);
}

static int set_attr(int fd, const char *path, uint64_t what)
{
	struct attr_change a;

	memset(&a, 0, sizeof(a));
	a.set = what;
	return (int)syscall(SYS_mount_setattr, fd, path, path[0] == '\0' ? (unsigned)AT_EMPTY_PATH : 0u, &a, sizeof(a));
}

static int make_readonly(int fd, const char *path)
{
	return set_attr(fd, path, ATTR_RDONLY);
}

/* Where a path leads when its last part is a link to something that is not there, as an image's /etc/resolv.conf often is. */
static int follow_dangling(char *path, size_t cap)
{
	char to[HS_PLAN_PATH_MAX + 1];
	char *slash;
	int links;
	ssize_t n;

	for (links = 0; links < 40; links++) {
		n = readlink(path, to, sizeof(to) - 1);
		if (n < 0)
			return errno == EINVAL || errno == ENOENT ? 0 : -1;
		to[n] = '\0';
		slash = strrchr(path, '/');
		if (to[0] == '/')
			slash = path;
		else
			slash++;
		if (snprintf(slash, cap - (size_t)(slash - path), "%s", to) >= (int)(cap - (size_t)(slash - path))) {
			errno = ENAMETOOLONG;
			return -1;
		}
	}
	errno = ELOOP;
	return -1;
}

/* Makes what a mount goes on, if the image does not have it: a folder, or an empty file. */
static int make_target(const char *path, int is_dir)
{
	char target[HS_PLAN_PATH_MAX + 1];
	char dir[HS_PLAN_PATH_MAX + 1];
	struct stat st;
	char *slash;
	int fd;

	if (stat(path, &st) == 0)
		return 0;
	(void)snprintf(target, sizeof(target), "%s", path);
	if (follow_dangling(target, sizeof(target)) != 0)
		return -1;
	if (is_dir)
		return make_dirs(target);
	(void)snprintf(dir, sizeof(dir), "%s", target);
	slash = strrchr(dir, '/');
	if (slash != dir) {
		*slash = '\0';
		if (make_dirs(dir) != 0)
			return -1;
	}
	fd = open(target, O_WRONLY | O_CREAT | O_CLOEXEC, 0644);
	return fd < 0 ? -1 : close(fd);
}

/* Puts the tree behind fd at path, which is looked up in the box, links and all. */
static int attach(int fd, const char *path, int readonly)
{
	struct stat st;

	if (fstat(fd, &st) != 0 || make_target(path, S_ISDIR(st.st_mode)) != 0)
		return -1;
	if (set_attr(fd, "", ATTR_NODEV | (readonly ? ATTR_RDONLY : 0u)) != 0)
		return -1;
	if (syscall(SYS_move_mount, fd, "", AT_FDCWD, path, MOVE_FROM_FD | MOVE_TO_LINKS) != 0)
		return -1;
	return close(fd);
}

/* A volume used for the first time starts with what the image has at that place. */
static int fill_volume(int volume, const char *path)
{
	int from = open(path, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
	int rc;

	if (from < 0)
		return errno == ENOENT ? 0 : -1;
	rc = hs_copy_tree(from, volume);
	(void)close(from);
	return rc;
}

static int depth_of(const char *path)
{
	int n = 0;

	for (; *path != '\0'; path++)
		n += path[0] == '/' && path[1] != '/' && path[1] != '\0';
	return n;
}

typedef struct {
	int fd;     /* the tree to attach; -1 for a tmpfs */
	int volume; /* the volume's own folder while it still has to be filled, or -1 */
} source;

static source g_sources[HS_PLAN_MOUNTS];
static int g_own[3];
static int g_controllers;
static int g_seed_folder;
static const char *const OWN_FROM[3] = {"hosts", "hostname", "resolv"};
static const char *const OWN_TO[3] = {"/etc/hosts", "/etc/hostname", "/etc/resolv.conf"};

/* Opens everything that comes from outside, while outside can still be seen. */
static void open_sources(const hs_box *b)
{
	const hs_service *s = &b->plan->services[b->n];
	char path[128];
	int i;

	g_controllers = tree_fd(CONTROLLERS_SAID);
	g_seed_folder = tree_fd(HS_BOX_SEED);
	if (g_controllers < 0 || g_seed_folder < 0)
		give_up(b, "box-source");
	for (i = 0; i < 3; i++) {
		(void)snprintf(path, sizeof(path), HS_RUN "/s%d/%s", b->n, OWN_FROM[i]);
		g_own[i] = tree_fd(path);
		if (g_own[i] < 0)
			give_up(b, "box-source");
	}
	for (i = 0; i < s->nmounts; i++) {
		const hs_mount *m = &s->mounts[i];

		g_sources[i].fd = -1;
		g_sources[i].volume = -1;
		if (m->kind == HS_MOUNT_TMPFS)
			continue;
		if (m->kind == HS_MOUNT_VOLUME)
			(void)snprintf(path, sizeof(path), HS_RUN "/v%d", m->source);
		else if (m->kind == HS_MOUNT_BIND)
			(void)snprintf(path, sizeof(path), HS_TREES "/binds/%d", m->source);
		else
			(void)snprintf(path, sizeof(path), HS_RUN "/s%d/f%d", b->n, i);
		g_sources[i].fd = tree_fd(path);
		if (g_sources[i].fd < 0)
			give_up(b, "box-source");
		if (m->kind == HS_MOUNT_VOLUME && !b->volume_used[m->source]) {
			g_sources[i].volume = open(path, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
			if (g_sources[i].volume < 0)
				give_up(b, "box-source");
		}
	}
}

/* The box's root becomes `/`. The guest's first root cannot be given up with pivot_root, so the box's is moved over it. */
static void enter_root(const hs_box *b)
{
	char path[64];

	(void)snprintf(path, sizeof(path), HS_RUN "/s%d/root", b->n);
	if (chdir(path) != 0 || mount(".", "/", NULL, MS_MOVE, NULL) != 0 || chroot(".") != 0 || chdir("/") != 0)
		give_up(b, "box-root");
}

/* Before anything is mounted: what a volume starts with is the image's own, also when the volume lies below another mount. */
static void fill_volumes(const hs_box *b)
{
	const hs_service *s = &b->plan->services[b->n];
	unsigned char filled[HS_PLAN_MOUNTS] = {0};
	int i;

	for (i = 0; i < s->nmounts; i++) {
		const hs_mount *m = &s->mounts[i];

		if (g_sources[i].volume < 0)
			continue;
		if (!filled[m->source] && fill_volume(g_sources[i].volume, m->path) != 0)
			give_up(b, "volume-copy");
		filled[m->source] = 1;
		(void)close(g_sources[i].volume);
	}
}

static void mount_all(const hs_box *b)
{
	const hs_service *s = &b->plan->services[b->n];
	int depth;
	int left = s->nmounts;
	int i;
	int k;

	for (depth = 1; left > 0; depth++) /* the outer ones first, whatever the order of the plan */
		for (i = 0; i < s->nmounts; i++) {
			const hs_mount *m = &s->mounts[i];

			if (depth_of(m->path) != depth)
				continue;
			left--;
			if (m->kind == HS_MOUNT_TMPFS) {
				char opts[64];
				int o = snprintf(opts, sizeof(opts), "mode=%o", m->mode);

				if (m->size != 0)
					(void)snprintf(opts + o, sizeof(opts) - (size_t)o, ",size=%llu", m->size);
				if (make_target(m->path, 1) != 0 ||
				    mount("tmpfs", m->path, "tmpfs", MS_NOSUID | MS_NODEV | MS_NOEXEC, opts) != 0)
					give_up(b, "tmpfs");
				continue;
			}
			if (attach(g_sources[i].fd, m->path, m->readonly) != 0)
				give_up(b, m->kind == HS_MOUNT_VOLUME ? "volume" : m->kind == HS_MOUNT_BIND ? "bind" : "file");
		}
	/* The box's own hosts file and the like, on top of whatever the plan put on /etc, so that no service sees another's. Only what the
	 * plan puts at that very place stays. */
	for (k = 0; k < 3; k++) {
		for (i = 0; i < s->nmounts && strcmp(s->mounts[i].path, OWN_TO[k]) != 0; i++)
			;
		if (i < s->nmounts)
			(void)close(g_own[k]);
		else if (attach(g_own[k], OWN_TO[k], 0) != 0)
			give_up(b, errno == EROFS ? "etc-readonly" : "box-names"); /* a read-only mount on /etc without a file to put it on */
	}
	/* On top of a /run of the plan. The folder and not the file: the file is replaced, and a mount would hold on to the old one. */
	if (attach(g_seed_folder, HS_SEEDFILE_DIR, 1) != 0)
		give_up(b, errno == EROFS ? "run-readonly" : "seed-file");
	for (i = 0; i < s->nmounts; i++) /* last: a mount below one of these needs its folder made first */
		if (s->mounts[i].kind == HS_MOUNT_TMPFS && s->mounts[i].readonly && make_readonly(AT_FDCWD, s->mounts[i].path) != 0)
			give_up(b, "tmpfs");
}

/* As in a container: the kernel's settings can be read, not changed. */
static int protect_proc(void)
{
	static const char *const PATHS[] = {"/proc/sys", "/proc/sysrq-trigger", "/proc/irq", "/proc/bus", "/proc/fs", "/proc/dynamic_debug/control"};
	size_t i;

	for (i = 0; i < sizeof(PATHS) / sizeof(PATHS[0]); i++) {
		if (mount(PATHS[i], PATHS[i], NULL, MS_BIND, NULL) != 0) {
			if (errno == ENOENT)
				continue;
			return -1;
		}
		if (make_readonly(AT_FDCWD, PATHS[i]) != 0)
			return -1;
	}
	return 0;
}

static int box_network(const hs_box *b)
{
	const hs_service *s = &b->plan->services[b->n];
	int i;

	/* A new namespace starts with the kernel's own settings, so they are made here, before a cable is up: no forwarding, and no IPv6
	 * but ::1 on loopback, as in a container. A service may listen on low ports and use ping whoever it runs as, also as in a
	 * container. */
	if (set_kernel("/proc/sys/net/ipv6/conf/all/disable_ipv6", "1") != 0 ||
	    set_kernel("/proc/sys/net/ipv6/conf/default/disable_ipv6", "1") != 0 ||
	    set_kernel("/proc/sys/net/ipv6/conf/lo/disable_ipv6", "0") != 0 || set_kernel("/proc/sys/net/ipv4/ip_forward", "0") != 0 ||
	    set_kernel("/proc/sys/net/ipv4/ip_unprivileged_port_start", "0") != 0 ||
	    set_kernel("/proc/sys/net/ipv4/ping_group_range", "0 2147483647") != 0)
		return -1;
	for (i = 0; i < s->nnets; i++)
		if (hs_net_address(s->nets[i].network, b->n, i) != 0)
			return -1;
	return 0;
}

/* ---- in the new process: the program ---- */

static char *g_env[HS_PLAN_WORDS + 8];
static char g_home[HS_PLAN_PATH_MAX + 8];
static char g_hostname[HS_PLAN_HOSTNAME_MAX + 16];
static char g_seed[48];

static char *value_of(char *const *env, const char *name)
{
	size_t n = strlen(name);

	for (; *env != NULL; env++)
		if (strncmp(*env, name, n) == 0 && (*env)[n] == '=')
			return *env + n + 1;
	return NULL;
}

/* The home folder of uid in the box's own /etc/passwd, or `/`. */
static void find_home(unsigned uid)
{
	char line[1024];
	FILE *f = fopen("/etc/passwd", "re");

	(void)snprintf(g_home, sizeof(g_home), "HOME=/");
	if (f == NULL)
		return;
	while (fgets(line, sizeof(line), f) != NULL) {
		char *field[7];
		char *c = line;
		int n = 0;

		line[strcspn(line, "\n")] = '\0';
		while (c != NULL && n < 7)
			field[n++] = strsep(&c, ":");
		if (n >= 6 && field[2][0] >= '0' && field[2][0] <= '9' && strtoul(field[2], NULL, 10) == uid && field[5][0] == '/') {
			(void)snprintf(g_home, sizeof(g_home), "HOME=%s", field[5]);
			break;
		}
	}
	(void)fclose(f);
}

static void build_env(const hs_service *s, const char *seed)
{
	size_t o = 0;
	int i;

	for (i = 0; i < s->envc; i++)
		if (!s->is_test || (strncmp(s->env[i], "HAIRSPRING_SEED=", 16) != 0 && strncmp(s->env[i], "HAIRSPRING_PROC=", 16) != 0))
			g_env[o++] = s->env[i];
	g_env[o] = NULL;
	if (value_of(g_env, "PATH") == NULL) {
		static char path[sizeof(DEFAULT_PATH) + 5];

		(void)snprintf(path, sizeof(path), "PATH=%s", DEFAULT_PATH);
		g_env[o++] = path;
	}
	if (value_of(s->env, "HOSTNAME") == NULL) {
		(void)snprintf(g_hostname, sizeof(g_hostname), "HOSTNAME=%s", s->hostname);
		g_env[o++] = g_hostname;
	}
	if (value_of(s->env, "HOME") == NULL) {
		find_home(s->uid);
		g_env[o++] = g_home;
	}
	if (s->is_test) {
		(void)snprintf(g_seed, sizeof(g_seed), "HAIRSPRING_SEED=%.20s", seed);
		g_env[o++] = g_seed;
		g_env[o++] = (char *)"HAIRSPRING_PROC=p1";
	}
	g_env[o] = NULL;
}

/* Finds the program as a shell would, in the PATH of the service. 0, or -1 with errno set. */
static int find_program(const char *name, char *out, size_t cap)
{
	const char *path = value_of(g_env, "PATH");
	int err = ENOENT;
	struct stat st;

	if (strchr(name, '/') != NULL) {
		if (snprintf(out, cap, "%s", name) >= (int)cap) {
			errno = ENAMETOOLONG;
			return -1;
		}
		if (stat(out, &st) != 0)
			return -1;
		errno = EACCES;
		return S_ISREG(st.st_mode) && (st.st_mode & 0111) != 0 ? 0 : -1;
	}
	while (path != NULL && *path != '\0') {
		size_t n = strcspn(path, ":");

		if (snprintf(out, cap, "%.*s/%s", n == 0 ? 1 : (int)n, n == 0 ? "." : path, name) < (int)cap && stat(out, &st) == 0) {
			if (S_ISREG(st.st_mode) && (st.st_mode & 0111) != 0)
				return 0;
			err = EACCES;
		}
		path += n;
		path += *path == ':';
	}
	errno = err;
	return -1;
}

static int limit_rights(unsigned uid)
{
	struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0};
	struct __user_cap_data_struct d[2];
	uint64_t keep = 0;
	size_t i;
	int c;

	for (i = 0; i < NKEEP; i++)
		keep |= 1ull << KEEP_CAPS[i];
	for (c = 0; prctl(PR_CAPBSET_READ, c, 0, 0, 0) >= 0; c++)
		if (!(keep >> c & 1) && prctl(PR_CAPBSET_DROP, c, 0, 0, 0) != 0)
			return -1;
	if (setresuid(uid, uid, uid) != 0)
		return -1;
	if (uid != 0)
		return 0; /* the change of user took every right away */
	memset(d, 0, sizeof(d));
	for (i = 0; i < 2; i++)
		d[i].effective = d[i].permitted = (uint32_t)(keep >> (32 * i));
	return (int)syscall(SYS_capset, &h, d);
}

/* The last steps, the same for a service's program and for its health check. */
static void __attribute__((noreturn)) run_program(const hs_box *b, char **argv)
{
	const hs_service *s = &b->plan->services[b->n];
	struct rlimit files = {OPEN_FILES_SOFT, OPEN_FILES_HARD};
	static char program[HS_PLAN_PATH_MAX * 2];
	gid_t groups[HS_PLAN_GROUPS + 1];
	int null = open("/dev/null", O_RDONLY | O_CLOEXEC);
	int i;

	if (chdir(s->cwd) != 0)
		give_up(b, "cwd");
	if (find_program(argv[0], program, sizeof(program)) != 0)
		give_up(b, "exec");
	/* A program that is not root may open its own /dev/stdout only when the pipe is its own. */
	if (null < 0 || fchown(b->out_fd, s->uid, s->gid) != 0 || fchown(b->err_fd, s->uid, s->gid) != 0 || dup2(null, 0) < 0 ||
	    dup2(b->out_fd, 1) < 0 || dup2(b->err_fd, 2) < 0)
		give_up(b, "dup");
	if (setrlimit(RLIMIT_NOFILE, &files) != 0)
		give_up(b, "limits");
	if (hs_preempt_leave() != 0)
		give_up(b, "sched");
	/* The supervisor ignores SIGPIPE, and a program would inherit that. */
	if (signal(SIGPIPE, SIG_DFL) == SIG_ERR || sigprocmask(SIG_SETMASK, b->mask, NULL) != 0)
		give_up(b, "mask");
	umask(022);
	groups[0] = s->gid;
	for (i = 0; i < s->ngroups; i++)
		groups[i + 1] = s->groups[i];
	if (setgroups((size_t)s->ngroups + 1, groups) != 0 || setresgid(s->gid, s->gid, s->gid) != 0)
		give_up(b, "user");
	if (hs_filter_calls() != 0 || limit_rights(s->uid) != 0)
		give_up(b, "rights");
	execve(program, argv, g_env);
	give_up(b, "exec");
}

/* `init: true`: a first process that only starts the program, passes signals on and collects what is left behind. */
static pid_t g_program;

static void pass_on(int sig)
{
	if (g_program > 0)
		(void)kill(g_program, sig);
}

static void __attribute__((noreturn)) be_init(const hs_box *b, char **argv)
{
	static const int PASS[] = {SIGTERM, SIGINT, SIGHUP, SIGQUIT, SIGUSR1, SIGUSR2};
	struct sigaction sa;
	size_t i;
	int fd;

	g_program = fork();
	if (g_program < 0)
		give_up(b, "fork");
	if (g_program == 0) {
		if (setsid() < 0)
			give_up(b, "session");
		run_program(b, argv);
	}
	memset(&sa, 0, sizeof(sa));
	sa.sa_handler = pass_on;
	for (i = 0; i < sizeof(PASS) / sizeof(PASS[0]); i++)
		if (sigaction(PASS[i], &sa, NULL) != 0)
			_exit(125);
	if (hs_preempt_leave() != 0 || sigprocmask(SIG_SETMASK, b->mask, NULL) != 0)
		_exit(125);
	for (fd = 0; fd < FD_SCAN_MAX; fd++) /* the program's pipes end when the program does */
		if (fd != b->end_fd)
			(void)close(fd);
	if (hs_filter_calls() != 0 || limit_rights(0) != 0)
		_exit(125);
	for (;;) {
		int status;
		pid_t w = wait(&status);

		if (w == g_program && write(b->end_fd, &status, sizeof(status)) != (ssize_t)sizeof(status))
			_exit(125);
		if (w == g_program)
			_exit(WIFSIGNALED(status) ? 128 + WTERMSIG(status) : WEXITSTATUS(status));
		if (w < 0 && errno != EINTR)
			_exit(125);
	}
}

/* Lets go of all that is the supervisor's, but for its console on 0 to 2, which run_program replaces. */
static void close_others(const hs_box *b)
{
	int fd;

	for (fd = 3; fd < FD_SCAN_MAX; fd++)
		if (fd != b->go_fd && fd != b->word_fd && fd != b->out_fd && fd != b->err_fd && fd != b->end_fd)
			(void)close(fd);
}

/* Leaves the supervisor's protection from memory kills, joins the service's cgroup and lets go of what it does not need. */
static void join(const hs_box *b)
{
	char path[64];

	if (set_kernel("/proc/self/oom_score_adj", "0") != 0)
		give_up(b, "oom-score");
	(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/cgroup.procs", b->n);
	if (set_kernel(path, "0") != 0 || unshare(CLONE_NEWCGROUP) != 0)
		give_up(b, "cgroup");
	close_others(b);
}

/* The test writes to the one and reads from the other. Whoever runs in this service may. */
static int make_ask_pipes(void)
{
	return mkdir("/dev/hs", 0755) != 0 || chmod("/dev/hs", 0755) != 0 || mkfifo(HS_ASK_PIPE, 0222) != 0 || chmod(HS_ASK_PIPE, 0222) != 0 ||
	       mkfifo(HS_ASK_DONE_PIPE, 0444) != 0 || chmod(HS_ASK_DONE_PIPE, 0444) != 0;
}

void hs_box_child(const hs_box *b)
{
	const hs_service *s = &b->plan->services[b->n];
	static char program[HS_PLAN_PATH_MAX * 2];
	hs_fail f;
	hs_go go;
	struct stat st;
	int had_tmp;

	join(b);
	wait_go(b, &go); /* the cables are there */
	if (setsid() < 0)
		give_up(b, "session");
	if (sethostname(s->hostname, strlen(s->hostname)) != 0)
		give_up(b, "hostname");
	if (mount(NULL, "/", NULL, MS_REC | MS_PRIVATE, NULL) != 0)
		give_up(b, "box-private");
	open_sources(b);
	enter_root(b);
	had_tmp = lstat("/tmp", &st) == 0;
	fill_volumes(b);
	if (hs_root_mounts(&f) != 0) {
		errno = f.err;
		give_up(b, f.stage);
	}
	if (b->asks && make_ask_pipes() != 0)
		give_up(b, "ask-pipes");
	/* Its own part of the cgroup tree and nothing above it, read only: programs such as a Java machine read their memory limit there. */
	if (mount("cgroup2", "/sys/fs/cgroup", "cgroup2", MS_NOSUID | MS_NODEV | MS_NOEXEC | MS_RDONLY, NULL) != 0 ||
	    attach(g_controllers, CONTROLLERS, 1) != 0)
		give_up(b, "cgroup-mount");
	if (!had_tmp && rmdir("/tmp") != 0) /* an image without /tmp has none in a container either */
		give_up(b, "tmp");
	if (box_network(b) != 0)
		give_up(b, "address");
	mount_all(b);
	if (make_dirs(s->cwd) != 0 && errno != EROFS)
		give_up(b, "cwd");
	if (s->readonly && make_readonly(AT_FDCWD, "/") != 0)
		give_up(b, "readonly");
	if (protect_proc() != 0)
		give_up(b, "proc");
	build_env(s, "");
	if (chdir(s->cwd) != 0)
		give_up(b, "cwd");
	if (find_program(s->argv[0], program, sizeof(program)) != 0)
		give_up(b, "exec"); /* said before the machine is saved, for the test service too */
	tell(b->word_fd, "", 0);
	wait_go(b, &go);
	go.seed[sizeof(go.seed) - 1] = '\0';
	build_env(s, go.seed);
	if (s->init)
		be_init(b, s->argv);
	run_program(b, s->argv);
}

void hs_box_health_child(const hs_box *b, pid_t service)
{
	static const struct {
		const char *name;
		int flag;
	} SPACES[] = {{"cgroup", CLONE_NEWCGROUP}, {"net", CLONE_NEWNET}, {"uts", CLONE_NEWUTS}, {"ipc", CLONE_NEWIPC}, {"mnt", CLONE_NEWNS}};
	const hs_service *s = &b->plan->services[b->n];
	int fd[5];
	size_t i;

	for (i = 0; i < 5; i++) { /* all of them first: after the last one the supervisor's /proc is gone */
		char path[64];

		(void)snprintf(path, sizeof(path), "/proc/%d/ns/%s", (int)service, SPACES[i].name);
		fd[i] = open(path, O_RDONLY | O_CLOEXEC);
		if (fd[i] < 0)
			give_up(b, "enter");
	}
	if (set_kernel("/proc/self/oom_score_adj", "0") != 0)
		give_up(b, "enter");
	{
		char path[64];

		(void)snprintf(path, sizeof(path), HS_CGROUPS "/s%d/cgroup.procs", b->n);
		if (set_kernel(path, "0") != 0)
			give_up(b, "enter");
	}
	for (i = 0; i < 5; i++)
		if (setns(fd[i], SPACES[i].flag) != 0)
			give_up(b, "enter");
	close_others(b); /* before any right is dropped: from then on the service could look into this process */
	if (setsid() < 0)
		give_up(b, "enter");
	build_env(s, "");
	run_program(b, s->hargv);
}
