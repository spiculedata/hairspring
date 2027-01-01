#!/bin/sh
# Host unit tests: framing, escaping, the seeded stream, the schedule plan, the data-file parsing and the fault schedule. Plain C11, no
# Linux calls, so they run on macOS and on Linux; the last one (box_enter) is for Linux only. Usage: run_unit.sh [CC]   (default cc)
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
CC=${1:-cc}
OUT=${TMPDIR:-/tmp}/hs-unit.$$
mkdir -p "$OUT"
trap 'rm -rf "$OUT"' EXIT
fail=0
for t in frame rng args tree ready autogroup fields branch ask plan compose copy seedfile faults fault_do; do
	case "$t" in
	frame) srcs="$HERE/../src/hs_frame.c" ;;
	rng) srcs="$HERE/../src/hs_rng.c" ;;
	args) srcs="$HERE/../src/hs_args.c" ;;
	tree) srcs="$HERE/../src/hs_tree.c" ;;
	ready) srcs="$HERE/../src/hs_ready.c" ;;
	autogroup) srcs="$HERE/../src/hs_autogroup.c" ;;
	ask) srcs="$HERE/../src/hs_ask.c" ;;
	fields) srcs="$HERE/../src/hs_fields.c $HERE/../src/hs_ready.c" ;;
	plan) srcs="$HERE/../src/hs_plan.c" ;;
	seedfile) srcs="$HERE/../src/hs_seedfile.c" ;;
	copy) srcs="$HERE/../src/hs_copy.c" ;;
	compose) srcs="$HERE/../src/hs_compose.c $HERE/../src/hs_plan.c" ;;
	faults) srcs="$HERE/../src/hs_faults.c $HERE/../src/hs_fault_run.c" ;;
	fault_do) srcs="$HERE/../src/hs_fault_do.c $HERE/../src/hs_faults.c $HERE/../src/hs_fault_run.c" ;;
	branch) srcs="$HERE/../src/hs_branch.c $HERE/../src/hs_ready.c $HERE/../src/hs_rng.c" ;;
	esac
	libs=""
	defs="-D_GNU_SOURCE=" # glibc hides mkstemp, O_CLOEXEC and others with -std=c11; the same words as in the files that define it
	[ "$t" = fault_do ] && defs="$defs -D_DARWIN_C_SOURCE= -DHS_FW_WIDE=4096"
	{ [ "$t" = rng ] || [ "$t" = branch ]; } && libs="-lm"
	$CC -std=c11 -O1 -Wall -Wextra -Werror $defs -o "$OUT/test_$t" "$HERE/test_$t.c" $srcs $libs
	if [ "$t" = tree ]; then
		"$OUT/test_$t" "$HERE/tree_fixtures.txt" || fail=1
	elif [ "$t" = faults ]; then
		"$OUT/test_$t" "$HERE/fault_fixtures.txt" || fail=1
	else
		"$OUT/test_$t" || fail=1
	fi
done
if [ "$(uname)" = Linux ]; then
	S="$HERE/../src"
	$CC -std=c11 -O1 -Wall -Wextra -Werror -D_GNU_SOURCE= -DHS_PREEMPT_SKIP -o "$OUT/test_box_enter" "$HERE/test_box_enter.c" "$S/hs_box.c" "$S/hs_compose.c" \
		"$S/hs_copy.c" "$S/hs_filter.c" "$S/hs_net.c" "$S/hs_plan.c" "$S/hs_preempt.c" "$S/hs_root.c" "$S/hs_seedfile.c"
	"$OUT/test_box_enter" || fail=1
fi
exit $fail
