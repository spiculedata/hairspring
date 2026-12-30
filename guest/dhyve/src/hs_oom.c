#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_oom.h"

#include <stdlib.h>
#include <string.h>
#include <unistd.h>

/* oom_kill from /proc/vmstat; -1 when the counter is absent or unreadable. */
long long hs_read_oom(int fd)
{
	char buf[16384];
	ssize_t n;
	const char *p;

	if (fd < 0)
		return -1;
	n = pread(fd, buf, sizeof(buf) - 1, 0);
	if (n <= 0)
		return -1;
	buf[n] = '\0';
	p = strstr(buf, "oom_kill ");
	if (p == NULL || (p != buf && p[-1] != '\n'))
		return -1;
	return strtoll(p + 9, NULL, 10);
}

