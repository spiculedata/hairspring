#!/bin/sh
# Generic init for running one user program in the guest (dhyve user-program mode). It replaces the init of the
# base image; the base image supplies busybox and hsctl3. Written for BusyBox ash.
# Before HS_READY (the prepare run; c1 is saved at the line HS_READY):
#   mounts, runner read (fw_cfg opt/hs/runner: ...01 = QEMU, ...02 = dhyve), HS_RUNNER line, a blocking read of one
#   byte from /dev/random (the kernel random generator is ready before c1 is saved), the line HS_USER_GUEST 1, then
#   hs-launch check. A failed check prints HS_LAUNCH_FAIL <stage> <errno> (from hs-launch) and powers off with no HS_READY.
# After HS_READY (each restore): read_fields (prints one HS_JOB line), then hs-launch run <seed>. hs-launch prints the
#   framed output and the one HS_EXIT, last. This script prints no HS_EXIT: a failure of its own is HS_LAUNCH_FAIL.
# Ready mode (experimental; off unless the image's hs/ folder holds a `ready` file): after hs-launch check, init hands the whole
#   run to `hs-launch ready-run`. The program is started before the stop, says it is ready by writing `ready` to /dev/hs/ready,
#   and hs-launch prints HS_READY itself (the machine is saved at that line); after a restore hs-launch reads the fw_cfg fields
#   (the program's root has no hsctl3), prints HS_JOB, switches the seeded parts on and gives the seed to /dev/hs/seed. Init prints no
#   HS_READY and reads no field in that mode.
# Exit codes (hsctl3 exit under dhyve): hs-launch's own (the program's status, 125, 126 or 2), 2 unknown runner,
#   3 an fw_cfg read failed or the seed field is not 20 digits, 4 the /dev/random wait failed.
# Test seams, taken from the kernel command line (which the harness fixes; it sets none): HS_HSCTL3 and HS_LAUNCH name
#   the binaries (HS_BUSYBOX the busybox for the random wait); HS_READY_FILE names the ready-mode file (default /hs/ready); HS_LAUNCH_OFF is passed to hs-launch as --off (test only: turns the seeded mechanisms off).
HSCTL=${HS_HSCTL3:-/hsctl3}
LAUNCH=${HS_LAUNCH:-/hs-launch}
BUSYBOX=${HS_BUSYBOX:-/bin/busybox}
runner=""

finish() {
	frc=$1
	case "$runner" in
	00000000000000000002) "$HSCTL" exit "$frc" ;;
	esac
	poweroff -f
	exit "$frc"
}

# read_fields: the five reads in order, then the HS_JOB line; exit 3 when any read failed. Sets JOB PLAN SEED.
read_fields() {
	JOB=$("$HSCTL" get opt/hs/job 20); r2=$?
	PLAN=$("$HSCTL" get opt/hs/plan 64); r3=$?
	OVR=$("$HSCTL" get opt/hs/override 34); r4=$?
	TRIG=$("$HSCTL" get opt/hs/trigger 20); r5=$?
	SEED=$("$HSCTL" get opt/hs/seed 20); r6=$?
	: "$PLAN" "$OVR" "$TRIG"  # read for the fixed fw_cfg set, not used
	echo "HS_JOB $JOB rc=$((r2 + r3 + r4 + r5 + r6))"
	if [ $((r2 + r3 + r4 + r5 + r6)) -ne 0 ]; then
		echo "HS_LAUNCH_FAIL fwcfg 0"
		finish 3
	fi
}

# check_seed: exactly 20 digits, else exit 3. Zeros are stripped as text, keeping at least one digit. Sets seedtxt.
check_seed() {
	case "$SEED" in
	*[!0-9]*) echo "HS_LAUNCH_FAIL seed 0"; finish 3 ;;
	esac
	[ "${#SEED}" -eq 20 ] || { echo "HS_LAUNCH_FAIL seed 0"; finish 3; }
	seedtxt=$SEED
	while [ "${#seedtxt}" -gt 1 ] && [ "${seedtxt#0}" != "$seedtxt" ]; do
		seedtxt=${seedtxt#0}
	done
}

mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev 2>/dev/null
{ echo 0 > /proc/sys/kernel/randomize_va_space; } 2>/dev/null
{ echo 1 > /proc/sys/kernel/printk; } 2>/dev/null
runner=$("$HSCTL" get opt/hs/runner 20)
rrc=$?
echo "HS_RUNNER $runner rc=$rrc"
case "$runner" in
00000000000000000001) ;;
00000000000000000002) ;;
*)
	echo "HS_RUNNER_UNKNOWN"
	if [ "$rrc" -ne 0 ]; then RC=3; else RC=2; fi
	runner=""
	finish "$RC"
	;;
esac
# Wait for the kernel random generator before c1 is saved. Silent.
"$BUSYBOX" dd if=/dev/random of=/dev/null bs=1 count=1 2>/dev/null
wrc=$?
if [ "$wrc" -ne 0 ]; then
	echo "HS_LAUNCH_FAIL entropy-wait 0"
	finish 4
fi
echo "HS_USER_GUEST 1"
"$LAUNCH" check
crc=$?
if [ "$crc" -ne 0 ]; then
	finish "$crc"
fi
if [ -e "${HS_READY_FILE:-/hs/ready}" ]; then
	if [ -n "${HS_LAUNCH_OFF:-}" ]; then
		"$LAUNCH" ready-run --off "$HS_LAUNCH_OFF"
	else
		"$LAUNCH" ready-run
	fi
	finish $?
fi
echo HS_READY
# ---- everything below runs after the first stop: a restore's whole program ----
read_fields
check_seed
if [ -n "${HS_LAUNCH_OFF:-}" ]; then
	"$LAUNCH" run --off "$HS_LAUNCH_OFF" "$seedtxt"
else
	"$LAUNCH" run "$seedtxt"
fi
finish $?
