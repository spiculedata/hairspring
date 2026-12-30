/* Reading the program's output and error pipes. See hs_pump.h. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_pump.h"

#include <errno.h>
#include <poll.h>
#include <time.h>
#include <unistd.h>

#define READ_CHUNK 4096u
#define PUMP_MAX_READS 64 /* chunks one call reads from one pipe: all that a full pipe holds, and a program that never stops writing cannot keep us here */
#define DRAIN_IDLE_TICKS 20 /* ticks with nothing to read, after the kill, before a pipe still open is given up on */

/* Reads what is in the pipe, up to PUMP_MAX_READS chunks (the read end is non-blocking). Returns 1 when it got data, 0 when
 * it did not (nothing yet, or the pipe has ended). */
static int pump(int *fd, hs_lines *l)
{
	unsigned char buf[READ_CHUNK];
	int got = 0;
	int i;

	for (i = 0; i < PUMP_MAX_READS && *fd >= 0; i++) {
		ssize_t r = read(*fd, buf, sizeof(buf));

		if (r > 0) {
			hs_lines_feed(l, buf, (size_t)r);
			got = 1;
			continue;
		}
		if (r < 0 && (errno == EINTR || errno == EAGAIN))
			break;
		(void)close(*fd); /* end of stream, or a read error: either way no more from this pipe */
		*fd = -1;
	}
	return got;
}

/* Waits up to ns for either pipe, reads what is there. Returns 1 when any data was read. */
int wait_and_pump(pipes *p, long long ns, const sigset_t *mask)
{
	struct pollfd pf[3];
	struct timespec ts;
	int got = 0;
	int i;

	for (i = 0; i < 2; i++) {
		pf[i].fd = p->fd[i];
		pf[i].events = POLLIN;
		pf[i].revents = 0;
	}
	pf[2].fd = p->extra_fd;
	pf[2].events = POLLIN;
	pf[2].revents = 0;
	ts.tv_sec = (time_t)(ns / 1000000000LL);
	ts.tv_nsec = (long)(ns % 1000000000LL);
	if (ppoll(pf, p->extra_fd >= 0 ? 3 : 2, &ts, mask) < 0 && errno != EINTR)
		return 0;
	for (i = 0; i < 2; i++)
		if (pf[i].revents != 0)
			got |= pump(&p->fd[i], &p->lines[i]);
	return got;
}

/* After the kill: reads until both pipes have ended. Only a tick with nothing to read counts against the wait, so a
 * large write left in a pipe is read to its end however long that takes. A pipe still open after DRAIN_IDLE_TICKS quiet
 * ticks is not going to end (something outside the program holds it): the output may be incomplete, and HS_CUT says so. */
int drain(pipes *p, const sigset_t *mask)
{
	int idle = 0;

	while (p->fd[0] >= 0 || p->fd[1] >= 0) {
		if (wait_and_pump(p, POLL_TICK_NS, mask))
			idle = 0;
		else if (++idle >= DRAIN_IDLE_TICKS)
			return 1;
	}
	return 0;
}
