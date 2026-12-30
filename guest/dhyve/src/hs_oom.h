/* The guest's count of processes killed for memory. */
#ifndef HS_OOM_H
#define HS_OOM_H

/* oom_kill from /proc/vmstat, read through fd; -1 when the counter is absent or unreadable. */
long long hs_read_oom(int fd);

#endif
