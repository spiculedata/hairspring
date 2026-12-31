#include "hs_plan.h"

#include <arpa/inet.h>
#include <string.h>

#define WORDS_PER_LINE 6

enum key_rank {
	K_IMAGE = 0, K_ARG, K_ENV, K_CWD, K_USER, K_GROUPS, K_HOSTNAME, K_NET, K_HOST, K_VOLUME, K_BIND, K_FILE, K_TMPFS, K_READONLY,
	K_INIT, K_MEMORY, K_HEALTH, K_HARG, K_AFTER, K_COUNT
};

static const struct {
	const char *name;
	int min;  /* words after the key */
	int max;
	int many; /* may be given more than once */
} KEYS[K_COUNT] = {
	{"image", 1, 1, 0}, {"arg", 1, 1, 1}, {"env", 1, 1, 1}, {"cwd", 1, 1, 0}, {"user", 2, 2, 0}, {"groups", 1, 1, 0},
	{"hostname", 1, 1, 0}, {"net", 1, 2, 1}, {"host", 2, 2, 1}, {"volume", 3, 3, 1}, {"bind", 3, 3, 1}, {"file", 5, 5, 1}, {"tmpfs", 4, 4, 1},
	{"readonly", 0, 0, 0}, {"init", 0, 0, 0}, {"memory", 1, 1, 0}, {"health", 3, 3, 0}, {"harg", 1, 1, 1}, {"after", 2, 2, 1},
};

typedef struct {
	hs_plan *p;
	hs_plan_error *e;
	unsigned line;
	hs_service *s; /* the open service, or NULL */
	int rank;      /* the latest key of it, -1 before the first */
	int ended;
} parser;

static int bad(parser *ps, const char *stage)
{
	ps->e->stage = stage;
	ps->e->line = ps->line;
	return -1;
}

static int hex_val(char c)
{
	if (c >= '0' && c <= '9')
		return c - '0';
	if (c >= 'a' && c <= 'f')
		return c - 'a' + 10;
	if (c >= 'A' && c <= 'F')
		return c - 'A' + 10;
	return -1;
}

static int plain(char c)
{
	return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || (c != '\0' && strchr("._/:=,@+-", c) != NULL);
}

/* Decodes a word in place. */
static int decode(parser *ps, char *w)
{
	char *r = w;
	char *o = w;

	while (*r != '\0') {
		if (*r == '%') {
			int hi = hex_val(r[1]);
			int lo = hi < 0 ? -1 : hex_val(r[2]);

			if (lo < 0 || hi * 16 + lo == 0)
				return bad(ps, "plan-word");
			*o++ = (char)(hi * 16 + lo);
			r += 3;
		} else if (plain(*r)) {
			*o++ = *r++;
		} else {
			return bad(ps, "plan-word");
		}
	}
	*o = '\0';
	return (size_t)(o - w) > HS_PLAN_WORD_MAX ? bad(ps, "plan-limit") : 0;
}

/* A plain decimal number, no sign and no leading zero. */
static int number(const char *w, unsigned max, unsigned *out)
{
	unsigned long long v = 0;
	size_t i;

	if (w[0] == '\0' || (w[0] == '0' && w[1] != '\0'))
		return -1;
	for (i = 0; w[i] != '\0'; i++) {
		if (w[i] < '0' || w[i] > '9')
			return -1;
		v = v * 10 + (unsigned)(w[i] - '0');
		if (v > max)
			return -1;
	}
	*out = (unsigned)v;
	return 0;
}

/* Service names, host names and aliases go into /etc/hosts and on console lines. */
static int good_name(const char *w, size_t max)
{
	size_t i;

	for (i = 0; w[i] != '\0'; i++)
		if (!((w[i] >= 'A' && w[i] <= 'Z') || (w[i] >= 'a' && w[i] <= 'z') || (w[i] >= '0' && w[i] <= '9') ||
		      w[i] == '.' || w[i] == '_' || w[i] == '-'))
			return 0;
	return i > 0 && i <= max;
}

static int good_aliases(const char *w)
{
	char one[HS_PLAN_NAME_MAX * 2];
	size_t n = 0;

	for (;; w++) {
		if (*w == ',' || *w == '\0') {
			one[n] = '\0';
			if (!good_name(one, sizeof(one) - 1))
				return 0;
			if (*w == '\0')
				return 1;
			n = 0;
		} else if (n + 1 < sizeof(one)) {
			one[n++] = *w;
		} else {
			return 0;
		}
	}
}

