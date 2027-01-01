#include "hs_compose.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const hs_attach *attached(const hs_service *s, int network)
{
	int i;

	for (i = 0; i < s->nnets; i++)
		if (s->nets[i].network == network)
			return &s->nets[i];
	return NULL;
}

/* The names of one line, each once: the packer puts the service's own name among those it has on the network. */
static void write_aliases(FILE *out, const char *list, const char *name)
{
	while (*list != '\0') {
		size_t n = strcspn(list, ",");

		if (strlen(name) != n || strncmp(list, name, n) != 0)
			fprintf(out, " %.*s", (int)n, list);
		list += n;
		list += *list == ',';
	}
}

void hs_hosts_write(FILE *out, const hs_plan *p, int n)
{
	const hs_service *me = &p->services[n];
	int i;
	int m;

	fputs("127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n", out);
	for (i = 0; i < me->nnets; i++) {
		int net = me->nets[i].network;

		for (m = 0; m < p->nservices; m++) {
			const hs_service *s = &p->services[m];
			const hs_attach *at = attached(s, net);

			if (at == NULL)
				continue;
			fprintf(out, "10.77.%d.%d\t%s", net, HS_HOST_OF(m), s->name);
			if (m == n && i == 0 && strcmp(s->hostname, s->name) != 0)
				fprintf(out, " %s", s->hostname);
			if (at->aliases != NULL)
				write_aliases(out, at->aliases, s->name);
			fputc('\n', out);
		}
	}
	for (i = 0; i < me->nhosts; i++)
		fprintf(out, "%s\t%s\n", me->hosts[i].address, me->hosts[i].name);
}

int hs_is_job(const hs_plan *p, int n)
{
	int i;

	for (i = 0; i < p->nservices; i++)
		if (p->services[i].after[n] == HS_AFTER_COMPLETED)
			return 1;
	return 0;
}

int hs_may_start(const hs_plan *p, const hs_state *st, int n)
{
	int i;

	for (i = 0; i < p->nservices; i++) {
		int how = p->services[n].after[i];

		if ((how == HS_AFTER_STARTED && st[i] == HS_WAITING) || (how == HS_AFTER_HEALTHY && st[i] != HS_HEALTHY && st[i] != HS_DONE) ||
		    (how == HS_AFTER_COMPLETED && st[i] != HS_DONE))
			return 0;
	}
	return 1;
}

int hs_all_up(const hs_plan *p, const hs_state *st)
{
	int i;

	for (i = 0; i < p->nservices; i++) {
		if (i == p->test)
			continue;
		if (hs_is_job(p, i) ? st[i] != HS_DONE : p->services[i].has_health ? st[i] != HS_HEALTHY : st[i] != HS_RUNNING)
			return 0;
	}
	return 1;
}

int hs_health_result(const hs_service *s, unsigned *failures, long long since_start_ms, int code)
{
	if (code == 0) {
		*failures = 0;
		return 1;
	}
	if (since_start_ms < (long long)s->health_start_ms)
		return 0;
	(*failures)++;
	return *failures >= s->health_retries ? -1 : 0;
}

void hs_share_init(hs_share *sh, int nservices, int test)
{
	int i;

	memset(sh, 0, sizeof(*sh));
	if (nservices < 2) {
		sh->own[test] = HS_SHARE_TOTAL;
		return;
	}
	for (i = 0; i < nservices; i++)
		sh->own[i] = i == test ? HS_SHARE_TOTAL / 2 : HS_SHARE_TOTAL / 4 / (unsigned)(nservices - 1);
	sh->pool = HS_SHARE_TOTAL / 4;
}

int hs_share_take(hs_share *sh, int service, size_t len)
{
	size_t *own = &sh->own[service];

	if (sh->cut[service])
		return 0;
	if (len > *own + sh->pool) {
		sh->cut[service] = 1;
		return 0;
	}
	if (len <= *own) {
		*own -= len;
	} else {
		sh->pool -= len - *own;
		*own = 0;
	}
	return 1;
}

static int count_after(const char *text, const char *name, long long *out)
{
	size_t n = strlen(name);
	const char *c = text;

	while (c != NULL && *c != '\0') {
		if (strncmp(c, name, n) == 0 && c[n] == ' ') {
			*out = strtoll(c + n + 1, NULL, 10);
			return 0;
		}
		c = strchr(c, '\n');
		if (c != NULL)
			c++;
	}
	return -1;
}

int hs_memory_parse(const char *text, hs_memory *m)
{
	return count_after(text, "oom", &m->limit) != 0 || count_after(text, "oom_kill", &m->kills) != 0 ? -1 : 0;
}

long long hs_memory_files(const char *text)
{
	long long bytes;

	return count_after(text, "file", &bytes) == 0 ? bytes : -1;
}

