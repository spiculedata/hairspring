/* The request for a command in a saved point. See hs_ask.h. */
#include "hs_ask.h"

#include <stdint.h>
#include <string.h>

#define FW_SEL 0x510
#define FW_DATA 0x511
#define FW_DIR 0x19
#define FW_ENTRY_BYTES 64
#define FW_NAME_AT 8
#define ASK_NAME "opt/hs/ask"

static uint32_t big32(const unsigned char *b)
{
	return ((uint32_t)b[0] << 24) | ((uint32_t)b[1] << 16) | ((uint32_t)b[2] << 8) | b[3];
}

static void read_bytes(const struct hs_ops *ops, unsigned char *out, size_t n)
{
	size_t i;

	for (i = 0; i < n; i++)
		out[i] = ops->inb(FW_DATA);
}

int hs_ask_read(const struct hs_ops *ops, char *buf)
{
	unsigned char head[4];
	unsigned char entry[FW_ENTRY_BYTES];
	uint32_t count;
	uint32_t size = 0;
	uint32_t i;
	uint16_t key = 0;

	ops->outw(FW_DIR, FW_SEL);
	read_bytes(ops, head, sizeof(head));
	count = big32(head);
	for (i = 0; i < count; i++) {
		read_bytes(ops, entry, sizeof(entry));
		if (strncmp((const char *)entry + FW_NAME_AT, ASK_NAME, FW_ENTRY_BYTES - FW_NAME_AT) != 0)
			continue;
		size = big32(entry);
		key = (uint16_t)((entry[4] << 8) | entry[5]);
	}
	if (key == 0)
		return 0;
	if (size != HS_ASK_BYTES)
		return -1;
	ops->outw(key, FW_SEL);
	read_bytes(ops, (unsigned char *)buf, HS_ASK_BYTES);
	buf[HS_ASK_BYTES] = '\0';
	return 1;
}

static int is_plain(char c)
{
	return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
	       (c != '\0' && strchr("._/:=,@+-", c) != NULL);
}

static int hex(char c)
{
	if (c >= '0' && c <= '9')
		return c - '0';
	return c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1;
}

/* A word in place. There is one way to write each word, so an encoded byte that needed none is refused too. */
static int decode(char *word)
{
	char *out = word;

	while (*word != '\0') {
		char c = *word++;

		if (c == '%') {
			int high = hex(word[0]);
			int low = high < 0 ? -1 : hex(word[1]);

			if (low < 0)
				return -1;
			c = (char)(high * 16 + low);
			if (c == '\0' || is_plain(c))
				return -1;
			word += 2;
		} else if (!is_plain(c)) {
			return -1;
		}
		*out++ = c;
	}
	*out = '\0';
	return 0;
}

/* The next line, or NULL when there is none that ends. */
static char *line_of(char **at)
{
	char *line = *at;
	char *end = strchr(line, '\n');

	if (end == NULL)
		return NULL;
	*end = '\0';
	*at = end + 1;
	return line;
}

/* What follows `key ` in the line, or NULL. */
static char *after(char *line, const char *key)
{
	size_t n = strlen(key);

	return line != NULL && strncmp(line, key, n) == 0 && line[n] == ' ' ? line + n + 1 : NULL;
}

static int number(const char *text, size_t max, size_t *value)
{
	size_t v = 0;

	if (text == NULL || *text < '1' || *text > '9')
		return -1;
	for (; *text != '\0'; text++) {
		if (*text < '0' || *text > '9')
			return -1;
		v = v * 10 + (size_t)(*text - '0');
		if (v > max)
			return -1;
	}
	*value = v;
	return 0;
}

int hs_ask_parse(char *buf, hs_ask *ask)
{
	char *at = buf;
	char *line = line_of(&at);
	char *word;
	size_t time_ms;
	size_t service;

	memset(ask, 0, sizeof(*ask));
	ask->service = -1;
	if (line == NULL || strcmp(line, "hs-ask 1") != 0 || (line = line_of(&at)) == NULL)
		return -1;
	word = after(line, "service");
	if (word != NULL) {
		if (strcmp(word, "0") == 0)
			service = 0;
		else if (number(word, HS_ASK_SERVICES - 1, &service) != 0)
			return -1;
		ask->service = (int)service;
		line = line_of(&at);
		if (line == NULL)
			return -1;
	}
	if (strcmp(line, "run") == 0) {
		while ((word = after(line = line_of(&at), "arg")) != NULL) {
			if (ask->argc == HS_ASK_ARGS_MAX || decode(word) != 0)
				return -1;
			ask->argv[ask->argc++] = word;
		}
		if (ask->argc == 0 || ask->argv[0][0] == '\0')
			return -1;
	} else {
		ask->path = after(line, "copy");
		if (ask->path == NULL || decode(ask->path) != 0 || ask->path[0] != '/')
			return -1;
		line = line_of(&at);
	}
	if (number(after(line, "time"), HS_ASK_TIME_MAX_MS, &time_ms) != 0 ||
	    number(after(line_of(&at), "output"), ask->path != NULL ? HS_ASK_FILE_MAX : HS_ASK_OUTPUT_MAX, &ask->limit) != 0)
		return -1;
	ask->time_ms = (unsigned)time_ms;
	line = line_of(&at);
	if (line == NULL || strcmp(line, "end") != 0)
		return -1;
	return at[strspn(at, " ")] == '\0' ? 0 : -1;
}

void hs_ask_base64(const unsigned char *raw, size_t n, char *out)
{
	static const char DIGITS[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
	size_t i;

	for (i = 0; i < n; i += 3) {
		size_t have = n - i;
		uint32_t v = (uint32_t)raw[i] << 16 | (have > 1 ? (uint32_t)raw[i + 1] << 8 : 0) | (have > 2 ? raw[i + 2] : 0);

		*out++ = DIGITS[v >> 18];
		*out++ = DIGITS[v >> 12 & 63];
		*out++ = have > 1 ? DIGITS[v >> 6 & 63] : '=';
		*out++ = have > 2 ? DIGITS[v & 63] : '=';
	}
	*out = '\0';
}
