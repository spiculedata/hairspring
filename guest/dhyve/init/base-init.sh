#!/bin/sh
# Base init of the guest image: a two-role relay used by the base image's own checks. In the shipped image it is replaced at
# boot by the generic init (init/init.sh), which the second archive carries under the same name; it is kept so that the base
# archive is the one the image was tested with. It reads the runner (fw_cfg opt/hs/runner: 1 = QEMU, 2 = dhyve), prints
# lines that begin HS_, and ends with the dhyve exit hypercall through hsctl3 (or poweroff).
# Exit codes: 0 normal, 2 unknown runner or job, 3 an fw_cfg read failed or the seed field is not 20 digits, 4 inbox refused
#   or no value, 5 hsctl3 ready returned non-zero at the role's second stop (runner 2).
# Test seam: HS_HSCTL3 names the hsctl3 binary (default /hsctl3).
HSCTL=${HS_HSCTL3:-/hsctl3}
RC=0
runner=""

finish() {
	frc=$1
	if [ "$frc" -gt 128 ] && [ "$frc" -le 192 ]; then
		echo "HS_EXIT 0 $((frc - 128))"
	else
		echo "HS_EXIT $frc 0"
	fi
	case "$runner" in
	00000000000000000002) "$HSCTL" exit "$frc" ;;
	esac
	poweroff -f
	exit "$frc"
}

# inbox_bad REASON: print the refusal and end with code 4.
inbox_bad() {
	echo "HS_INBOX_BAD reason=$1"
	finish 4
}

# read_fields: the five reads in order, then the HS_JOB line; exit 3 when any read failed. Sets JOB PLAN SEED.
read_fields() {
	JOB=$("$HSCTL" get opt/hs/job 20); r2=$?
	PLAN=$("$HSCTL" get opt/hs/plan 64); r3=$?
	OVR=$("$HSCTL" get opt/hs/override 34); r4=$?
	TRIG=$("$HSCTL" get opt/hs/trigger 20); r5=$?
	SEED=$("$HSCTL" get opt/hs/seed 20); r6=$?
	: "$OVR" "$TRIG"  # read for the fixed fw_cfg set, not used
	echo "HS_JOB $JOB rc=$((r2 + r3 + r4 + r5 + r6))"
	if [ $((r2 + r3 + r4 + r5 + r6)) -ne 0 ]; then
		finish 3
	fi
}

# check_seed: exactly 20 digits, else exit 3 with no HS_SEED line. Zeros are stripped as text, keeping at least one digit. Sets seedtxt.
check_seed() {
	case "$SEED" in
	*[!0-9]*) finish 3 ;;
	esac
	[ "${#SEED}" -eq 20 ] || finish 3
	seedtxt=$SEED
	while [ "${#seedtxt}" -gt 1 ] && [ "${seedtxt#0}" != "$seedtxt" ]; do
		seedtxt=${seedtxt#0}
	done
	echo "HS_SEED $seedtxt"
}

# parse_carrier: sets n (0 to 3), BODIES (space separated, in order read) and b1 b2 b3; returns 1 for bad-form. No cut, expr or arithmetic on field text.
parse_carrier() {
	n=0
	BODIES=""
	b1=""
	b2=""
	b3=""
	[ "${#PLAN}" -eq 64 ] || return 1
	prest=$PLAN
	while [ "$n" -lt 3 ]; do
		case "$prest" in
		-*) break ;;
		esac
		after=${prest#??????????????????}
		body=${prest%"$after"}
		rest1=${body#?}
		pfrom=${body%"$rest1"}
		rest2=${rest1#?}
		prnd=${rest1%"$rest2"}
		case "$pfrom" in A | B) ;; *) return 1 ;; esac
		case "$prnd" in 1 | 2 | 3) ;; *) return 1 ;; esac
		case "$rest2" in *[!0-9a-f]*) return 1 ;; esac
		[ "${#rest2}" -eq 16 ] || return 1
		n=$((n + 1))
		case "$n" in
		1) b1=$body ;;
		2) b2=$body ;;
		3) b3=$body ;;
		esac
		BODIES="$BODIES $body"
		prest=$after
	done
	case "$prest" in *[!-]*) return 1 ;; esac
	return 0
}

