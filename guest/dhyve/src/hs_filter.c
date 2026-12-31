#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_filter.h"

#include <errno.h>
#include <stddef.h>
#include <sys/prctl.h>

#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>

/* A call's number for 64-bit programs and for 32-bit ones; -1 where there is none. By number, because no one header has both. */
typedef struct {
	int nr64;
	int nr32;
} call;

static const call REFUSED[] = {
	{248, 286}, /* add_key: keys belong to a user number, and that is the same in every box */
	{249, 287}, /* request_key */
	{250, 288}, /* keyctl */
	{165, 21},  /* mount */
	{166, 52},  /* umount2 */
	{-1, 22},   /* umount */
	{155, 217}, /* pivot_root */
	{428, 428}, /* open_tree */
	{429, 429}, /* move_mount */
	{430, 430}, /* fsopen */
	{431, 431}, /* fsconfig */
	{432, 432}, /* fsmount */
	{433, 433}, /* fspick */
	{442, 442}, /* mount_setattr */
	{272, 310}, /* unshare: a new user namespace would give rights back */
	{308, 346}, /* setns */
	{304, 342}, /* open_by_handle_at: files outside the box */
	{175, 128}, /* init_module */
	{313, 350}, /* finit_module */
	{176, 129}, /* delete_module */
	{246, 283}, /* kexec_load */
	{320, -1},  /* kexec_file_load */
	{169, 88},  /* reboot */
	{172, 110}, /* iopl */
	{173, 101}, /* ioperm */
	{103, 103}, /* syslog */
	{163, 51},  /* acct */
	{179, 131}, /* quotactl */
	{443, 443}, /* quotactl_fd */
	{167, 87},  /* swapon */
	{168, 115}, /* swapoff */
	{153, 111}, /* vhangup */
	{164, 79},  /* settimeofday */
	{227, 264}, /* clock_settime */
	{-1, 404},  /* clock_settime64 */
	{-1, 25},   /* stime */
	{321, 357}, /* bpf */
	{298, 336}, /* perf_event_open */
	{323, 374}, /* userfaultfd */
	{425, 425}, /* io_uring_setup */
	{426, 426}, /* io_uring_enter */
	{427, 427}, /* io_uring_register */
};
#define NREFUSED (sizeof(REFUSED) / sizeof(REFUSED[0]))
#define CLONE_64 56
#define CLONE_32 120
#define CLONE3 435
#define NEW_NAMESPACES 0x7e020000u /* CLONE_NEWNS, NEWCGROUP, NEWUTS, NEWIPC, NEWUSER, NEWPID, NEWNET */
#define X32_BIT 0x40000000u

#define LOAD(field) (struct sock_filter)BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, field))
#define ANSWER(what) (struct sock_filter)BPF_STMT(BPF_RET | BPF_K, what)
#define SAY_ERROR(e) ANSWER(SECCOMP_RET_ERRNO | (e))

/* The rules for one kind of program, with the call's number loaded. Every way through them ends in an answer. */
static size_t rules(struct sock_filter *f, int is32)
{
	size_t n = 0;
	size_t i;

	if (!is32) {
		f[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, X32_BIT, 0, 1);
		f[n++] = SAY_ERROR(ENOSYS);
	}
	for (i = 0; i < NREFUSED; i++) {
		int nr = is32 ? REFUSED[i].nr32 : REFUSED[i].nr64;

		if (nr < 0)
			continue;
		f[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, (unsigned)nr, 0, 1);
		f[n++] = SAY_ERROR(EPERM);
	}
	/* clone3 has its flags in memory, where a filter cannot look: C libraries fall back to clone when it is not there. */
	f[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, CLONE3, 0, 1);
	f[n++] = SAY_ERROR(ENOSYS);
	f[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, is32 ? CLONE_32 : CLONE_64, 0, 3);
	f[n++] = LOAD(args[0]);
	f[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JSET | BPF_K, NEW_NAMESPACES, 0, 1);
	f[n++] = SAY_ERROR(EPERM);
	f[n++] = ANSWER(SECCOMP_RET_ALLOW);
	return n;
}

int hs_filter_calls(void)
{
	struct sock_filter f[4 * NREFUSED + 32];
	struct sock_fprog prog;
	size_t n = 0;

	f[n++] = LOAD(arch);
	f[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 3, 0);
	f[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_I386, 0, 1);
	f[n++] = (struct sock_filter)BPF_STMT(BPF_JMP | BPF_JA, 0); /* to the rules for 32 bits: how far is set below */
	f[n++] = ANSWER(SECCOMP_RET_KILL_PROCESS);
	f[n++] = LOAD(nr);
	n += rules(f + n, 0);
	f[3].k = (unsigned)(n - 4);
	f[n++] = LOAD(nr);
	n += rules(f + n, 1);
	prog.len = (unsigned short)n;
	prog.filter = f;
	return prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &prog);
}
