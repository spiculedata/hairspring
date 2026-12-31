/* The system calls a service of a Compose guest may not make (experimental). Linux only. */
#ifndef HS_FILTER_H
#define HS_FILTER_H

/* Refuses, from here on and in every child, the calls that reach what the boxes share: keys, modules, mounts, new namespaces, the
 * clock, ports, kernel tracing. As the usual container runtimes do. A thread needs CAP_SYS_ADMIN for it, so it comes before the rights
 * are dropped. 0, or -1 with errno set. */
int hs_filter_calls(void);

#endif