/* Absolute, not too long, and no `..` in it. */
static int good_path(const char *w)
{
	size_t n;

	if (w[0] != '/' || strlen(w) > HS_PLAN_PATH_MAX)
		return 0;
	if (w[1] == '\0')
		return 1;
	for (; *w == '/'; w += n) { /* one way to write a path: no empty part, no `.` and no `..` */
		w++;
		n = strcspn(w, "/");
		if (n == 0 || (n == 1 && w[0] == '.') || (n == 2 && w[0] == '.' && w[1] == '.'))
			return 0;
	}
	return 1;
}

static int add_word(parser *ps, char *w)
{
	hs_plan *p = ps->p;

	if (p->ncounted >= HS_PLAN_WORDS)
		return bad(ps, "plan-limit");
	p->ncounted++;
	p->words[p->nwords++] = w;
	return 0;
}

static int add_mount(parser *ps, hs_mount want)
{
	hs_plan *p = ps->p;
	const char *path = want.path;
	hs_mount *m;

	if (!good_path(path) || strcmp(path, "/") == 0)
		return bad(ps, "plan-value");
	if (p->nmounts >= HS_PLAN_MOUNTS)
		return bad(ps, "plan-limit");
	m = &p->mounts[p->nmounts++];
	*m = want;
	if (ps->s->nmounts++ == 0)
		ps->s->mounts = m;
	return 0;
}

static int access_word(const char *w, int *readonly)
{
	*readonly = strcmp(w, "ro") == 0;
	return *readonly || strcmp(w, "rw") == 0 ? 0 : -1;
}

static int volume_index(hs_plan *p, char *id)
{
	int i;

	for (i = 0; i < p->nvolumes; i++)
		if (strcmp(p->volumes[i], id) == 0)
			return i;
	if (p->nvolumes >= HS_PLAN_MOUNTS)
		return -1;
	p->volumes[p->nvolumes] = id;
	return p->nvolumes++;
}

static int parse_groups(parser *ps, char *w)
{
	hs_service *s = ps->s;
	char *next;

	for (; w != NULL; w = next) {
		next = strchr(w, ',');
		if (next != NULL)
			*next++ = '\0';
		if (s->ngroups >= HS_PLAN_GROUPS)
			return bad(ps, "plan-limit");
		if (number(w, 0x7fffffffu, &s->groups[s->ngroups]) != 0)
			return bad(ps, "plan-value");
		s->ngroups++;
	}
	return 0;
}

static int octal(const char *w, unsigned *out)
{
	unsigned v = 0;
	size_t i;

	for (i = 0; w[i] != '\0'; i++) {
		if (w[i] < '0' || w[i] > '7' || i >= 4)
			return -1;
		v = v * 8 + (unsigned)(w[i] - '0');
	}
	*out = v;
	return i >= 3 ? 0 : -1;
}

static int parse_net(parser *ps, char **w, int n)
{
	hs_service *s = ps->s;
	unsigned v;
	int i;

	if (number(w[0], HS_PLAN_NETWORKS, &v) != 0 || (int)v >= ps->p->nnetworks)
		return bad(ps, "plan-value");
	for (i = 0; i < s->nnets; i++)
		if (s->nets[i].network == (int)v)
			return bad(ps, "plan-value");
	if (n == 2 && !good_aliases(w[1]))
		return bad(ps, "plan-value");
	s->nets[s->nnets].network = (int)v;
	s->nets[s->nnets].aliases = n == 2 ? w[1] : NULL;
	s->nnets++;
	return 0;
}

/* Decimal bytes, at least 1. */
static int bytes_of(const char *w, unsigned long long *out)
{
	unsigned long long v = 0;
	size_t i;

	for (i = 0; w[i] != '\0'; i++) {
		if (w[i] < '0' || w[i] > '9' || i >= 18 || (i == 0 && w[i] == '0'))
			return -1;
		v = v * 10 + (unsigned)(w[i] - '0');
	}
	*out = v;
	return i > 0 ? 0 : -1;
}

