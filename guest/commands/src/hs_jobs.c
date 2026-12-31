#include "hs_jobs.h"

#include <errno.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/select.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define NS_PER_S 1000000000LL
#define LINE_MAX_BYTES 1024
#define LONGEST_WAIT_NS (3600 * NS_PER_S) /* the caller asks again; a system may refuse a longer one */
#define CANNOT_START 127

static volatile sig_atomic_t g_stop;

static void on_child(int sig)
{
	(void)sig;
}

static void on_stop(int sig)
{
	(void)sig;
	g_stop = 1;
}

int hs_jobs_told_to_stop(void)
{
	return g_stop;
}

int64_t hs_now_ns(void)
{
	struct timespec t;

	(void)clock_gettime(CLOCK_MONOTONIC, &t);
	return (int64_t)t.tv_sec * NS_PER_S + t.tv_nsec;
}

void hs_say(const hs_jobs *j, const char *format, ...)
{
	char line[LINE_MAX_BYTES];
	va_list args;
	int n = snprintf(line, sizeof(line), "hs-run: %lld ms: ", (long long)((hs_now_ns() - j->began_ns) / 1000000));

	va_start(args, format);
	n += vsnprintf(line + n, sizeof(line) - (size_t)n, format, args);
	va_end(args);
	if (n > (int)sizeof(line) - 2)
		n = (int)sizeof(line) - 2;
	line[n] = '\n';
	if (write(STDOUT_FILENO, line, (size_t)n + 1) < 0)
		return; /* nobody reads it */
}

static int catch_signal(int sig, void (*handler)(int))
{
	struct sigaction a;

	memset(&a, 0, sizeof(a));
	a.sa_handler = handler;
	return sigaction(sig, &a, NULL);
}

int hs_jobs_open(hs_jobs *j)
{
	sigset_t held;

	memset(j->job, 0, sizeof(j->job));
	j->began_ns = hs_now_ns();
	/* They come only while hs_jobs_wait waits, so none is missed between a look and the wait. */
	(void)sigemptyset(&held);
	(void)sigaddset(&held, SIGCHLD);
	(void)sigaddset(&held, SIGTERM);
	(void)sigaddset(&held, SIGINT);
	if (sigprocmask(SIG_BLOCK, &held, &j->waiting) != 0)
		return -1;
	(void)sigdelset(&j->waiting, SIGCHLD);
	(void)sigdelset(&j->waiting, SIGTERM);
	(void)sigdelset(&j->waiting, SIGINT);
	return catch_signal(SIGCHLD, on_child) | catch_signal(SIGTERM, on_stop) | catch_signal(SIGINT, on_stop);
}

/* A new empty file, in the first folder that takes one: a service's own files may be read-only. Without one the command runs all the
 * same, and hs-choose says why it cannot choose. */
static void open_choices(char *path)
{
	const char *folders[] = {getenv("TMPDIR"), "/tmp", "/dev/shm"};

	for (size_t i = 0; i < sizeof(folders) / sizeof(folders[0]); i++) {
		int fd = -1;

		if (folders[i] != NULL &&
		    snprintf(path, HS_CHOICES_PATH, "%s/hs-choices.XXXXXX", folders[i]) < HS_CHOICES_PATH)
			fd = mkstemp(path);
		if (fd >= 0) {
			(void)fchmod(fd, 0666); /* the command may go on as another user */
			(void)close(fd);
			return;
		}
	}
	path[0] = '\0';
}

