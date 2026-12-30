/* The launcher's console: the lines it writes and the framed output of the program (with a cap). See hs_console.h. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_console.h"

#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

int write_all(int fd, const char *buf, size_t len)
{
	while (len > 0) {
		ssize_t w = write(fd, buf, len);

		if (w < 0) {
			if (errno == EINTR || errno == EAGAIN)
				continue;
			return -1;
		}
		buf += w;
		len -= (size_t)w;
	}
	return 0;
}

void say(const char *line)
{
	char buf[160];
	int n = snprintf(buf, sizeof(buf), "%s\n", line);

	if (n > 0 && (size_t)n < sizeof(buf) && write_all(1, buf, (size_t)n) != 0)
		return; /* nowhere left to report a console write failure */
}

int report_fail(const char *stage, int err)
{
	char line[96];

	if (snprintf(line, sizeof(line), "HS_LAUNCH_FAIL %s %d", stage, err) > 0)
		say(line);
	return RC_FAIL;
}


void emit_frame(void *ctx, const char *frame, size_t len)
{
	sink *s = ctx;
	char line[HS_FRAME_MAX + 2];

	if (s->cut)
		return;
	if (s->sent + len + 1 > OUTPUT_CAP) {
		s->cut = 1;
		return;
	}
	memcpy(line, frame, len);
	line[len] = '\n';
	if (write_all(1, line, len + 1) != 0) {
		s->cut = 1; /* the console refuses output: stop forwarding */
		return;
	}
	s->sent += len + 1;
}

void restart_counts(sink *s)
{
	if (s->cut) {
		say("HS_CUT");
		s->cut = 0;
	}
	s->sent = 0;
}