static int parse_file(parser *ps, char **w)
{
	hs_mount m = {.kind = HS_MOUNT_FILE, .path = w[1], .readonly = 1};
	unsigned k;

	if (number(w[0], 0x7fffffffu, &k) != 0 || octal(w[2], &m.mode) != 0 || number(w[3], 0x7fffffffu, &m.uid) != 0 ||
	    number(w[4], 0x7fffffffu, &m.gid) != 0)
		return bad(ps, "plan-value");
	m.source = (int)k;
	return add_mount(ps, m);
}

static int parse_tmpfs(parser *ps, char **w)
{
	hs_mount m = {.kind = HS_MOUNT_TMPFS, .path = w[0], .mode = 01777};

	if ((strcmp(w[1], "-") != 0 && bytes_of(w[1], &m.size) != 0) || (strcmp(w[2], "-") != 0 && octal(w[2], &m.mode) != 0) ||
	    access_word(w[3], &m.readonly) != 0)
		return bad(ps, "plan-value");
	return add_mount(ps, m);
}

/* `extra_hosts`: a name and a plain address of the user's. */
static int parse_host(parser *ps, char **w)
{
	hs_plan *p = ps->p;
	unsigned char address[16];

	if (!good_name(w[0], HS_PLAN_NAME_MAX * 2 - 1) || (inet_pton(AF_INET, w[1], address) != 1 && inet_pton(AF_INET6, w[1], address) != 1))
		return bad(ps, "plan-value");
	if (p->nhosts >= HS_PLAN_HOSTS)
		return bad(ps, "plan-limit");
	if (ps->s->nhosts++ == 0)
		ps->s->hosts = &p->hosts[p->nhosts];
	p->hosts[p->nhosts].name = w[0];
	p->hosts[p->nhosts++].address = w[1];
	return 0;
}

static int parse_after(parser *ps, char **w)
{
	hs_service *s = ps->s;
	unsigned v;
	int how = strcmp(w[1], "started") == 0 ? HS_AFTER_STARTED : strcmp(w[1], "healthy") == 0 ? HS_AFTER_HEALTHY :
		  strcmp(w[1], "completed") == 0 ? HS_AFTER_COMPLETED : HS_AFTER_NONE;

	if (how == HS_AFTER_NONE || number(w[0], HS_PLAN_SERVICES - 1, &v) != 0 || s->after[v] != HS_AFTER_NONE)
		return bad(ps, "plan-value");
	s->after[v] = (unsigned char)how;
	return 0;
}

static int service_key(parser *ps, int k, char **w, int n)
{
	hs_service *s = ps->s;
	hs_plan *p = ps->p;
	unsigned v;
	int ro;

	switch (k) {
	case K_IMAGE:
		if (number(w[0], 0x7fffffffu, &v) != 0)
			return bad(ps, "plan-value");
		s->image = (int)v;
		return 0;
	case K_ARG:
		if (s->argc++ == 0) {
			if (w[0][0] == '\0')
				return bad(ps, "plan-value");
			s->argv = &p->words[p->nwords];
		}
		return add_word(ps, w[0]);
	case K_ENV:
		if (w[0][0] == '=' || strchr(w[0], '=') == NULL)
			return bad(ps, "plan-value");
		if (s->envc++ == 0)
			s->env = &p->words[p->nwords];
		return add_word(ps, w[0]);
	case K_CWD:
		if (!good_path(w[0]))
			return bad(ps, "plan-value");
		s->cwd = w[0];
		return 0;
	case K_USER:
		if (number(w[0], 0x7fffffffu, &s->uid) != 0 || number(w[1], 0x7fffffffu, &s->gid) != 0)
			return bad(ps, "plan-value");
		return 0;
	case K_GROUPS:
		return parse_groups(ps, w[0]);
	case K_HOSTNAME:
		if (!good_name(w[0], HS_PLAN_HOSTNAME_MAX))
			return bad(ps, "plan-value");
		s->hostname = w[0];
		return 0;
	case K_NET:
		return parse_net(ps, w, n);
	case K_HOST:
		return parse_host(ps, w);
	case K_VOLUME:
		if (w[0][0] == '\0' || access_word(w[2], &ro) != 0)
			return bad(ps, "plan-value");
		return add_mount(ps, (hs_mount){.kind = HS_MOUNT_VOLUME, .source = volume_index(p, w[0]), .path = w[1], .readonly = ro});
	case K_BIND:
		if (number(w[0], 0x7fffffffu, &v) != 0 || access_word(w[2], &ro) != 0)
			return bad(ps, "plan-value");
		return add_mount(ps, (hs_mount){.kind = HS_MOUNT_BIND, .source = (int)v, .path = w[1], .readonly = ro});
	case K_FILE:
		return parse_file(ps, w);
	case K_TMPFS:
		return parse_tmpfs(ps, w);
	case K_READONLY:
		s->readonly = 1;
		return 0;
	case K_INIT:
		s->init = 1;
		return 0;
	case K_MEMORY:
		return bytes_of(w[0], &s->memory) != 0 ? bad(ps, "plan-value") : 0;
	case K_HEALTH:
		if (number(w[0], 0x7fffffffu, &s->health_timeout_ms) != 0 || s->health_timeout_ms == 0 ||
		    number(w[1], 1000000u, &s->health_retries) != 0 || s->health_retries == 0 ||
		    number(w[2], 0x7fffffffu, &s->health_start_ms) != 0)
			return bad(ps, "plan-value");
		s->has_health = 1;
		return 0;
	case K_HARG:
		if (!s->has_health)
			return bad(ps, "plan-order");
		if (s->hargc++ == 0) {
			if (w[0][0] == '\0')
				return bad(ps, "plan-value");
			s->hargv = &p->words[p->nwords];
		}
		return add_word(ps, w[0]);
	default:
		return parse_after(ps, w);
	}
}

