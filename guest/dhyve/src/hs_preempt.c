#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_preempt.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>

#define MAX_TASKS 4096u
#define STAT_MAX 1024u
#define PATH_BUF 64u

typedef struct {
	pid_t tid;
	int policy;
} task_info;

static task_info g_tasks[MAX_TASKS]; /* the latest scan, sorted by tid */
static size_t g_ntasks;
static pid_t g_prev[MAX_TASKS];      /* tids seen at the previous point, sorted */
static size_t g_nprev;
static pid_t g_demoted[MAX_TASKS];   /* tids this module demoted and has not put back */
static size_t g_ndemoted;

/* musl answers ENOSYS for sched_setscheduler and sched_getscheduler, so the system calls are made directly. */
static int sys_setscheduler(pid_t tid, int policy, int priority)
{
	struct sched_param sp;

	memset(&sp, 0, sizeof(sp));
	sp.sched_priority = priority;
	return (int)syscall(SYS_sched_setscheduler, (long)tid, (long)policy, &sp);
}

static int sys_getscheduler(pid_t tid)
{
	return (int)syscall(SYS_sched_getscheduler, (long)tid);
}

int hs_preempt_enter(void)
{
	return sys_setscheduler(0, SCHED_FIFO, 1);
}

int hs_preempt_leave(void)
{
	return sys_setscheduler(0, SCHED_OTHER, 0);
}

static int cmp_task(const void *a, const void *b)
{
	pid_t x = ((const task_info *)a)->tid;
	pid_t y = ((const task_info *)b)->tid;

	return (x > y) - (x < y);
}

static int is_number(const char *s)
{
	size_t i;

	if (s[0] == '\0')
		return 0;
	for (i = 0; s[i] != '\0'; i++)
		if (s[i] < '0' || s[i] > '9')
			return 0;
	return 1;
}

/* Parent pid from /proc/<pid>/stat: the field after the last ')' and the state letter. -1 if the task is gone. */
static int read_ppid(pid_t pid, pid_t *ppid)
{
	char path[PATH_BUF];
	char buf[STAT_MAX];
	ssize_t n;
	char *p;
	int fd;

	if (snprintf(path, sizeof(path), "/proc/%d/stat", (int)pid) < 0)
		return -1;
	fd = open(path, O_RDONLY | O_CLOEXEC);
	if (fd < 0)
		return -1;
	n = read(fd, buf, sizeof(buf) - 1);
	if (close(fd) != 0 || n <= 0)
		return -1;
	buf[n] = '\0';
	p = strrchr(buf, ')');
	if (p == NULL || p[1] != ' ' || p[2] == '\0' || p[3] != ' ')
		return -1;
	*ppid = (pid_t)strtol(p + 4, NULL, 10);
	return 0;
}

static void add_tasks_of(pid_t pid)
{
	char path[PATH_BUF];
	DIR *d;
	struct dirent *e;

	if (snprintf(path, sizeof(path), "/proc/%d/task", (int)pid) < 0)
		return;
	d = opendir(path);
	if (d == NULL)
		return; /* the process exited since the scan of /proc */
	while ((e = readdir(d)) != NULL && g_ntasks < MAX_TASKS) {
		pid_t tid;
		int policy;

		if (!is_number(e->d_name))
			continue;
		tid = (pid_t)strtol(e->d_name, NULL, 10);
		policy = sys_getscheduler(tid);
		if (policy < 0)
			continue; /* the thread exited */
		g_tasks[g_ntasks].tid = tid;
		g_tasks[g_ntasks].policy = policy;
		g_ntasks++;
	}
	closedir(d);
}

#ifdef HS_PREEMPT_SKIP /* only the Compose supervisor (hs_supervise.c): the ordinary launcher is built without it */
static const pid_t *g_skip;
static size_t g_nskip;

void hs_preempt_skip(const pid_t *pids, size_t n)
{
	g_skip = pids;
	g_nskip = n;
}

static int skipped(pid_t pid)
{
	size_t i;

	for (i = 0; i < g_nskip; i++)
		if (g_skip[i] == pid)
			return 1;
	return 0;
}
#endif

static int scan(void)
{
	DIR *d = opendir("/proc");
	struct dirent *e;
	pid_t self = getpid();

	if (d == NULL)
		return -1;
	g_ntasks = 0;
	while ((e = readdir(d)) != NULL) {
		pid_t pid;
		pid_t ppid;

		if (!is_number(e->d_name))
			continue;
		pid = (pid_t)strtol(e->d_name, NULL, 10);
		if (pid <= 2 || pid == self)
			continue;
#ifdef HS_PREEMPT_SKIP
		if (skipped(pid))
			continue;
#endif
		if (read_ppid(pid, &ppid) != 0 || ppid == 2)
			continue; /* gone, or a kernel thread */
		add_tasks_of(pid);
	}
	closedir(d);
	qsort(g_tasks, g_ntasks, sizeof(g_tasks[0]), cmp_task);
	return 0;
}

static int in_list(const pid_t *list, size_t n, pid_t tid)
{
	size_t i;

	for (i = 0; i < n; i++)
		if (list[i] == tid)
			return 1;
	return 0;
}

static int set_policy(pid_t tid, int policy)
{
	if (sys_setscheduler(tid, policy, 0) != 0 && errno != ESRCH)
		return -1;
	return 0;
}

#ifdef HS_PREEMPT_SKIP
int hs_preempt_release(void)
{
	size_t i;

	for (i = 0; i < g_ndemoted; i++) /* they stay on the list, so that a child made while they were held is put back too */
		if (set_policy(g_demoted[i], SCHED_OTHER) != 0)
			return -1;
	return 0;
}
#endif

int hs_preempt_point(const hs_point *point)
{
	size_t i;
	size_t ncand = 0;
	size_t pick;

	if (scan() != 0)
		return -1;
	/* Put back what was demoted, and any thread created since that inherited the demotion. A thread created while a
	 * demotion was active that shows SCHED_IDLE is taken to be such a child; a program that sets SCHED_IDLE on a new
	 * thread in that window gets it undone. */
	if (g_ndemoted > 0) {
		for (i = 0; i < g_ntasks; i++) {
			int mine = in_list(g_demoted, g_ndemoted, g_tasks[i].tid);
			int fresh = !in_list(g_prev, g_nprev, g_tasks[i].tid);

			if (g_tasks[i].policy == SCHED_IDLE && (mine || fresh)) {
				if (set_policy(g_tasks[i].tid, SCHED_OTHER) != 0)
					return -1;
				g_tasks[i].policy = SCHED_OTHER;
			}
		}
		g_ndemoted = 0;
	}
	if (point->demote) {
		for (i = 0; i < g_ntasks; i++)
			if (g_tasks[i].policy == SCHED_OTHER)
				ncand++; /* a thread with any other policy had it set by the program: left alone */
		if (ncand > 0) {
			size_t seen = 0;

			pick = (size_t)(point->victim % ncand);
			for (i = 0; i < g_ntasks; i++) {
				if (g_tasks[i].policy != SCHED_OTHER)
					continue;
				if (seen++ != pick)
					continue;
				if (set_policy(g_tasks[i].tid, SCHED_IDLE) != 0)
					return -1;
				g_tasks[i].policy = SCHED_IDLE;
				g_demoted[g_ndemoted++] = g_tasks[i].tid;
				break;
			}
		}
	}
	g_nprev = 0;
	for (i = 0; i < g_ntasks; i++)
		g_prev[g_nprev++] = g_tasks[i].tid;
	return 0;
}
