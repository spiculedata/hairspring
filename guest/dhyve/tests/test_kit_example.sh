#!/bin/sh
# Tests that build_kit.sh puts the example (lost-update, its source and a ready hairspring.toml) into the kit, built twice
# shellcheck disable=SC2015,SC2086
# and equal, and that the archive lists exactly the ten plain files get_guest_image.sh expects.
# Usage: sh tests/test_kit_example.sh [CC]   (CC: a compiler driver for static x86-64 musl programs; skips when there is none)
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
CC=${1:-x86_64-linux-musl-gcc}
if ! command -v "$CC" > /dev/null 2>&1; then echo "skip: no compiler $CC"; exit 0; fi
T=$(mktemp -d "${TMPDIR:-/tmp}/kitex.XXXXXX")
trap 'rm -rf "$T"' EXIT
pass=0 fail=0
ok() { pass=$((pass + 1)); printf 'ok   %s\n' "$1"; }
bad() { fail=$((fail + 1)); printf 'FAIL %s\n' "$1"; }
sha() { if command -v sha256sum > /dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

sh "$HERE/build_kit.sh" --cc "$CC" --out "$T/a" > "$T/a.out" 2>&1 && ok "kit builds" || { bad "kit builds"; cat "$T/a.out"; exit 1; }
grep -q 'lost-update ' "$T/a.out" && ok "the two builds of lost-update were compared" || bad "lost-update not in the equality line"
sh "$HERE/build_kit.sh" --cc "$CC" --out "$T/b" > /dev/null 2>&1
[ "$(sha "$T/a/hairspring-dhyve-guest-kit.tar.gz")" = "$(sha "$T/b/hairspring-dhyve-guest-kit.tar.gz")" ] && ok "two runs give the same archive" || bad "archives differ"

want="MUSL-COPYRIGHT NOTICE SHA256SUMS base-init hairspring.toml hs-launch hsctl3 init lost-update lost-update.c"
got=$(tar -tf "$T/a/hairspring-dhyve-guest-kit.tar.gz" | sort | tr '\n' ' ')
[ "$got" = "$(printf '%s\n' $want | sort | tr '\n' ' ')" ] && ok "archive holds the ten expected files" || bad "archive members: $got"
tar -tvf "$T/a/hairspring-dhyve-guest-kit.tar.gz" | grep -qv '^-' && bad "a member is not a plain file" || ok "only plain files"

K=$T/a/kit
cmp -s "$K/lost-update.c" "$HERE/programs/lost_update.c" && ok "the shipped source is the repository's" || bad "source differs"
cmp -s "$K/hairspring.toml" "$HERE/kit/hairspring.toml" && ok "the shipped config is the repository's" || bad "config differs"
[ -x "$K/lost-update" ] && ok "lost-update is executable" || bad "lost-update not executable"
# ELF, 64-bit, little endian, x86-64, and no interpreter (static).
hdr=$(od -An -tx1 -N20 "$K/lost-update" | tr -d ' \n')
case $hdr in 7f454c46020101*3e00) ok "lost-update is a 64-bit x86-64 ELF file" ;; *) bad "ELF header: $hdr" ;; esac
if grep -q 'ld-musl\|ld-linux' "$K/lost-update"; then bad "lost-update names a dynamic loader"; else ok "lost-update names no dynamic loader (static)"; fi
(cd "$K" && while read -r h f; do [ "$(sha "$f")" = "$h" ] || echo "bad $f"; done < SHA256SUMS) > "$T/sums"
[ ! -s "$T/sums" ] && ok "SHA256SUMS matches every file" || bad "SHA256SUMS: $(cat "$T/sums")"
grep -q 'lost-update$' "$K/SHA256SUMS" && ok "SHA256SUMS lists lost-update" || bad "lost-update not in SHA256SUMS"

# --compose: a second archive, and the guest kit stays as it is.
[ ! -e "$T/a/compose-kit" ] && ok "no Compose kit without --compose" || bad "a Compose kit without --compose"
sh "$HERE/build_kit.sh" --cc "$CC" --out "$T/c" --compose > "$T/c.out" 2>&1 && ok "kit builds with --compose" || { bad "--compose"; cat "$T/c.out"; }
cmp -s "$T/a/hairspring-dhyve-guest-kit.tar.gz" "$T/c/hairspring-dhyve-guest-kit.tar.gz" && ok "the guest kit is the same with --compose" || bad "--compose changes the guest kit"
got=$(tar -tf "$T/c/hairspring-dhyve-compose-kit.tar.gz" | tr '\n' ' ')
[ "$got" = "MUSL-COPYRIGHT NOTICE SHA256SUMS hs-supervise " ] && ok "the Compose archive holds its four files" || bad "Compose archive members: $got"
grep -q 'hs-supervise$' "$T/c/compose-kit/SHA256SUMS" && ok "its SHA256SUMS lists hs-supervise" || bad "hs-supervise not in SHA256SUMS"

printf '\n%s passed, %s failed\n' "$pass" "$fail"
[ "$fail" = 0 ]
