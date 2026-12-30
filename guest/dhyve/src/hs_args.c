#include "hs_args.h"

#include <string.h>

int hs_split_nul(char *buf, size_t n, char **vec, size_t max)
{
	size_t i = 0;
	size_t count = 0;

	if (n == 0)
		return 0;
	if (buf[n - 1] != '\0')
		return -1;
	while (i < n) {
		if (count >= max)
			return -1;
		vec[count++] = buf + i;
		i += strlen(buf + i) + 1;
	}
	return (int)count;
}

int hs_check_argv(char *const *argv, size_t count)
{
	if (count == 0 || argv[0][0] == '\0')
		return -1;
	return 0;
}

int hs_check_env(char *const *env, size_t count)
{
	size_t i;

	for (i = 0; i < count; i++) {
		const char *eq = strchr(env[i], '=');
		if (eq == NULL || eq == env[i])
			return -1;
	}
	return 0;
}

int hs_check_cwd(const char *cwd)
{
	size_t n = strlen(cwd);

	if (n == 0 || n > HS_ARGS_PATH_MAX || cwd[0] != '/')
		return -1;
	return 0;
}

static int has_name(const char *entry, const char *name)
{
	size_t n = strlen(name);

	return strncmp(entry, name, n) == 0 && entry[n] == '=';
}

int hs_env_build(char *const *user, size_t count, const char *seed_text, char *scratch, char **out, size_t max)
{
	static const char SEED_NAME[] = "HAIRSPRING_SEED";
	static const char PROC_ENTRY[] = "HAIRSPRING_PROC=p1";
	static const char HOME_ENTRY[] = "HOME=/";
	size_t seed_len = seed_text == NULL ? 0 : strlen(seed_text);
	size_t i;
	size_t o = 0;
	int has_home = 0;

	if (seed_text != NULL) {
		if (seed_len == 0 || seed_len > 20)
			return -1;
		for (i = 0; i < seed_len; i++)
			if (seed_text[i] < '0' || seed_text[i] > '9')
				return -1;
		/* scratch holds "HAIRSPRING_SEED=<digits>" (16 + 20 + NUL = 37 bytes) */
		memcpy(scratch, SEED_NAME, sizeof(SEED_NAME) - 1);
		scratch[sizeof(SEED_NAME) - 1] = '=';
		memcpy(scratch + sizeof(SEED_NAME), seed_text, seed_len + 1);
	}

	for (i = 0; i < count; i++) {
		if (has_name(user[i], "HAIRSPRING_SEED") || has_name(user[i], "HAIRSPRING_PROC"))
			continue;
		if (has_name(user[i], "HOME"))
			has_home = 1;
		if (o + 4 > max)
			return -1;
		out[o++] = user[i];
	}
	if (o + 4 > max)
		return -1;
	if (seed_text != NULL)
		out[o++] = scratch;
	out[o++] = (char *)PROC_ENTRY;
	if (!has_home)
		out[o++] = (char *)HOME_ENTRY;
	out[o] = NULL;
	return (int)o;
}
