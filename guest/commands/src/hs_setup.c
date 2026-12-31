#include "hs_setup.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define MAX_TIME_MS 86400000u
#define SEED_FILE "/run/hairspring/seed" /* the present seed; HAIRSPRING_SEED_FILE names another, for tests */
#define SEED_PIPE "/dev/hs/seed"

int hs_misused(const char *what, const char *word)
{
	(void)fprintf(stderr, "hs-run: %s%s%s\n", what, word == NULL ? "" : ": ", word == NULL ? "" : word);
	return -1;
}

static int add(hs_run *r, int kind, const char *name, int is_file)
{
	if (name[0] == '\0')
		return hs_misused("a command is empty", NULL);
	if (r->count == HS_MAX_COMMANDS)
		return hs_misused("more than 64 commands", NULL);
	r->command[r->count++] = (hs_command){(hs_kind)kind, name, is_file};
	return 0;
}

/* `250ms`, `5s` or `2m`. 0, or -1. */
static int read_time(const char *text, uint32_t *ms)
{
	char *unit;
	unsigned long v;
	unsigned long each;

	errno = 0;
	v = strtoul(text, &unit, 10);
	if (text[0] < '0' || text[0] > '9' || errno != 0)
		return -1;
	each = strcmp(unit, "ms") == 0 ? 1 : strcmp(unit, "s") == 0 ? 1000 : strcmp(unit, "m") == 0 ? 60000 : 0;
	if (each == 0 || v == 0 || v > MAX_TIME_MS / each)
		return -1;
	*ms = (uint32_t)(v * each);
	return 0;
}

static int read_width(const char *text, unsigned *width)
{
	char *end;
	unsigned long v = strtoul(text, &end, 10);

	if (text[0] < '0' || text[0] > '9' || *end != '\0' || v < 1 || v > HS_MAX_WIDTH)
		return -1;
	*width = (unsigned)v;
	return 0;
}

static int read_code(const char *text, int *code)
{
	char *end;
	unsigned long v = strtoul(text, &end, 10);

	if (text[0] < '0' || text[0] > '9' || *end != '\0' || v < 1 || v > 255)
		return hs_misused("--no-answer takes an exit code from 1 to 255, not", text);
	*code = (int)v;
	return 0;
}

static int read_name(const char *text, const char **name)
{
	if (text[0] == '\0' || strchr(text, '=') != NULL)
		return hs_misused("--number-in takes a name of a variable, not", text);
	*name = text;
	return 0;
}

/* The options that are no command. 0, 1 when the word is none of them, or -1. */
static int read_setting(hs_run *r, const char *word, const char *value)
{
	const int is_for = strcmp(word, "--for") == 0;

	if (is_for || strcmp(word, "--wait") == 0) {
		if (value != NULL && read_time(value, is_for ? &r->for_ms : &r->wait_ms) != 0)
			return hs_misused("a time is like 500ms, 5s or 2m, not", value);
	} else if (strcmp(word, "--width") == 0) {
		if (value != NULL && read_width(value, &r->width) != 0)
			return hs_misused("--width takes 1 to 16, not", value);
	} else if (strcmp(word, "--dir") == 0) {
		r->dir = value;
	} else if (strcmp(word, "--every-check") == 0) {
		if (value != NULL && strcmp(value, "yes") != 0)
			return hs_misused("--every-check takes yes, not", value);
		r->every_check = 1;
	} else if (strcmp(word, "--no-answer") == 0) {
		if (value != NULL && read_code(value, &r->no_answer) != 0)
			return -1;
	} else if (strcmp(word, "--number-in") == 0) {
		if (value != NULL && read_name(value, &r->jobs.number_in) != 0)
			return -1;
	} else {
		return 1;
	}
	return value == NULL ? hs_misused("a value is missing after", word) : 0;
}

int hs_read_options(hs_run *r, int argc, char **argv)
{
	for (int i = 1; i < argc; i += 2) {
		const char *word = argv[i], *value = argv[i + 1];
		int kind = strncmp(word, "--", 2) == 0 ? hs_kind_of(word + 2, strlen(word + 2)) : -1;
		int rc;

		if (kind < 0) {
			rc = read_setting(r, word, value);
			if (rc != 0)
				return rc < 0 ? -1 : hs_misused("unknown option", word);
			continue;
		}
		if (value == NULL)
			return hs_misused("a value is missing after", word);
		if (add(r, kind, value, 0) != 0)
			return -1;
	}
	return 0;
}

