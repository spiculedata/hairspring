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

mkdir -p "$out/bin" "$out/lib" "$out/logs" "$obj/tmp" || dh_die "cannot make the output directories"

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

# ---- headers -----------------------------------------------------------------------------------------------------
# The programs and libraries include kernel headers as <machine/...>, <x86/...>, <dev/...> and <sys/...>. The makefiles
# alone would take most of them from /usr/include, which holds the release's headers and not the patched ones. So these
# folders of the patched tree come first on the include path of everything but the module, which never uses /usr/include.
# The folder is below $obj$tree because the makefiles take that path out of the debug data.
inc=$obj$tree/patched-include
user_cflags="-O2 -pipe -I$inc -I$tree/sys -I$tree/lib/libvmmapi"
make_headers() {
  { mkdir -p "$inc" && ln -s "$tree/sys/amd64/include" "$inc/machine" && ln -s "$tree/sys/x86/include" "$inc/x86"; } ||
    dh_die "cannot make $inc"
}

# in_tree HEADER: the file of the tree that is installed as /usr/include/HEADER, whether or not it exists.
in_tree() {
  case $1 in
    machine/*) echo "sys/amd64/include/${1#machine/}" ;;
    x86/*) echo "sys/x86/include/${1#x86/}" ;;
    */*) echo "sys/$1" ;;
    *) echo "lib/libvmmapi/$1" ;;
  esac
}

# The headers that the patch changes and that a program can include, by the name it includes them with.
patched_headers() {
  dh_pin_after "$pin" 1 | while read -r _sha _path; do
    case $_path in
      sys/amd64/include/*.h) echo "machine/${_path#sys/amd64/include/}" ;;
      sys/x86/include/*.h) echo "x86/${_path#sys/x86/include/}" ;;
      sys/amd64/* | sys/x86/*) ;;
      sys/*/*.h) echo "${_path#sys/}" ;;
      lib/libvmmapi/*/*) ;;
      lib/libvmmapi/*.h) echo "${_path#lib/libvmmapi/}" ;;
    esac
  done
}

# Before anything is compiled: with the flags that make will use for this part, the compiler must find each header the
# patch changes in the tree. -H prints the path of each header it opens; the first one is the header asked for.
check_header_path() { # NAME SUBDIR
  _flags=$(part_make "$2" -V CFLAGS 2>"$out/logs/$1.flags.err") && [ -n "$_flags" ] || dh_die "make does not tell the compiler flags of $1; see $out/logs/$1.flags.err"
  _words=''
  for _w in $_flags; do
    case $_w in -I?* | -D?* | -nostdinc | -isystem?* | --sysroot=*) _words="$_words $_w" ;; esac
  done
  for _h in $(patched_headers); do
    # shellcheck disable=SC2086 # a list of flags
    _got=$(cd "$tree/$2" && printf '#include <%s>\n' "$_h" | cc $_words -H -E -x c - 2>&1 >/dev/null | sed -n 's/^\. //p' | head -n 1)
    if [ -z "$_got" ] || ! [ "$_got" -ef "$tree/$(in_tree "$_h")" ]; then
      dh_die "$1 would be compiled with ${_got:-no} <$_h> and not with the patched one of $tree. Nothing was compiled."
    fi
  done
}

# After a part is built: the lists of headers that the compiler wrote, one for each object. A header that in_tree finds
# in the tree by its installed name (machine/..., x86/..., another folder of sys/, or one of libvmmapi) must not come
# from /usr/include. Not seen: a header that is also installed under a short name, such as <errno.h> for sys/errno.h,
# and those of other libraries. The patch changes none of these; a patch that does needs more here. No object may be
# without a list (*_genassym.o are made without one; they only turn structure offsets into numbers for the module, which
# is compiled with -nostdinc).
check_headers_used() { # NAME SUBDIR
  _dir=$obj$tree/amd64.amd64/$2
  _lists=$out/logs/$1.headers
  _n=0
  : >"$_lists"
  # The names hold no spaces: dh_path_plain has seen the folders, and the makefiles name the objects.
  # shellcheck disable=SC2044
  for _o in $(find "$_dir" -type f \( -name '*.o' -o -name '*.pico' -o -name '*.pieo' \) ! -name '.*' 2>/dev/null); do
    case $_o in *_genassym.o) continue ;; esac
    _d=${_o%/*}/.depend.${_o##*/}
    [ -s "$_d" ] || dh_die "the compiler left no list of headers for $_o, so it is not known which ones it used"
    tr ' ' '\n' <"$_d" | grep '\.h$' >>"$_lists"
    _n=$((_n + 1))
  done
  [ "$_n" -gt 0 ] || dh_die "there are no objects of $1 in $_dir, so it is not known which headers they used"
  LC_ALL=C sort -u -o "$_lists" "$_lists"
  while read -r _h; do
    case $_h in "$tree"/* | "$obj"/*) continue ;; */usr/include/*) ;; *) continue ;; esac
    _r=${_h#*/usr/include/}
    [ ! -f "$tree/$(in_tree "$_r")" ] || dh_die "$1 was compiled with $_h and not with $tree/$(in_tree "$_r"); the build is not usable"
  done <"$_lists"
  dh_say "headers of $1: $_n objects, none took an installed header in place of a patched one"
}

# ---- build -------------------------------------------------------------------------------------------------------
# part_make SUBDIR ARGS: the same make line for each part, as in the recipe.
part_make() {
  _sub=$1
  shift
  _cf="CFLAGS=$user_cflags"
  case $_sub in sys/*) _cf=DHYVE_PART=module ;; esac
  # A fixed environment: nothing the caller exported (MAKEFLAGS, CC, CFLAGS, LD_PRELOAD and so on) reaches make.
  # shellcheck disable=SC2086 # $test_env is a list of NAME=value words, empty on a real machine
  env -i PATH="$PATH" HOME="${HOME:-/}" LC_ALL=C LANG=C TMPDIR="$obj/tmp" MAKEOBJDIRPREFIX="$obj" "$_cf" $test_env make -C "$tree/$_sub" SRCTOP="$tree" MK_BHYVE_SNAPSHOT=yes "$@"
}
# run_make NAME SUBDIR: builds one part. Fails the build if make fails, or if it used a header from the wrong place.
run_make() {
  dh_say "building $1"
  if ! part_make "$2" >"$out/logs/$1.log" 2>&1; then
    tail -n 20 "$out/logs/$1.log" >&2
    dh_die "make failed for $1; the full log is $out/logs/$1.log"
  fi
  check_headers_used "$1" "$2"
}
make_headers
check_header_path libuvmem lib/libuvmem
check_header_path libvmmapi lib/libvmmapi
check_header_path bhyve usr.sbin/bhyve
check_header_path bhyvectl usr.sbin/bhyvectl
dh_say "headers: each part will take the patched ones"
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
  dh_say "note: $differences file(s) differ from our recorded build. This is reported, not an error: a different compiler, patch level or build path can change the bytes, and the build itself is not wrong. It does mean these files are not the build we recorded, so do not load them as if they were. Your own hashes are in $out/build.manifest and are what the later steps use."
fi
dh_say "done: $out"
