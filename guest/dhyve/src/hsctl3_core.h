// hsctl3 core: verb dispatch for the guest helper. All hardware access goes through struct hs_ops, so a native test can stub every
// port, hypercall and the fw_cfg device; the shipped binary links the SAME hsctl3_core.c with real ops.
//
//   hsctl3 vtime                  print CLOCK_MONOTONIC in ns
//   hsctl3 get NAME WIDTH         print exactly WIDTH bytes of fw_cfg file NAME, then LF (fixed-cost full-directory walk)
//   hsctl3 pause                  runner 1 only: write 1 to the pvpanic port 0x505
//   hsctl3 tee                    runner 1 only: copy stdin lines to stdout and byte by byte to the isa-debugcon port 0xe9
//   hsctl3 ready                  runner 2 only: VMCALL rax=0x100 (READY); the result in RAX is ignored
//   hsctl3 exit RC                runner 2 only: VMCALL rax=0xFF rbx=RC (EXIT); never returns on dhyve
//
// Refusal rule: the runner is read from fw_cfg `opt/hs/runner` (20 bytes, 19 zeros then 1 or 2) INSIDE each port or hypercall verb
// (constant HS_RUNNER_SOURCE). Port verbs (pause, tee) exit 5 when the runner is 2, before any port access other than
// the fw_cfg ports 0x510/0x511 used to read the runner. Hypercall verbs (ready, exit) exit 5 when the runner is 1, before any VMCALL.
// A runner field that is missing, not 20 bytes, or not 1 or 2 exits 3.
//
// Exit codes: 0 ok, 2 usage, 3 fw_cfg file missing, wrong width or bad runner value, 4 iopl failed, 5 refused, 6 VMCALL returned from exit.
#ifndef HSCTL3_CORE_H
#define HSCTL3_CORE_H

#include <stdio.h>

#define HS_EXIT_OK 0
#define HS_EXIT_USAGE 2
#define HS_EXIT_FWCFG 3
#define HS_EXIT_IOPL 4
#define HS_EXIT_REFUSED 5
#define HS_EXIT_VMCALL_RETURNED 6
#define HS_RUNNER_SOURCE "fw_cfg opt/hs/runner read inside each port/hypercall verb"

struct hs_ops {
	int (*iopl_all)(void);                                   // 0 on success
	unsigned char (*inb)(unsigned short port);
	void (*outb)(unsigned char value, unsigned short port);
	void (*outw)(unsigned short value, unsigned short port);
	long (*vmcall)(unsigned long nr, unsigned long arg);      // returns RAX
	long long (*vtime_ns)(void);
};

int hsctl3_run(const struct hs_ops *ops, int argc, char **argv, FILE *in, FILE *out);

#endif
