#!/bin/sh
# Step 6. Writes the settings file the Hairspring dhyve backend reads, with the three pins computed from the files that are
# on this machine. Nothing is copied from our own build.
#
#   dhyve-write-env.sh --prefix DIR --state DIR --kernel FILE --initrd FILE [--core N] [--stamp STAMP] --out FILE
#
# --prefix  the install prefix of dhyve-host-setup.sh (bin/bhyve, bin/bhyvectl and lib/ are read from it).
# --state   the state directory (must exist).
# --kernel, --initrd  the guest kernel and initial RAM disk, as absolute paths.
# --core    the host core the VM program is started on: 1, 2 or 3 (default 1). The guest's own processor runs on core 0 all the same.
# --stamp   a fixed session stamp such as 20261201T0540Z. Leave it out and the backend takes a stamp from its own
#           counter for each session, which is what you want unless you are repeating a named session.
# --out     the file to write. It is not overwritten if it differs; the same content is accepted again.
#
# The file is shell syntax (export NAME='value'), so `. FILE` loads it. The pins are the SHA-256 of bhyve, of bhyvectl,
# and of the library directory's manifest: one "<sha256>  <name>" line for each file, sorted by name.
DH_NAME=dhyve-write-env
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"

prefix='' state='' kernel='' initrd='' core=1 stamp='' out=''
while [ $# -gt 0 ]; do
  [ $# -ge 2 ] || dh_usage "$1 needs a value"
  case $1 in
    --prefix) prefix=$2 ;;
    --state) state=$2 ;;
    --kernel) kernel=$2 ;;
    --initrd) initrd=$2 ;;
    --core) core=$2 ;;
    --stamp) stamp=$2 ;;
    --out) out=$2 ;;
    *) dh_usage "unknown option $1" ;;
  esac
  shift 2
done
[ -n "$prefix" ] && [ -n "$state" ] && [ -n "$kernel" ] && [ -n "$initrd" ] && [ -n "$out" ] \
  || dh_usage "usage: dhyve-write-env.sh --prefix DIR --state DIR --kernel FILE --initrd FILE [--core N] [--stamp STAMP] --out FILE"

dh_platform_check

case $core in 1 | 2 | 3) ;; *) dh_die "--core must be 1, 2 or 3" ;; esac
if [ -n "$stamp" ]; then
  printf '%s' "$stamp" | grep -Eq '^[0-9]{8}T[0-9]{4}Z$' || dh_die "--stamp must look like 20261201T0540Z"
fi

# The backend refuses these anyway (pins.rs); the same text also goes into a settings file that the shell reads, so the rule here is the stricter one.
bhyve=$prefix/bin/bhyve bhyvectl=$prefix/bin/bhyvectl lib=$prefix/lib
for p in "$bhyve" "$bhyvectl" "$lib" "$state" "$kernel" "$initrd"; do
  dh_path_plain "$p" || dh_die "not an absolute path of letters, digits and _ . / - only: $p"
done

regular() { [ -f "$(dh_real "$1")" ] && [ ! -L "$(dh_real "$1")" ]; }
for f in "$bhyve" "$bhyvectl" "$kernel" "$initrd"; do
  regular "$f" || dh_die "not a regular file (a link is refused too): $f"
done
[ -d "$(dh_real "$state")" ] || dh_die "the state directory does not exist: $state"
[ -d "$(dh_real "$lib")" ] && [ ! -L "$(dh_real "$lib")" ] || dh_die "the library directory does not exist: $lib"

# bhyve links both libraries at run time; a directory without either would give pins for a machine that cannot start it.
for need in libvmmapi.so.7 libuvmem.so.1; do
  regular "$lib/$need" || dh_die "$need is missing from $lib (or is not a regular file); run dhyve-host-setup.sh again"
done

# The library manifest, byte for byte as the backend builds it.
names=$(find "$(dh_real "$lib")" -mindepth 1 -maxdepth 1 | sed 's|.*/||' | LC_ALL=C sort)
[ -n "$names" ] || dh_die "the library directory is empty: $lib"
: >"$out.manifest.tmp.$$" || dh_die "cannot write beside $out"
trap 'rm -f "$out.manifest.tmp.$$" "$out.tmp.$$"' EXIT HUP INT TERM
while read -r name; do
  case $name in *[!A-Za-z0-9_.-]*) dh_die "a file name in $lib is not plain: $name" ;; esac
  regular "$lib/$name" || dh_die "$lib/$name is not a regular file (a link is refused)"
  printf '%s  %s\n' "$(dh_sha256 "$(dh_real "$lib/$name")")" "$name" >>"$out.manifest.tmp.$$"
done <<EOF
$names
EOF
pin_lib=$(dh_sha256 "$out.manifest.tmp.$$")
pin_bhyve=$(dh_sha256 "$(dh_real "$bhyve")")
pin_bhyvectl=$(dh_sha256 "$(dh_real "$bhyvectl")")

{
  printf '# Written by dhyve-write-env.sh. The pins were computed from the files named here.\n'
  printf "export HAIRSPRING_DHYVE_BHYVE='%s'\n" "$bhyve"
  printf "export HAIRSPRING_DHYVE_BHYVECTL='%s'\n" "$bhyvectl"
  printf "export HAIRSPRING_DHYVE_LIB='%s'\n" "$lib"
  printf "export HAIRSPRING_DHYVE_STATE='%s'\n" "$state"
  printf "export HAIRSPRING_DHYVE_KERNEL='%s'\n" "$kernel"
  printf "export HAIRSPRING_DHYVE_INITRD='%s'\n" "$initrd"
  printf "export HAIRSPRING_DHYVE_CORE='%s'\n" "$core"
  [ -z "$stamp" ] || printf "export HAIRSPRING_DHYVE_STAMP='%s'\n" "$stamp"
  printf "export HAIRSPRING_DHYVE_PIN_BHYVE='%s'\n" "$pin_bhyve"
  printf "export HAIRSPRING_DHYVE_PIN_BHYVECTL='%s'\n" "$pin_bhyvectl"
  printf "export HAIRSPRING_DHYVE_PIN_LIB='%s'\n" "$pin_lib"
} >"$out.tmp.$$" || dh_die "cannot write beside $out"

if [ -e "$out" ]; then
  cmp -s "$out.tmp.$$" "$out" || dh_die "$out exists and differs from what this machine gives; it was not overwritten"
  dh_say "ok: $out is already up to date"
else
  mv "$out.tmp.$$" "$out" || dh_die "cannot write $out"
  dh_say "wrote $out"
fi
dh_say "bhyve    $pin_bhyve"
dh_say "bhyvectl $pin_bhyvectl"
dh_say "lib      $pin_lib"