# check_inbox WANT_ROUND: same-role first (any body), then bad-round (any body).
check_inbox() {
	for cb in $BODIES; do
		cbr=${cb#?}
		cbf=${cb%"$cbr"}
		if [ "$cbf" = "$role" ]; then inbox_bad same-role; fi
	done
	for cb in $BODIES; do
		cbr=${cb#?}
		cbn=${cbr%"${cbr#?}"}
		if [ "$cbn" != "$1" ]; then inbox_bad bad-round; fi
	done
}

# echo_inbox: HS_INBOX n=<n> and one HS_INBOX_BODY line per body in the order read.
echo_inbox() {
	echo "HS_INBOX n=$n"
	for cb in $BODIES; do
		echo "HS_INBOX_BODY $cb"
	done
}

# h16 TEXT: sets HV to the first 16 hex digits of SHA-256 over TEXT (no newline). Returns 1 unless the tool gave 64 lower-case hex digits.
h16() {
	hashed=$(printf '%s' "$1" | sha256sum 2>/dev/null)
	hex=${hashed%%[!0-9a-f]*}
	[ "${#hex}" -eq 64 ] || return 1
	tail48=${hex#????????????????}
	HV=${hex%"$tail48"}
	return 0
}

# pair ROUND IN: sets v1 and v2 or ends with the no-value refusal (called after HS_INBOX and its echo lines; nothing of HS_MSG is printed yet).
pair() {
	if ! h16 "HSRELAY2|$seedtxt|$role|$1|1|$2"; then inbox_bad no-value; fi
	v1=$HV
	if ! h16 "HSRELAY2|$seedtxt|$role|$1|2|$v1"; then inbox_bad no-value; fi
	v2=$HV
}

# values_in: the inbox values joined by "," in the order read ("-" when n = 0). Sets VALS.
values_in() {
	VALS=""
	for cb in $BODIES; do
		cbv=${cb#??}
		if [ -z "$VALS" ]; then VALS=$cbv; else VALS="$VALS,$cbv"; fi
	done
	[ -n "$VALS" ] || VALS="-"
}

mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev 2>/dev/null
mount -t tmpfs tmp /tmp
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
echo HS_READY
# ---- everything below runs after the first stop: a restore's whole program (turn 1 of A or B) ----
read_fields
case "$JOB" in
00000000000000000002) role=A ;;
00000000000000000003) role=B ;;
*)
	echo HS_JOB_UNKNOWN
	finish 2
	;;
esac
check_seed
echo "HS_ROLE $role"
parse_carrier || inbox_bad bad-form
if [ "$role" = B ]; then
	# ---- B1: one to three A bodies of round 1; keeps nothing, never stops again ----
	if [ "$n" -eq 0 ]; then inbox_bad no-inbox; fi
	check_inbox 1
	echo_inbox
	values_in
	pair 2 "$VALS"
	echo "HS_MSG B2$v1"
	echo "HS_MSG B2$v2"
	finish 0
fi
# ---- A1: the empty form only ----
if [ "$n" -ne 0 ]; then inbox_bad not-empty; fi
echo_inbox
pair 1 "-"
keep_round=1
keep_a1=$v1
keep_a2=$v2
echo "HS_MSG A1$keep_a1"
echo "HS_MSG A1$keep_a2"
echo "HS_STOP2 vmcall"
case "$runner" in
00000000000000000002)
	"$HSCTL" ready
	if [ $? -ne 0 ]; then finish 5; fi
	;;
esac
# ---- A2: runs after the second stop (a restore of cA1). On runner 1 (QEMU tests) hsctl3 ready is not called and this follows in the same boot. ----
read_fields
case "$JOB" in
00000000000000000002) ;;
*)
	echo HS_JOB_UNKNOWN
	finish 2
	;;
esac
check_seed
echo "HS_ROLE A"
parse_carrier || inbox_bad bad-form
check_inbox 2
echo_inbox
values_in
pair $((keep_round + 2)) "$keep_a2/$VALS"
echo "HS_MSG A$((keep_round + 2))$v1"
echo "HS_MSG A$((keep_round + 2))$v2"
finish 0
