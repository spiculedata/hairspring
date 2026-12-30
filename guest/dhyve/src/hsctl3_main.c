// hsctl3: the guest helper program (static musl, x86-64 Linux). The real hardware operations are in hsctl3_real.c.
// Original work of this project; it contains no code from the Linux kernel, QEMU, bhyve or dhyve. The fw_cfg port numbers it
// uses are those of the published QEMU fw_cfg interface, and the VMCALL numbers are those of the dhyve guest interface.
#include "hsctl3_core.h"
#include "hsctl3_real.h"

#include <stdio.h>

int main(int argc, char **argv)
{
	return hsctl3_run(&hs_real_ops, argc, argv, stdin, stdout);
}
