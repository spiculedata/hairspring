#!/bin/sh
# Builds the guest kit: hsctl3 and hs-launch with a static musl compiler (from public source), the two init scripts, a NOTICE,
# musl's copyright notice and SHA256SUMS, and the example program (lost-update, its source and a ready hairspring.toml), and
# packs them into one archive. The programs are built twice, in two folders, and the two builds must be byte for byte equal
# or the script stops.
#
#   build_kit.sh --cc gcc --out DIR [--musl-copyright FILE]
#
# --cc          a compiler driver that links static x86-64 musl programs. The release job uses gcc inside a pinned Alpine
#               container (see release.yml); see docs/experimental-dhyve-backend.md for the exact versions.
# --musl-copyright   musl's COPYRIGHT file (default: kit/MUSL-COPYRIGHT, taken from the musl 1.2.5 source)
# --out         a new folder; the kit archive is DIR/hairspring-dhyve-guest-kit.tar.gz (DIR/kit holds the same files)
# Needs a GNU or BSD tar, gzip -n, cmp, and sha256sum or shasum. Flags are those the tested image was built with.
set -eu
umask 022
LC_ALL=C
export LC_ALL TZ=UTC
HERE=$(cd "$(dirname "$0")" && pwd)
CC="" MUSL="" OUT=""
while [ $# -gt 0 ]; do
	case $1 in
	--cc) CC=$2; shift 2 ;;
	--musl-copyright) MUSL=$2; shift 2 ;;
	--out) OUT=$2; shift 2 ;;
	*) echo "unknown argument: $1" >&2; exit 2 ;;
	esac
done
[ -n "$MUSL" ] || MUSL=$HERE/kit/MUSL-COPYRIGHT
[ -n "$CC" ] && [ -n "$OUT" ] || { echo "usage: build_kit.sh --cc CC --out DIR [--musl-copyright FILE]" >&2; exit 2; }
command -v "$CC" > /dev/null 2>&1 || { echo "missing compiler $CC" >&2; exit 2; }
[ -f "$MUSL" ] || { echo "missing $MUSL" >&2; exit 2; }
[ ! -e "$OUT" ] || { echo "$OUT exists; give a new folder" >&2; exit 2; }
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
sha() { if command -v sha256sum > /dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

build() { # build DIR
	mkdir -p "$1"
	"$CC" -std=c11 -O2 -Wall -Wextra -Werror -static -fno-ident "-ffile-prefix-map=$HERE=/src" -D_GNU_SOURCE \
		-o "$1/hsctl3" "$HERE/src/hsctl3_main.c" "$HERE/src/hsctl3_core.c" "$HERE/src/hsctl3_real.c" -Wl,--build-id=none -s
	"$CC" -std=c11 -O2 -Wall -Wextra -Werror -static -fno-ident "-ffile-prefix-map=$HERE=/src" -D_GNU_SOURCE \
		-DHS_RNG_PHASE=1 -DHS_PREEMPT=1 -o "$1/hs-launch" \
		"$HERE/src/hs_launch.c" "$HERE/src/hs_rng.c" "$HERE/src/hs_frame.c" "$HERE/src/hs_args.c" "$HERE/src/hs_root.c" \
		"$HERE/src/hs_tree.c" "$HERE/src/hs_ready.c" "$HERE/src/hs_fields.c" "$HERE/src/hs_console.c" "$HERE/src/hs_pump.c" "$HERE/src/hs_oom.c" "$HERE/src/hs_ready_run.c" "$HERE/src/hs_autogroup.c" "$HERE/src/hsctl3_core.c" "$HERE/src/hsctl3_real.c" "$HERE/src/hs_preempt.c" -Wl,--build-id=none -s
	"$CC" -std=c11 -O2 -Wall -Wextra -Werror -static -pthread -fno-ident "-ffile-prefix-map=$HERE=/src" -D_GNU_SOURCE \
		-o "$1/lost-update" "$HERE/programs/lost_update.c" -Wl,--build-id=none -s
}
build "$OUT/build1"
build "$OUT/build2"
for f in hsctl3 hs-launch lost-update; do
	cmp "$OUT/build1/$f" "$OUT/build2/$f" || { echo "the two builds of $f differ; no kit was made" >&2; exit 3; }
done
echo "two builds equal: hsctl3 $(sha "$OUT/build1/hsctl3")  hs-launch $(sha "$OUT/build1/hs-launch")  lost-update $(sha "$OUT/build1/lost-update")"

K=$OUT/kit
mkdir "$K"
cp "$OUT/build1/hsctl3" "$OUT/build1/hs-launch" "$OUT/build1/lost-update" "$K/"
cp "$HERE/programs/lost_update.c" "$K/lost-update.c"
cp "$HERE/kit/hairspring.toml" "$K/hairspring.toml"
cp "$HERE/init/base-init.sh" "$K/base-init"
cp "$HERE/init/init.sh" "$K/init"
cp "$HERE/kit/NOTICE" "$K/NOTICE"
cp "$MUSL" "$K/MUSL-COPYRIGHT"
chmod 0755 "$K/hsctl3" "$K/hs-launch" "$K/lost-update" "$K/base-init" "$K/init"
chmod 0644 "$K/NOTICE" "$K/MUSL-COPYRIGHT" "$K/lost-update.c" "$K/hairspring.toml"
( cd "$K" && for f in MUSL-COPYRIGHT NOTICE base-init hairspring.toml hs-launch hsctl3 init lost-update lost-update.c; do printf '%s  %s\n' "$(sha "$f")" "$f"; done > SHA256SUMS )
chmod 0644 "$K/SHA256SUMS"
touch -t 202601010000 "$K"/*
if tar --version 2> /dev/null | grep -q GNU; then
	( cd "$K" && tar --owner=0 --group=0 --numeric-owner --format=ustar -cf - MUSL-COPYRIGHT NOTICE SHA256SUMS base-init hairspring.toml hs-launch hsctl3 init lost-update lost-update.c ) | gzip -n -9 > "$OUT/hairspring-dhyve-guest-kit.tar.gz"
else
	( cd "$K" && tar --uid 0 --gid 0 --numeric-owner --format ustar -cf - MUSL-COPYRIGHT NOTICE SHA256SUMS base-init hairspring.toml hs-launch hsctl3 init lost-update lost-update.c ) | gzip -n -9 > "$OUT/hairspring-dhyve-guest-kit.tar.gz"
fi
rm -rf "$OUT/build1" "$OUT/build2"
echo "kit: $OUT/hairspring-dhyve-guest-kit.tar.gz  $(wc -c < "$OUT/hairspring-dhyve-guest-kit.tar.gz" | tr -d ' ') bytes  sha256 $(sha "$OUT/hairspring-dhyve-guest-kit.tar.gz")"