#define LIMIT_KEPT_NS 1000000000LL

void hs_memory_look(hs_memory_watch *w, const hs_memory *now, long long now_ns, long long *own, long long *guests)
{
	long long kills = now->kills - w->seen.kills;

	if (now_ns - w->limit_ns > LIMIT_KEPT_NS)
		w->unspent = 0;
	if (now->limit > w->seen.limit) {
		w->unspent += now->limit - w->seen.limit;
		w->limit_ns = now_ns;
	}
	w->seen = *now;
	*own = kills <= 0 ? 0 : kills < w->unspent ? kills : w->unspent;
	*guests = kills <= 0 ? 0 : kills - *own;
	w->unspent -= *own;
}

/* Each longer than any name of a process, which other records begin with. */
static const char GUEST_KILL[] = "Out of memory: Killed process ";
static const char LIMIT_KILL[] = "Memory cgroup out of memory: Killed process ";

/* The text of a record that the kernel itself wrote, or NULL. */
static const char *kernel_text(const char *record)
{
	const char *text = strchr(record, ';');
	char *end;
	unsigned long level = strtoul(record, &end, 10);

	/* `level,number,time,flags;text`. The kernel's own have a level below 8; what a program writes there never does. */
	return text != NULL && end != record && *end == ',' && level < 8 ? text + 1 : NULL;
}

static int begins(const char *text, const char *with)
{
	return strncmp(text, with, strlen(with)) == 0;
}

int hs_kmsg_guest_kill(const char *record)
{
	const char *text = kernel_text(record);

	return text != NULL && begins(text, GUEST_KILL);
}

long hs_kmsg_killed(const char *record)
{
	const char *text = kernel_text(record);

	if (text != NULL && begins(text, GUEST_KILL))
		return strtol(text + sizeof(GUEST_KILL) - 1, NULL, 10);
	if (text != NULL && begins(text, LIMIT_KILL))
		return strtol(text + sizeof(LIMIT_KILL) - 1, NULL, 10);
	return 0;
}

long hs_second_pid(const char *status)
{
	static const char KEY[] = "\nNSpid:";
	const char *at = strstr(status, KEY); /* a line of its own: a name in this file has no line ends */
	char *end;

	if (at == NULL)
		return 0;
	(void)strtol(at + sizeof(KEY) - 1, &end, 10);
	return strtol(end, NULL, 10);
}

int hs_thread_is_leaving(const char *stat, const char *status)
{
	static const char KEY[] = "\nSigPnd:";
	const char *at = strrchr(stat, ')'); /* the name before it can hold anything, the numbers after it hold no bracket */
	unsigned long flags;

	/* after the name: state, parent, group, session, terminal, its group, flags */
	if (at != NULL && sscanf(at + 1, " %*c %*d %*d %*d %*d %*d %lu", &flags) == 1 && (flags & 0x4ul) != 0) /* PF_EXITING */
		return 1;
	at = strstr(status, KEY);
	return at != NULL && (strtoull(at + sizeof(KEY) - 1, NULL, 16) & 0x100ull) != 0; /* signal 9 */
}

int hs_kernel_number(const char *release)
{
	int major;
	int minor;

	if (sscanf(release, "%3d.%3d", &major, &minor) != 2 || major < 0 || minor < 0)
		return 0;
	return major * 1000 + minor;
}

int hs_agenda_add(hs_agenda *a, long long when_ns, int kind, int arg)
{
	hs_item *it;

	if (a->n >= HS_AGENDA_MAX)
		return -1;
	it = &a->items[a->n++];
	it->when_ns = when_ns;
	it->order = a->next_order++;
	it->kind = kind;
	it->arg = arg;
	return 0;
}

void hs_agenda_drop(hs_agenda *a, int kind, int arg)
{
	int i = 0;

	while (i < a->n) {
		if (a->items[i].kind == kind && (arg < 0 || a->items[i].arg == arg))
			a->items[i] = a->items[--a->n];
		else
			i++;
	}
}

static int first_of(const hs_agenda *a)
{
	int best = -1;
	int i;

	for (i = 0; i < a->n; i++)
		if (best < 0 || a->items[i].when_ns < a->items[best].when_ns ||
		    (a->items[i].when_ns == a->items[best].when_ns && a->items[i].order < a->items[best].order))
			best = i;
	return best;
}

long long hs_agenda_next(const hs_agenda *a)
{
	int i = first_of(a);

	return i < 0 ? -1 : a->items[i].when_ns;
}

int hs_agenda_take(hs_agenda *a, long long now_ns, hs_item *out)
{
	int i = first_of(a);

	if (i < 0 || a->items[i].when_ns > now_ns)
		return 0;
	*out = a->items[i];
	a->items[i] = a->items[--a->n];
	return 1;
}
