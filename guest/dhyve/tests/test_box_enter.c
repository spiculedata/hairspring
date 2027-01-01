/* A command for a service that cannot be entered says so, and never ends as if it had run with an exit code of its own. Linux only;
 * needs no rights, because there is no such service. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "../src/hs_box.h"
#include "hs_test.h"

#include <errno.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#define NOBODY 0x7ffffffe /* above any process number */

/* What the child says to word_fd (-1: it has none), and the code it ends with. */
static int enter(int has_word, hs_word *w, ssize_t *said)
{
	static hs_plan plan;
	hs_box b;
	int p[2];
	int status = 0;
	pid_t pid;

	memset(w, 0, sizeof(*w));
	memset(&b, 0, sizeof(b));
	plan.nservices = 1;
	b.plan = &plan;
	b.go_fd = b.end_fd = b.word_fd = -1;
	if (pipe(p) != 0)
		return -1;
	b.out_fd = b.err_fd = p[1];
	if (has_word)
		b.word_fd = p[1];
	pid = fork();
	if (pid == 0)
		hs_box_health_child(&b, NOBODY);
	(void)close(p[1]);
	*said = read(p[0], w, sizeof(*w));
	(void)close(p[0]);
	if (pid < 0 || waitpid(pid, &status, 0) != pid || !WIFEXITED(status))
		return -1;
	return WEXITSTATUS(status);
}

int main(void)
{
	hs_word w;
	ssize_t said;

	CHECK(enter(1, &w, &said) == 126);
	CHECK(said == (ssize_t)sizeof(w));
	CHECK(strcmp(w.stage, "enter") == 0 && w.err == ENOENT);
	CHECK(enter(0, &w, &said) == 125); /* a health check has nobody to tell, and has failed */
	CHECK(said == 0);
	TEST_DONE("box_enter");
}
