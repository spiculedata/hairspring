// hsctl3: the guest helper program (static musl, x86-64 Linux). The real hardware operations around hsctl3_core.c.
// Original work of this project; it contains no code from the Linux kernel, QEMU, bhyve or dhyve. The fw_cfg port numbers it
// uses are those of the published QEMU fw_cfg interface, and the VMCALL numbers are those of the dhyve guest interface.
#include "hsctl3_core.h"

#include <stdio.h>
#include <sys/io.h>
#include <time.h>

static int real_iopl(void)
{
	return iopl(3);
}

static unsigned char real_inb(unsigned short port)
{
	return inb(port);
}

static void real_outb(unsigned char value, unsigned short port)
{
	outb(value, port);
}

static void real_outw(unsigned short value, unsigned short port)
{
	outw(value, port);
}

static long real_vmcall(unsigned long nr, unsigned long arg)
{
	unsigned long rax = nr;
	__asm__ volatile("vmcall" : "+a"(rax) : "b"(arg) : "memory");
	return (long)rax;
}

static long long real_vtime(void)
{
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000000000LL + ts.tv_nsec;
}

int main(int argc, char **argv)
{
	static const struct hs_ops ops = {real_iopl, real_inb, real_outb, real_outw, real_vmcall, real_vtime};
	return hsctl3_run(&ops, argc, argv, stdin, stdout);
}
