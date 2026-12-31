/* What hs-run does with a user's test commands, decided from a seed. Pure C, no system calls: the same seed and the same list
 * of commands give the same decisions on every computer, however fast it is. Only how many rounds fit into the time differs.
 *
 * The middle part of a test is a row of rounds. A round is one `serial` command alone, or some lanes side by side in which
 * `parallel` commands follow each other. `anytime` commands come at moments of their own, beside all of it. */
#ifndef HS_MIX_H
#define HS_MIX_H

#include <stddef.h>
#include <stdint.h>

#define HS_MAX_COMMANDS 64
#define HS_MAX_WIDTH 16
#define HS_LANE_MAX 4 /* commands in one lane of one round */

typedef enum { HS_FIRST, HS_PARALLEL, HS_SERIAL, HS_ANYTIME, HS_EVENTUALLY, HS_FINALLY, HS_KINDS } hs_kind;

typedef struct {
	hs_kind kind;
	const char *name;
	int is_file; /* a file to run as it is; else a line for the shell */
} hs_command;

/* A stream of random numbers. Streams with different names or numbers have nothing to do with each other, so that one more draw
 * in one of them does not move the others. */
typedef struct {
	uint64_t state;
} hs_stream;

void hs_stream_open(hs_stream *s, uint64_t seed, const char *name, uint64_t number);
uint64_t hs_stream_next(hs_stream *s);
/* 0 to n - 1, each equally likely; 0 when n is 0. */
uint64_t hs_stream_below(hs_stream *s, uint64_t n);
/* 0 half of the time, else up to max_ms, with small ones as likely as large ones. */
uint32_t hs_stream_pause_ms(hs_stream *s, uint32_t max_ms);

typedef struct {
	const hs_command *commands;
	size_t count;
	unsigned width;
	uint64_t seed;
	uint8_t in_use[HS_MAX_COMMANDS]; /* the parallel and serial commands this seed uses */
	int end;                         /* the check at the end, or the first of them; -1 for none */
} hs_mix;

typedef struct {
	int command;       /* its place in the list */
	uint32_t pause_ms; /* to wait before it is started */
} hs_step;

typedef struct {
	int serial;     /* one command alone: lane 0 with one step */
	unsigned lanes; /* 0: there is nothing to run in the middle part */
	unsigned steps[HS_MAX_WIDTH];
	hs_step step[HS_MAX_WIDTH][HS_LANE_MAX];
} hs_round;

/* The text of a kind, and the kind of a file or option name; -1 for none. `parallel_smoke.sh` is of the kind `parallel`. */
const char *hs_kind_name(hs_kind k);
int hs_kind_of(const char *word, size_t len);
int hs_kind_of_file(const char *file);

/* 0, or -1 when there are too many commands or the width is not 1 to HS_MAX_WIDTH. */
int hs_mix_init(hs_mix *m, const hs_command *commands, size_t count, unsigned width, uint64_t seed);
/* Round n, from 0. Each can be asked for without those before it. */
void hs_mix_round(const hs_mix *m, uint64_t n, hs_round *out);
/* The i-th check when every one of the chosen kind is asked, from `end` on; -1 after the last. */
int hs_mix_end(const hs_mix *m, unsigned i);
/* The n-th `anytime` command and the time to wait before it. 0, or -1 when there is none. */
int hs_mix_anytime(const hs_mix *m, uint64_t n, hs_step *out);

#endif
