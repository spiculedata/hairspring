/* The launcher's console. Written to standard output, which is the guest's serial console. */
#ifndef HS_CONSOLE_H
#define HS_CONSOLE_H

#include "hs_frame.h"

#include <stddef.h>

#define OUTPUT_CAP (512u * 1024u) /* encoded console bytes forwarded, then HS_CUT */

typedef struct {
	size_t sent;
	int cut;
} sink;

int write_all(int fd, const char *buf, size_t len);
/* One line and a newline. */
void say(const char *line);
/* `HS_LAUNCH_FAIL <stage> <errno>`; returns the launcher's own failure status (125). */
int report_fail(const char *stage, int err);
/* A framed line of the program's output: forwarded, or counted against the cap (hs_lines callback). */
void emit_frame(void *ctx, const char *frame, size_t len);
/* Ready mode, at the line HS_READY: what the program said before it stays in the prepare, and the counts start again from
 * nothing, because they count a trial and a trial starts at the restore. If the output had already been cut, HS_CUT is said
 * now, before the restore. */
void restart_counts(sink *s);

#define RC_FAIL 125

#endif
