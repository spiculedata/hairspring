#!/bin/sh
# Step 2. Builds bhyve, bhyvectl, libvmmapi.so.7, libuvmem.so.1 and vmm.ko from the patched tree. Unprivileged; installs nothing.
#
#   dhyve-build.sh [--pin FILE] [--obj DIR] TREE OUT
#
# TREE  the tree made by dhyve-make-tree.sh (every file the patch touches must still be at its pinned final hash).
# OUT   a directory that does not exist or is empty. Three files go to OUT/bin (bhyve, bhyvectl, vmm.ko) and
#       two to OUT/lib (libvmmapi.so.7, libuvmem.so.1: bhyve needs both at run time); logs go to OUT/logs and the record to OUT/build.manifest.
# --obj the build object directory (default OUT-obj); it must not exist or be empty.
#
# Every output hash is printed with MATCH or DIFFERENT against the hash we recorded. A difference is reported and does
# not fail the build: a different compiler or patch level may legitimately give different bytes. The compiler, the
# freebsd-version output and kern.version are recorded in build.manifest.
DH_NAME=dhyve-build
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"

pin=$here/dhyve.pin obj=''
while [ $# -gt 0 ]; do
  case $1 in
    --pin) [ $# -ge 2 ] || dh_usage "--pin needs a file"; pin=$2; shift 2 ;;
    --obj) [ $# -ge 2 ] || dh_usage "--obj needs a directory"; obj=$2; shift 2 ;;
    --) shift; break ;;
    -*) dh_usage "unknown option $1" ;;
    *) break ;;
  esac