static void become(const hs_jobs *j, const hs_command *c, uint64_t start, const char *choices)
{
	char number[24];

	(void)setpgid(0, 0);
	(void)signal(SIGCHLD, SIG_DFL);
	(void)signal(SIGTERM, SIG_DFL);
	(void)signal(SIGINT, SIG_DFL);
	(void)sigprocmask(SIG_SETMASK, &j->waiting, NULL);
	(void)snprintf(number, sizeof(number), "%llu", (unsigned long long)start);
	(void)setenv("HAIRSPRING_COMMAND", c->name, 1);
	(void)setenv("HAIRSPRING_START", number, 1);
	if (j->number_in != NULL)
		(void)setenv(j->number_in, number, 1);
	if (choices[0] != '\0')
		(void)setenv("HAIRSPRING_CHOICES", choices, 1);
	else
		(void)unsetenv("HAIRSPRING_CHOICES");
	if (c->is_file)
		(void)execl(c->name, c->name, (char *)NULL);
	else
		(void)execl("/bin/sh", "sh", "-c", c->name, (char *)NULL);
	(void)dprintf(STDERR_FILENO, "hs-run: cannot run %s: %s\n", c->name, strerror(errno));
	_exit(CANNOT_START);
}

int hs_jobs_start(hs_jobs *j, unsigned place, const hs_command *c, uint64_t start)
{
	hs_job job = {.command = c, .start = start};

	open_choices(job.choices);
	hs_say(j, "start %s `%s` #%llu", hs_kind_name(c->kind), c->name, (unsigned long long)start);
	job.pid = fork();
	if (job.pid < 0)
		return -1;
	if (job.pid == 0)
		become(j, c, start, job.choices);
	(void)setpgid(job.pid, job.pid); /* the child does it too: whichever is first */
	j->job[place] = job;
	return 0;
}

const char *hs_ending(int status, char *text, size_t len)
{
	if (WIFSIGNALED(status))
		(void)snprintf(text, len, "signal %d", WTERMSIG(status));
	else
		(void)snprintf(text, len, "exit code %d", WEXITSTATUS(status));
	return text;
}

static void note_end(hs_jobs *j, pid_t pid, int status)
{
	char how[32];

	for (unsigned i = 0; i < HS_MAX_JOBS; i++) {
		hs_job *job = &j->job[i];

		if (job->pid != pid || job->ended)
			continue;
		job->ended = 1;
		job->status = status;
		/* What it left behind in its group ends with it, so that the next command starts from the same state. */
		(void)kill(-pid, SIGKILL);
		if (job->choices[0] != '\0')
			(void)unlink(job->choices);
		hs_say(j, "end %s `%s` #%llu: %s", hs_kind_name(job->command->kind), job->command->name,
		       (unsigned long long)job->start, job->killed ? "stopped by hs-run" : hs_ending(status, how, sizeof(how)));
	}
}

void hs_jobs_wait(hs_jobs *j, int64_t until_ns)
{
	int64_t left = until_ns - hs_now_ns();
	int status, found = 0;
	struct timespec t;
	pid_t pid;

	while ((pid = waitpid(-1, &status, WNOHANG)) > 0) {
		note_end(j, pid, status);
		found = 1;
	}
	if (found || left <= 0 || g_stop)
		return;
	if (left > LONGEST_WAIT_NS)
		left = LONGEST_WAIT_NS;
	t.tv_sec = (time_t)(left / NS_PER_S);
	t.tv_nsec = (long)(left % NS_PER_S);
	(void)pselect(0, NULL, NULL, NULL, &t, &j->waiting);
	while ((pid = waitpid(-1, &status, WNOHANG)) > 0)
		note_end(j, pid, status);
}

unsigned hs_jobs_running(const hs_jobs *j)
{
	unsigned n = 0;

	for (unsigned i = 0; i < HS_MAX_JOBS; i++)
		n += j->job[i].pid != 0 && !j->job[i].ended;
	return n;
}

void hs_jobs_kill(hs_jobs *j)
{
	for (unsigned i = 0; i < HS_MAX_JOBS; i++) {
		hs_job *job = &j->job[i];
		int status;

		if (job->pid == 0 || job->ended)
			continue;
		if (waitpid(job->pid, &status, WNOHANG) == job->pid) { /* it had ended by itself */
			note_end(j, job->pid, status);
			continue;
		}
		job->killed = 1;
		(void)kill(-job->pid, SIGKILL);
		(void)kill(job->pid, SIGKILL);
		while (waitpid(job->pid, &status, 0) < 0 && errno == EINTR)
			;
		note_end(j, job->pid, status);
	}
}
