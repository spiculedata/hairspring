#!/bin/sh
# Host unit tests: framing, escaping, the seeded stream, the schedule plan, the data-file parsing and the fault schedule. Plain C11, no
# Linux calls, so they run on macOS and on Linux. Usage: run_unit.sh [CC]   (default cc)
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
CC=${1:-cc}
OUT=${TMPDIR:-/tmp}/hs-unit.$$
mkdir -p "$OUT"
trap 'rm -rf "$OUT"' EXIT
fail=0
for t in frame rng args tree ready autogroup fields branch ask plan compose copy seedfile faults; do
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
	branch) srcs="$HERE/../src/hs_branch.c $HERE/../src/hs_ready.c $HERE/../src/hs_rng.c" ;;
	esac
	libs=""
	{ [ "$t" = rng ] || [ "$t" = branch ]; } && libs="-lm"
	$CC -std=c11 -O1 -Wall -Wextra -Werror -o "$OUT/test_$t" "$HERE/test_$t.c" $srcs $libs
	if [ "$t" = tree ]; then
		"$OUT/test_$t" "$HERE/tree_fixtures.txt" || fail=1
	elif [ "$t" = faults ]; then
		"$OUT/test_$t" "$HERE/fault_fixtures.txt" || fail=1
	else
		"$OUT/test_$t" || fail=1
	fi
done
exit $fail