/* A list of words is over when a later key comes: its closing NULL. */
static void close_list(parser *ps)
{
	if (ps->s != NULL && (ps->rank == K_ARG || ps->rank == K_ENV || ps->rank == K_HARG))
		ps->p->words[ps->p->nwords++] = NULL;
}

static int close_service(parser *ps)
{
	static char *none[1];
	hs_service *s = ps->s;

	if (s == NULL)
		return 0;
	close_list(ps);
	ps->rank = -1;
	if (s->image < 0 || s->argc == 0 || (s->has_health && s->hargc == 0)) {
		ps->line = s->line;
		return bad(ps, "plan-service");
	}
	if (s->env == NULL)
		s->env = none;
	if (s->cwd == NULL)
		s->cwd = (char *)"/";
	if (s->hostname == NULL && strlen(s->name) <= HS_PLAN_HOSTNAME_MAX)
		s->hostname = s->name;
	if (s->hostname == NULL)
		s->hostname = (char *)"service";
	return 0;
}

static int open_service(parser *ps, char **w)
{
	hs_plan *p = ps->p;
	hs_service *s;
	unsigned v;
	int i;

	{
		unsigned here = ps->line;

		if (close_service(ps) != 0)
			return -1;
		ps->line = here;
	}
	if (p->nservices >= HS_PLAN_SERVICES)
		return bad(ps, "plan-limit");
	if (number(w[0], HS_PLAN_SERVICES, &v) != 0 || !good_name(w[1], HS_PLAN_NAME_MAX))
		return bad(ps, "plan-value");
	if ((int)v != p->nservices)
		return bad(ps, "plan-order");
	for (i = 0; i < p->nservices; i++)
		if (strcmp(p->services[i].name, w[1]) == 0)
			return bad(ps, "plan-value");
	s = &p->services[p->nservices];
	if (strcmp(w[2], "test") == 0) {
		if (p->test >= 0)
			return bad(ps, "plan-value");
		p->test = p->nservices;
		s->is_test = 1;
	} else if (strcmp(w[2], "service") != 0) {
		return bad(ps, "plan-value");
	}
	p->nservices++;
	s->name = w[1];
	s->line = ps->line;
	s->image = -1;
	ps->s = s;
	ps->rank = -1;
	return 0;
}

static int open_network(parser *ps, char **w)
{
	hs_plan *p = ps->p;
	const char *c;
	unsigned v;

	if (ps->s != NULL)
		return bad(ps, "plan-order");
	for (c = w[1]; *c != '\0'; c++)
		if ((unsigned char)*c < 0x20 || *c == 0x7f)
			return bad(ps, "plan-value");
	if (p->nnetworks >= HS_PLAN_NETWORKS)
		return bad(ps, "plan-limit");
	if (number(w[0], HS_PLAN_NETWORKS, &v) != 0 || w[1][0] == '\0')
		return bad(ps, "plan-value");
	if ((int)v != p->nnetworks)
		return bad(ps, "plan-order");
	p->networks[p->nnetworks++] = w[1];
	return 0;
}

