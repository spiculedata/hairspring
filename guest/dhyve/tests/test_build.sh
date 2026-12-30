#!/bin/bash
# Build tests: the guest sources compile clean (-Wall -Wextra -Werror) in all three feature sets, and two builds of the
# image are byte-equal (in two output folders of different depth, and from a copy of the sources at another path).
# Usage: test_build.sh BASE.cpio CPIO_TOOL CC SCRATCHDIR
set -euo pipefail
BASE=${1:?base initrd} TOOL=${2:?cpio tool} CC=${3:?compiler} SCRATCH=${4:?scratch dir}
HERE=$(cd "$(dirname "$0")" && pwd)
GUEST=$(dirname "$HERE")
rm -rf "$SCRATCH/bt"; mkdir -p "$SCRATCH/bt"
fail=0
for f in both 1a 1b; do
	"$GUEST/build_image.sh" --base "$BASE" --cpio-tool "$TOOL" --cc "$CC" --out "$SCRATCH/bt/f-$f" --features "$f" >/dev/null || { echo "FAIL compile features=$f"; fail=1; continue; }
	echo "ok compile features=$f $(shasum -a 256 "$SCRATCH/bt/f-$f/bin/hs-launch" | cut -c1-16)"
done
"$GUEST/build_image.sh" --base "$BASE" --cpio-tool "$TOOL" --cc "$CC" --out "$SCRATCH/bt/a" --test-programs >/dev/null
"$GUEST/build_image.sh" --base "$BASE" --cpio-tool "$TOOL" --cc "$CC" --out "$SCRATCH/bt/deeper/still/b" --test-programs >/dev/null
mkdir -p "$SCRATCH/bt/copy/elsewhere"; cp -R "$GUEST" "$SCRATCH/bt/copy/elsewhere/dhyve"
"$SCRATCH/bt/copy/elsewhere/dhyve/build_image.sh" --base "$BASE" --cpio-tool "$TOOL" --cc "$CC" --out "$SCRATCH/bt/c" --test-programs >/dev/null
for f in bin/hs-launch root/init extra.cpio initrd.cpio bin/test/hs-case bin/test/lost-update bin/test/hs-ready-case; do
	cmp "$SCRATCH/bt/a/$f" "$SCRATCH/bt/deeper/still/b/$f" && echo "equal $f (other output folder)" || fail=1
	cmp "$SCRATCH/bt/a/$f" "$SCRATCH/bt/c/$f" && echo "equal $f (sources at another path)" || fail=1
done
# the three feature sets give three different launchers
a=$(shasum -a 256 "$SCRATCH/bt/f-both/bin/hs-launch" | cut -c1-64); b=$(shasum -a 256 "$SCRATCH/bt/f-1a/bin/hs-launch" | cut -c1-64); c=$(shasum -a 256 "$SCRATCH/bt/f-1b/bin/hs-launch" | cut -c1-64)
[ "$a" != "$b" ] && [ "$a" != "$c" ] && [ "$b" != "$c" ] || { echo "FAIL feature sets are not distinct"; fail=1; }
exit $fail
