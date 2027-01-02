/* The fault schedule as the host writes it (hairspring-core, src/faults; experimental, used by hs-supervise). There is one way
 * to write a schedule and anything else is refused, so that both sides always mean the same faults. Pure C, no system calls.
 *   hs-faults 1
 *   run <window ns> <test|asked>
 *   fault <number> <kind> <service> <network or -> <start ns> <length ns> <amount> <seed>
 *   end <count>
 * A clock's service is `-` too, and its amount may have a minus sign. A partition has its two groups in place of the service and the
 * network: each a number with one bit for each service, the lowest for service 0, and first the one with the lowest service.
 * followed by spaces up to HS_FAULTS_FIELD bytes. Tested with tests/fault_fixtures.txt, which the host's tests read too. */
#ifndef HS_FAULTS_H
#define HS_FAULTS_H

#include <stddef.h>
#include <stdint.h>

#define HS_FAULTS_FIELD 4096
#define HS_FAULTS_MAX 32
#define HS_FAULT_NUMBER_MAX 99

typedef enum { HS_KILL, HS_RESTART, HS_PAUSE, HS_CUT, HS_DELAY, HS_LOSS, HS_CLOCK, HS_PARTITION } hs_fault_kind;

typedef struct {
	int number; /* 1 to HS_FAULT_NUMBER_MAX, rising */
	hs_fault_kind kind;
	int service;        /* -1 for a clock, which is the whole machine's, and for a partition */
	int network;        /* -1 for a fault of the service itself */
	uint32_t group[2];  /* of a partition: the services on each side, one bit for each; else 0 */
	uint64_t start_ns;  /* from the start of the window */
	uint64_t length_ns; /* 0 for a kill, which does not end */
	int32_t amount;     /* microseconds for a delay, packets in a thousand for a loss, milliseconds for a clock (below 0: backwards) */
	uint64_t seed;      /* what the packet loss draws from */
} hs_fault;

typedef struct {
	uint64_t window_ns;
	int asked; /* the window begins when the test asks, not as it starts */
	size_t n;
	hs_fault f[HS_FAULTS_MAX]; /* in the order they start */
} hs_faults;

const char *hs_fault_name(hs_fault_kind kind);

/* Reads len bytes. 0, or the number of the line (from 1) that is wrong; out then holds nothing of use. */
int hs_faults_read(const char *text, size_t len, hs_faults *out);

/* What `old` becomes when a trial goes on with a new seed whose schedule is `next`, at_ns into the window (begun = 0: before
 * it). What has begun stays; the rest comes from `next`, numbered on from the highest that stays. The same rule as the host's
 * Schedule::branched. 0, or -1 when the two windows differ. out may be neither of the others unless -1 is the answer. */
int hs_faults_branch(const hs_faults *old, int begun, uint64_t at_ns, const hs_faults *next, hs_faults *out);

#endif
