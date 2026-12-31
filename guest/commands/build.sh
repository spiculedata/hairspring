#!/bin/sh
# Builds hs-run and hs-choose: static x86-64 Linux programs that need nothing in the image they are put into.
# Usage: build.sh --cc CC --out DIR     (CC links static musl programs, for example gcc in an Alpine container)
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
CC=""
OUT=""
while [ $# -gt 0 ]; do
	case "$1" in
	--cc) CC=$2; shift 2 ;;
	--out) OUT=$2; shift 2 ;;
	*) echo "unknown argument: $1" >&2; exit 2 ;;
	esac
done
[ -n "$CC" ] && [ -n "$OUT" ] || { echo "usage: build.sh --cc CC --out DIR" >&2; exit 2; }
mkdir -p "$OUT"
build() { # build NAME SOURCES...
	name=$1
	shift
	[ ! -e "$OUT/$name" ] || { echo "$OUT/$name exists; give another folder" >&2; exit 2; }
	"$CC" -std=c11 -O2 -Wall -Wextra -Werror -static -fno-ident "-ffile-prefix-map=$HERE=/src" -D_GNU_SOURCE -o "$OUT/$name" "$@" -Wl,--build-id=none -s
}
cd "$HERE/src"
build hs-run hs_run.c hs_setup.c hs_jobs.c hs_mix.c
build hs-choose hs_choose.c hs_mix.c