static int by_name(const void *a, const void *b)
{
	return strcmp(((const hs_command *)a)->name, ((const hs_command *)b)->name);
}

/* The executable files of the folder, in the order of their names: a folder gives them in any order. */
int hs_read_dir(hs_run *r)
{
	DIR *d = opendir(r->dir);
	struct dirent *e;
	struct stat st;

	if (d == NULL)
		return hs_misused("no commands were named, and there is no folder", r->dir);
	while ((e = readdir(d)) != NULL) {
		int kind = hs_kind_of_file(e->d_name);
		size_t len = strlen(r->dir) + strlen(e->d_name) + 2;
		char *path = kind < 0 ? NULL : malloc(len);

		if (path == NULL)
			continue;
		(void)snprintf(path, len, "%s/%s", r->dir, e->d_name);
		if (stat(path, &st) != 0 || !S_ISREG(st.st_mode))
			continue;
		if (access(path, X_OK) != 0)
			return hs_misused("this file is not executable", path);
		if (add(r, kind, path, 1) != 0)
			return -1;
	}
	(void)closedir(d);
	qsort(r->command, r->count, sizeof(r->command[0]), by_name);
	return r->count > 0 ? 0 : hs_misused("no executable file named <kind>_<name> in", r->dir);
}

static int is_seed(const char *text, uint64_t *seed)
{
	char *end;

	errno = 0;
	*seed = strtoull(text, &end, 10);
	return text[0] >= '0' && text[0] <= '9' && *end == '\0' && errno == 0;
}

/* Reads a seed from a file or pipe. 0, 1 when it is not there, or -1. */
static int seed_from(const char *path, uint64_t *seed)
{
	char buf[32];
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	ssize_t n;

	if (fd < 0)
		return errno == ENOENT ? 1 : hs_misused("cannot read the seed in", path);
	n = read(fd, buf, sizeof(buf) - 1);
	(void)close(fd);
	buf[n > 0 ? n : 0] = '\0';
	buf[strcspn(buf, "\n")] = '\0';
	return is_seed(buf, seed) ? 0 : hs_misused("there is no seed in", path);
}

/* The commands and hs-choose read it from there. */
static int pass_seed_on(const hs_run *r)
{
	char text[24];

	(void)snprintf(text, sizeof(text), "%llu", (unsigned long long)r->seed);
	return setenv("HAIRSPRING_SEED", text, 1);
}

/* The seed of the trial: from the file that has the present one, from the environment, from the pipe of a machine that was saved
 * when this program was ready, or a new one. */
int hs_read_seed(hs_run *r)
{
	const char *text = getenv("HAIRSPRING_SEED"), *file = getenv("HAIRSPRING_SEED_FILE");
	int fd, rc;

	r->seed_file = file == NULL ? SEED_FILE : file;
	rc = seed_from(r->seed_file, &r->seed);
	if (rc <= 0)
		return rc == 0 ? pass_seed_on(r) : -1;
	r->seed_file = NULL;
	if (text != NULL && text[0] != '\0')
		return is_seed(text, &r->seed) ? 0 : hs_misused("HAIRSPRING_SEED is no seed", text);
	rc = seed_from(SEED_PIPE, &r->seed);
	if (rc < 0)
		return -1;
	if (rc == 1) {
		fd = open("/dev/urandom", O_RDONLY | O_CLOEXEC);
		if (fd < 0 || read(fd, &r->seed, sizeof(r->seed)) != (ssize_t)sizeof(r->seed))
			return hs_misused("there is no seed", NULL);
		(void)close(fd);
	}
	return pass_seed_on(r);
}

int hs_look_for_new_seed(hs_run *r)
{
	uint64_t seed;

	if (r->seed_file == NULL)
		return 0;
	if (seed_from(r->seed_file, &seed) != 0)
		return hs_misused("the seed is gone from", r->seed_file);
	if (seed == r->seed)
		return 0;
	r->seed = seed;
	hs_say(&r->jobs, "a new seed: %llu", (unsigned long long)seed);
	if (hs_mix_init(&r->mix, r->command, r->count, r->width, seed) != 0 || pass_seed_on(r) != 0)
		return -1;
	return 1;
}
