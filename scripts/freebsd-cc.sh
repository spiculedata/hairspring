#!/bin/sh
# C compiler and linker driver for cross-building Hairspring for FreeBSD 15 on x86-64 from another system (the release
# workflow's freebsd-x86_64 job). It needs clang and lld and a sysroot unpacked from FreeBSD's base.txz (see release.yml).
#   FREEBSD_SYSROOT   the folder holding lib, usr/lib and usr/include from base.txz (required)
#   FREEBSD_CC_FLAGS  extra flags, split on spaces (optional; for example -B DIR to find a linker)
set -eu
: "${FREEBSD_SYSROOT:?set FREEBSD_SYSROOT to the unpacked FreeBSD sysroot}"
# FREEBSD_CC_FLAGS is meant to split into words.
# shellcheck disable=SC2086
exec clang --target=x86_64-unknown-freebsd15 --sysroot="$FREEBSD_SYSROOT" -fuse-ld=lld ${FREEBSD_CC_FLAGS:-} "$@"
