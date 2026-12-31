#!/bin/sh
# Tests for scripts/stage-compose-kit.sh, with a stand-in archive and stand-in pins. Usage: sh tests/test_stage_compose_kit.sh
# shellcheck disable=SC2015
set -u
HERE=$(cd "$(dirname "$0")/../../.." && pwd)
S=$HERE/scripts/stage-compose-kit.sh
T=$(mktemp -d "${TMPDIR:-/tmp}/stage.XXXXXX"); trap 'rm -rf "$T"' EXIT
fail=0
ok() { printf 'PASS %s\n' "$1"; }
bad() { fail=1; printf 'FAIL %s\n' "$1"; }
pins() { printf 'COMPOSE_KIT_ARCHIVE_BYTES=%s\nCOMPOSE_KIT_ARCHIVE_SHA256=%s\nCOMPOSE_BYTES=%s\nCOMPOSE_SHA256=%s\n' "$1" "$2" "$3" "$4" > "$T/pins"; }
go() { rm -rf "$T/dist"; mkdir "$T/dist"; sh "$S" "$T/kit" "$T/dist" "$T/pins" > "$T/out" 2>&1; }
empty() { [ -z "$(ls "$T/dist")" ]; }
printf 'a kit\n' > "$T/kit"
if command -v sha256sum > /dev/null 2>&1; then h=$(sha256sum "$T/kit" | cut -d' ' -f1); else h=$(shasum -a 256 "$T/kit" | cut -d' ' -f1); fi
pins '""' '""' '""' '""'; go && empty && ok "no pins: nothing staged, no error" || bad "no pins"
pins 6 "$h" 9 x; go && cmp -s "$T/kit" "$T/dist/hairspring-dhyve-compose-kit.tar.gz" && grep -q "^$h  hairspring-dhyve-compose-kit.tar.gz$" "$T/dist/hairspring-dhyve-compose-kit.tar.gz.sha256" && ok "the pinned kit is staged with its hash" || bad "pinned kit"
pins 7 "$h" 9 x; ! go && empty && ok "another size is an error" || bad "size"
pins 6 abc 9 x; ! go && empty && ok "another hash is an error" || bad "hash"
pins 6 "$h" '""' '""'; ! go && empty && ok "half of the pins is an error" || bad "half"
: > "$T/pins"; ! go && empty && ok "a script without the lines is an error" || bad "no lines"
sh "$S" "$T/kit" "$T/dist" > "$T/out" 2>&1; grep -q "pinned: none\|pinned: [0-9a-f]\{64\}" "$T/out" && ok "the real script's lines are read" || bad "real script"
exit $fail