static int do_line(parser *ps, char *line)
{
	char *w[WORDS_PER_LINE + 1];
	int n = 0;
	int k;
	char *c = line;

	if (ps->ended)
		return bad(ps, "plan-end");
	while (c != NULL) { /* the key and its words, split at single spaces */
		char *next = strchr(c, ' ');

		if (next != NULL)
			*next++ = '\0';
		if (n >= WORDS_PER_LINE)
			return bad(ps, "plan-value");
		w[n++] = c;
		c = next;
	}
	if (ps->line == 1)
		return n == 2 && strcmp(w[0], "hs-plan") == 0 && strcmp(w[1], "1") == 0 ? 0 : bad(ps, "plan-version");
	for (k = 1; k < n; k++)
		if (decode(ps, w[k]) != 0)
			return -1;
	if (strcmp(w[0], "end") == 0) {
		ps->ended = 1;
		return n == 1 ? close_service(ps) : bad(ps, "plan-value");
	}
	if (strcmp(w[0], "network") == 0)
		return n == 3 ? open_network(ps, w + 1) : bad(ps, "plan-value");
	if (strcmp(w[0], "service") == 0)
		return n == 4 ? open_service(ps, w + 1) : bad(ps, "plan-value");
	for (k = 0; k < K_COUNT; k++)
		if (strcmp(w[0], KEYS[k].name) == 0)
			break;
	if (k == K_COUNT)
		return bad(ps, "plan-key");
	if (ps->s == NULL || k < ps->rank || (k == ps->rank && !KEYS[k].many))
		return bad(ps, "plan-order");
	if (n - 1 < KEYS[k].min || n - 1 > KEYS[k].max)
		return bad(ps, "plan-value");
	if (k != ps->rank) {
		close_list(ps);
		ps->rank = k;
	}
	return service_key(ps, k, w + 1, n - 1);
}

/* What can only be said of the whole: one test, nothing waits for the test, for itself, for a service that is not there or for the
 * health of one that has no check, and there is an order to start in. */
static int check_whole(parser *ps)
{
	hs_plan *p = ps->p;
	unsigned char placed[HS_PLAN_SERVICES] = {0};
	int left = p->nservices;
	int i;
	int j;

	if (p->test < 0)
		return bad(ps, "plan-service");
	for (i = 0; i < p->nservices; i++)
		for (j = 0; j < HS_PLAN_SERVICES; j++) {
			int how = p->services[i].after[j];

			if (how == HS_AFTER_NONE)
				continue;
			if (j >= p->nservices || j == p->test || j == i || (how == HS_AFTER_HEALTHY && !p->services[j].has_health)) {
				ps->line = p->services[i].line;
				return bad(ps, "plan-service");
			}
		}
	for (;;) {
		int before = left;

		for (i = 0; i < p->nservices; i++) {
			if (placed[i])
				continue;
			for (j = 0; j < p->nservices; j++)
				if (p->services[i].after[j] != HS_AFTER_NONE && !placed[j])
					break;
			if (j == p->nservices) {
				placed[i] = 1;
				left--;
			}
		}
		if (left == 0)
			return 0;
		if (left == before)
			break;
	}
	for (i = 0; placed[i]; i++)
		;
	ps->line = p->services[i].line;
	return bad(ps, "plan-service");
}

int hs_plan_parse(char *text, size_t n, hs_plan *p, hs_plan_error *e)
{
	parser ps;
	size_t i;
	size_t start = 0;

	memset(p, 0, sizeof(*p));
	p->test = -1;
	memset(&ps, 0, sizeof(ps));
	ps.p = p;
	ps.e = e;
	ps.rank = -1;
	if (n > HS_PLAN_TEXT_MAX)
		return bad(&ps, "plan-limit");
	for (i = 0; i < n; i++) {
		if (text[i] != '\n') {
			if (text[i] < 0x20 || text[i] > 0x7e) {
				ps.line++;
				return bad(&ps, "plan-byte");
			}
			continue;
		}
		text[i] = '\0';
		ps.line++;
		if (do_line(&ps, text + start) != 0)
			return -1;
		start = i + 1;
	}
	if (!ps.ended || start != n)
		return bad(&ps, "plan-end");
	return check_whole(&ps);
}
