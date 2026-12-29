#!/bin/sh
# Usage: sh tests/test_check_kit_tag.sh   (from guest/dhyve). Tests scripts/check-kit-tag.sh: empty, wrong and right KIT_TAG.
HERE=$(cd "$(dirname "$0")" && pwd)
C=$HERE/../../../scripts/check-kit-tag.sh
T=$(mktemp -d) || exit 1; trap 'rm -rf "$T"' EXIT
fail=0
t() { # name want-rc want-text cmd...
	n=$1; w=$2; x=$3; shift 3
	o=$("$@" 2>&1); rc=$?
	if [ "$rc" = "$w" ] && printf '%s' "$o" | grep -q -- "$x"; then echo "PASS $n"; else echo "FAIL $n (rc=$rc: $o)"; fail=1; fi
}
printf 'KIT_TAG=""\n' > "$T/empty"; printf 'KIT_TAG="v0.1.0"\n' > "$T/right"; printf 'KIT_TAG="v0.0.9"\n' > "$T/wrong"
t empty-fails 1 'is empty. Set KIT_TAG="v0.1.0"' sh "$C" v0.1.0 "$T/empty"
t wrong-fails 1 'is "v0.0.9" but the tag being released is "v0.1.0"' sh "$C" v0.1.0 "$T/wrong"
t right-passes 0 'KIT_TAG is v0.1.0' sh "$C" v0.1.0 "$T/right"
t empty-warn-only 0 'warning: KIT_TAG' sh "$C" v0.1.0 --warn "$T/empty"
t wrong-warn-only 0 'warning: KIT_TAG' sh "$C" v0.1.0 --warn "$T/wrong"
t no-tag-usage 2 usage sh "$C"
t real-script-readable 1 'KIT_TAG' sh "$C" v9.9.9
exit $fail
