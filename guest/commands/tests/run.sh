#!/bin/sh
# Tests hs-run and hs-choose on this computer (Linux or macOS), dynamically linked. Usage: run.sh [CC]   (default cc)
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
CC=${1:-cc}
OUT=$(mktemp -d "${TMPDIR:-/tmp}/hs-commands.XXXXXX")
trap 'rm -rf "$OUT"' EXIT
F="-std=c11 -O1 -Wall -Wextra -Werror -D_GNU_SOURCE"
cd "$HERE/../src"
$CC $F -o "$OUT/test_mix" "$HERE/test_mix.c" hs_mix.c
$CC $F -o "$OUT/hs-run" hs_run.c hs_setup.c hs_jobs.c hs_mix.c
$CC $F -o "$OUT/hs-choose" hs_choose.c hs_mix.c
"$OUT/test_mix"
python3 -B "$HERE/test_run.py" "$OUT/hs-run" "$OUT/hs-choose"
python3 -B "$HERE/test_planted.py" "$OUT/hs-run"