done
[ $# -eq 2 ] || dh_usage "usage: dhyve-build.sh [--pin FILE] [--obj DIR] TREE OUT"
tree_arg=$1 out=$2
[ -n "$obj" ] || obj="$out-obj"

dh_platform_check
[ "$(id -u)" != 0 ] || dh_die "run the build as an ordinary user, not root. It installs nothing."
[ -f "$pin" ] || dh_die "pin file not found: $pin"
tree=$(cd "$tree_arg" 2>/dev/null && pwd -P) || dh_die "not a directory: $tree_arg"

# make cannot be trusted with spaces in SRCTOP or MAKEOBJDIRPREFIX.
for p in "$tree" "$out" "$obj"; do
  dh_path_plain "$p" || dh_die "path not usable for the build (use absolute letters, digits and _ . / - only): $p"
done
for d in "$out" "$obj"; do
  if [ -e "$d" ]; then
    [ -d "$d" ] && [ -z "$(ls -A "$d")" ] || dh_die "$d exists and is not an empty directory; nothing is overwritten"
  fi
done

# Every file the patch touches must be at its pinned final hash. This is checked before the build, after it, and again
# before anything is copied out, so a change made while make runs is seen. (The tree is not a git checkout, so a stray
# extra file is not seen; the build only compiles what the makefiles name.)
recheck_tree() { # WHEN
  if ! diffs=$(dh_check_files "$pin" after 1 "$tree"); then
    printf '%s\n' "$diffs" | sed 's/^/  /' >&2
    dh_die "$tree is not the pinned patched tree ($1). Run dhyve-make-tree.sh first."
  fi
}
recheck_tree "before the build"
dh_note_unchecked_sources

mkdir -p "$out/bin" "$out/lib" "$out/logs" "$obj" || dh_die "cannot make the output directories"

# ---- record the machine ------------------------------------------------------------------------------------------
cc_version=$(cc --version 2>/dev/null | head -n 1)
fbsd_version=$(freebsd-version -kru 2>/dev/null | tr '\n' ' ')
kern_version=$(sysctl -n kern.version 2>/dev/null | tr '\n' ' ')
dh_say "compiler:        ${cc_version:-unknown}"
dh_say "freebsd-version: ${fbsd_version:-unknown}"
dh_say "kern.version:    ${kern_version:-unknown}"

# A test sandbox also needs its own variables to reach the fake commands; a real machine passes none of them.
test_env=''
[ -z "$DHYVE_ROOT" ] || test_env="SB=${SB:-} SB_CALLS=${SB_CALLS:-} SB_FORBIDDEN=${SB_FORBIDDEN:-}"

# ---- build -------------------------------------------------------------------------------------------------------
# run_make NAME SUBDIR: the same make line for each part, as in the recipe. Fails the build if make fails.
run_make() {
  dh_say "building $1"
  # A fixed environment: nothing the caller exported (MAKEFLAGS, CC, CFLAGS, LD_PRELOAD and so on) reaches make.
  # shellcheck disable=SC2086 # $test_env is a list of NAME=value words, empty on a real machine
  if ! env -i PATH="$PATH" HOME="${HOME:-/}" LC_ALL=C LANG=C TMPDIR=/tmp MAKEOBJDIRPREFIX="$obj" $test_env make -C "$tree/$2" SRCTOP="$tree" MK_BHYVE_SNAPSHOT=yes >"$out/logs/$1.log" 2>&1; then
    tail -n 20 "$out/logs/$1.log" >&2
    dh_die "make failed for $1; the full log is $out/logs/$1.log"
  fi
}
run_make libuvmem lib/libuvmem
run_make libvmmapi lib/libvmmapi
run_make bhyve usr.sbin/bhyve
run_make bhyvectl usr.sbin/bhyvectl
run_make vmm sys/modules/vmm

recheck_tree "after the build"
built=$obj$tree/amd64.amd64
copy_out() { # SRC DEST
  [ -f "$1" ] || dh_die "the build did not make $1"
  cp "$1" "$2" || dh_die "cannot copy $1 to $2"
}
copy_out "$built/lib/libvmmapi/libvmmapi.so.7" "$out/lib/libvmmapi.so.7"
copy_out "$built/lib/libuvmem/libuvmem.so.1" "$out/lib/libuvmem.so.1"
copy_out "$built/usr.sbin/bhyve/bhyve" "$out/bin/bhyve"
copy_out "$built/usr.sbin/bhyvectl/bhyvectl" "$out/bin/bhyvectl"
copy_out "$built/sys/modules/vmm/vmm.ko" "$out/bin/vmm.ko"

# ---- hashes and the record ---------------------------------------------------------------------------------------
{
  printf 'compiler %s\n' "${cc_version:-unknown}"
  printf 'freebsd-version %s\n' "${fbsd_version:-unknown}"
  printf 'kern.version %s\n' "${kern_version:-unknown}"
} >"$out/build.manifest"
differences=0
report() { # NAME FILE
  got=$(dh_sha256 "$2")
  rec=$(dh_pin_built "$pin" "$1")
  if [ -z "$rec" ]; then
    verdict="no recorded hash"
  elif [ "$rec" = "$got" ]; then
    verdict="MATCH the recorded hash"
  else
    verdict="DIFFERENT from the recorded $rec"
    differences=$((differences + 1))
  fi
  dh_say "$1 sha256 $got  $verdict"
  printf 'sha256 %s %s\n' "$got" "$1" >>"$out/build.manifest"
}
report bhyve "$out/bin/bhyve"
report bhyvectl "$out/bin/bhyvectl"
report libvmmapi.so.7 "$out/lib/libvmmapi.so.7"
report libuvmem.so.1 "$out/lib/libuvmem.so.1"
report vmm.ko "$out/bin/vmm.ko"
if [ "$differences" -gt 0 ]; then
  dh_say "note: $differences file(s) differ from our recorded build. This is reported, not an error: a different compiler, patch level or build path can change the bytes, and the build itself is not wrong. It does mean these files are not the build we tested, so do not load them as if they were. Your own hashes are in $out/build.manifest and are what the later steps use."
fi
dh_say "done: $out"
