#!/bin/sh
# Step 4. Sets the machine up for the dhyve backend. Run as root, after dhyve-make-tree.sh and dhyve-build.sh.
#
#   dhyve-host-setup.sh [--dry-run] --user NAME --from BUILD_OUT [--prefix DIR] [--state DIR]
#
# --user NAME   the ordinary account that will own the state directory and, after dhyve-module.sh load, the vmm device.
# --from DIR    the OUT directory of dhyve-build.sh.
# --prefix DIR  where the root-owned copies of the programs, library and module go (default /opt/hs-dhyve).
# --state DIR   the backend's state directory, owned by NAME (default /var/db/hs-dhyve).
# --dry-run     print what would change and change nothing; needs no root.
#
# It lists every change first, then asks before each one. It never reboots, never touches firmware settings and never
# loads a kernel module. Run twice, the second run finds nothing to do. It never writes, copies or replaces
# /boot/loader.conf. The module needs hw.apic.x2apic_mode=1, which changes the interrupt controller mode of the whole
# machine at every boot, with or without our module. If that is not active, the script prints the line to add, says
# a reboot is needed, and exits with status 3 (after the steps below, none of which needs it): add the line yourself,
# reboot, and run the script again. If the line is already in the loader files but not yet active it says only that a
# reboot is needed. If it is active it says nothing about it. The changes, in order:
#   1. copy bhyve, bhyvectl, libvmmapi.so.7, libuvmem.so.1 and vmm.ko to root-owned directories under the prefix, with install.manifest.
#      The build output is first copied to a root-only scratch directory, and the copy is what is hashed and installed.
#      install.manifest also names each directory this script itself created ("dir bin" and so on; "dir ." is the prefix),
#      for dhyve-host-remove.sh. A directory that was already there is not named, so it is never removed. Each one is
#      recorded before it is made (the prefix itself, which holds the record, is the one exception), and so is each file's
#      hash; files are written to a temporary name and renamed (install -S). A kill at any point therefore leaves a record
#      that dhyve-host-remove.sh can clean up from, without running this script again (a half-written INS@ file is named, not deleted). Every target is checked before the first write: a file that exists and is not ours
#      (not the build's bytes and not what our own valid install.manifest lists) is a refusal that names it.
#   2. create the state directory, owned by the account, mode 0700; it is recorded in install.manifest as "state DIR"
#   3. if an earlier version of these scripts wrote /usr/local/etc/sudoers.d/hairspring-dhyve, move it aside
DH_NAME=dhyve-host-setup
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"
dh_harden

prefix=/opt/hs-dhyve state=/var/db/hs-dhyve user='' from='' dry=0
while [ $# -gt 0 ]; do
  case $1 in
    --dry-run) dry=1; shift ;;
    --user) [ $# -ge 2 ] || dh_usage "--user needs a name"; user=$2; shift 2 ;;
    --from) [ $# -ge 2 ] || dh_usage "--from needs a directory"; from=$2; shift 2 ;;
    --prefix) [ $# -ge 2 ] || dh_usage "--prefix needs a directory"; prefix=$2; shift 2 ;;
    --state) [ $# -ge 2 ] || dh_usage "--state needs a directory"; state=$2; shift 2 ;;
    *) dh_usage "usage: dhyve-host-setup.sh [--dry-run] --user NAME --from BUILD_OUT [--prefix DIR] [--state DIR]" ;;
  esac
done
[ -n "$user" ] && [ -n "$from" ] || dh_usage "--user and --from are required"

dh_platform_check
dh_path_plain "$prefix" || dh_die "--prefix must be an absolute path of letters, digits and _ . / - only: $prefix"
dh_path_plain "$state" || dh_die "--state must be an absolute path of letters, digits and _ . / - only: $state"
[ -d "$from" ] || dh_die "build output directory not found: $from"
from=$(cd "$from" && pwd -P)
[ -f "$from/build.manifest" ] || dh_die "$from has no build.manifest; run dhyve-build.sh first"
if [ "$dry" = 0 ] && [ "$(id -u)" != 0 ]; then
  dh_die "run this as root (or add --dry-run to see what it would do)"
fi
id "$user" >/dev/null 2>&1 || dh_die "no account named '$user'"
[ "$(id -u "$user")" != 0 ] || dh_die "--user must be an ordinary account, not root"
case $user in *[!A-Za-z0-9_.-]* | -*) dh_die "--user: not a usable account name: $user" ;; esac

work=$(mktemp -d "${TMPDIR:-/tmp}/dhyve-host-setup.XXXXXX") || dh_die "cannot make a scratch directory"
cleanup() {
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' HUP INT TERM

R=$DHYVE_ROOT
LOADER_LINE='hw.apic.x2apic_mode="1"'
loader=$R/boot/loader.conf
dropin_logical=/usr/local/etc/sudoers.d/hairspring-dhyve
dropin=$R$dropin_logical

# ---- 1. the x2APIC setting: read, never written ------------------------------------------------------------------
# What the loader will use is the last assignment, in loader.conf and then loader.conf.local. Comments do not count.
effective_x2apic() {
  for _f in "$loader" "$loader.local"; do
    [ -f "$_f" ] || continue
    cat "$_f"
    printf '\n'
  done \
    | sed -n 's/^[[:space:]]*hw\.apic\.x2apic_mode[[:space:]]*=[[:space:]]*\(.*\)$/\1/p' \
    | sed 's/[[:space:]]*#.*$//; s/^"//; s/"[[:space:]]*$//; s/[[:space:]]*$//' \
    | tail -n 1
}
# Values set in /boot/loader.conf.d/*.conf. The loader's order between that directory and the two files is not relied
# on: any value other than 1 there is reported, whatever else says.
dir_x2apic() {
  for _f in "$R"/boot/loader.conf.d/*.conf; do
    [ -f "$_f" ] || continue
    sed -n 's/^[[:space:]]*hw\.apic\.x2apic_mode[[:space:]]*=[[:space:]]*\(.*\)$/\1/p' "$_f" \
      | sed 's/[[:space:]]*#.*$//; s/^"//; s/"[[:space:]]*$//; s/[[:space:]]*$//'
  done
}
# Prints nothing and returns 0 when the setting is active. Otherwise says what to do and returns 1.
x2apic_report() {
  _live=$(sysctl -n hw.apic.x2apic_mode 2>/dev/null || true)
  [ "$_live" = 1 ] && return 0
  _dirbad=''
  for _v in $(dir_x2apic); do
    [ "$_v" = 1 ] || _dirbad=$_v
  done
  _eff=$(effective_x2apic)
  if [ -n "$_dirbad" ]; then
    dh_say "hw.apic.x2apic_mode is set to '$_dirbad' in a file under /boot/loader.conf.d. It must be 1: change it yourself, reboot, then run this script again."
  elif [ -n "$_eff" ] && [ "$_eff" != 1 ]; then
    dh_say "hw.apic.x2apic_mode is set to '$_eff' in /boot/loader.conf or /boot/loader.conf.local, and the last setting wins. It must be 1: change it yourself, reboot, then run this script again."
  elif [ "$_eff" = 1 ] || [ -n "$(dir_x2apic)" ]; then
    dh_say "hw.apic.x2apic_mode=1 is in the loader files but not active yet. Reboot, then run this script again."
  else
    dh_say "The dhyve module needs hw.apic.x2apic_mode=1, and it is not active on this machine."
    dh_say "That setting changes the interrupt controller mode of the whole machine at every boot, with or without our module."
    dh_say "This script does not edit /boot/loader.conf. If you want it, add this line to /boot/loader.conf yourself (keep a copy of the file first):"
    dh_say "    $LOADER_LINE"
    dh_say "Have console or rescue access before you reboot: a wrong loader.conf can stop the machine booting. Then reboot and run this script again."
  fi
  return 1
}

# ---- 2. root-owned install ---------------------------------------------------------------------------------------
# The five files, as "<mode> <relative path>"; the module is not an executable.
install_files() { printf '0555 bin/bhyve\n0555 bin/bhyvectl\n0444 bin/vmm.ko\n0555 lib/libvmmapi.so.7\n0555 lib/libuvmem.so.1\n'; }
src_of() { # relative path -> the file in the build output
  case $1 in lib/*) printf '%s/lib/%s\n' "$from" "${1#lib/}" ;; *) printf '%s/bin/%s\n' "$from" "${1#bin/}" ;; esac
}
manifest_name() { case $1 in */*) printf '%s\n' "${1#*/}" ;; *) printf '%s\n' "$1" ;; esac; }

# Copies each build output file into the root-only scratch directory, then hashes the COPY against build.manifest and
# writes install.manifest from the copy's hashes. Everything later reads the copy, never the build output directory, so
# the files cannot be swapped between the check and the install. A link is refused.
stage_files() {
  rm -rf "$work/stage"
  mkdir "$work/stage" "$work/stage/bin" "$work/stage/lib" || return 1
  : >"$work/install.manifest"
  while read -r _mode rel; do
    src=$(src_of "$rel")
    if [ ! -f "$src" ] || [ -L "$src" ]; then
      dh_err "missing build output (or a link, which is refused): $src"
      return 1
    fi
    want=$(awk -v n="$(manifest_name "$rel")" '$1 == "sha256" && $3 == n { print $2; exit }' "$from/build.manifest")
    if [ -z "$want" ]; then
      dh_err "build.manifest has no hash for $(manifest_name "$rel")"
      return 1
    fi
    cp "$src" "$work/stage/$rel" || { dh_err "cannot copy $src"; return 1; }
    got=$(dh_sha256 "$work/stage/$rel")
    if [ "$got" != "$want" ]; then
      dh_err "$src is not what the build recorded (now $got, recorded $want)"
      return 1
    fi
    printf 'sha256 %s %s\n' "$got" "$rel" >>"$work/install.manifest"
  done <<EOF
$(install_files)
EOF
}

# A manifest this script wrote: root's plain file, and every line one of ours.
manifest_valid() {
  dh_root_owned_strict "$1" && [ -f "$1" ] && [ -s "$1" ] || return 1
  ! grep -q -E -v '^(sha256 [0-9a-f]{64} (bin/bhyve|bin/bhyvectl|bin/vmm\.ko|lib/libvmmapi\.so\.7|lib/libuvmem\.so\.1)|dir (\.|bin|lib|img)|state /[A-Za-z0-9_./-]+)$' "$1"
}
# Looks at every target before anything is written. Dies, naming it, for a file that exists and is not ours: ours means
# a root-owned plain file whose hash is the one in the build (replacing it loses nothing) or the one our own valid
# install.manifest lists for it (an upgrade). Sets _need to 0 when something has to be written, 1 when nothing does.
check_targets() {
  _need=1
  for d in "$prefix" "$prefix/bin" "$prefix/lib" "$prefix/img"; do
    if [ -e "$R$d" ] || [ -L "$R$d" ]; then
      dh_root_owned_strict "$R$d" || dh_die "$d exists but is a link, is not owned by root, or can be written by others. Fix it by hand; this script will not change an existing directory."
    else
      _need=0
    fi
  done
  _man=$R$prefix/install.manifest
  _have_man=0
  if [ -e "$_man" ] || [ -L "$_man" ]; then
    manifest_valid "$_man" || dh_die "$prefix/install.manifest exists and is not a manifest this script wrote (or is a link, is not root's, or can be written by others). Nothing was changed. Move it away yourself or choose another --prefix."
    _have_man=1
  fi
  while read -r _mode rel; do
    dst=$R$prefix/$rel
    if [ ! -e "$dst" ] && [ ! -L "$dst" ]; then _need=0; continue; fi
    dh_root_owned_strict "$dst" && [ -f "$dst" ] || dh_die "$prefix/$rel exists but is a link, is not a plain file owned by root, or can be written by others, so it is not ours. Nothing was changed. Remove it yourself or choose another --prefix."
    _got=$(dh_sha256 "$dst")
    [ "$_got" != "$(awk -v r="$rel" '$3 == r { print $2 }' "$work/install.manifest")" ] || continue
    _listed=0
    if [ "$_have_man" = 1 ] && grep -qxF "sha256 $_got $rel" "$_man"; then _listed=1; fi
    [ "$_listed" = 1 ] \
      || dh_die "$prefix/$rel exists and is not one this script installed (its SHA-256 is neither the build's nor the one install.manifest lists). Nothing was changed. Remove it yourself or choose another --prefix."
    _need=0
  done <<EOF
$(install_files)
EOF
  # Only the sha256 lines are compared: the dir and state lines depend on what this script created, not on the build.
  if [ "$_have_man" = 1 ] && [ "$(grep '^sha256 ' "$work/install.manifest")" = "$(grep '^sha256 ' "$_man")" ]; then
    :
  else
    _need=0
  fi
}
need_install() {
  stage_files || dh_die "the build output does not match its build.manifest; build again"
  bad=$(dh_chain_root_owned "$(dirname "$prefix")") || dh_die "$bad is not owned by root or can be written by others, so the install under $prefix could be swapped. Fix that or choose another --prefix."
  check_targets
  return "$_need"
}
show_install() {
  dh_say "copy the build output to root-owned files under $prefix (owner root, group wheel):"
  install_files | while read -r mode rel; do dh_say "    $prefix/$rel  mode $mode"; done
  dh_say "    $prefix/install.manifest  (the SHA-256 of each file, mode 0444; dhyve-module.sh checks the module against it)"
  dh_say "    directories $prefix, bin, lib and img, mode 0755. Directories already there are left as they are. On an upgrade our own unchanged files are replaced and nothing else is; any other file in the way stops the run."
}
# Adds one line to the installed manifest (all its other lines are kept) and writes the whole file again, so a record of
# what this script made is on disk as soon as it exists, and a signal later cannot lose it.
manifest_note() {
  _m=$R$prefix/install.manifest
  if [ -f "$_m" ]; then cp "$_m" "$work/manifest.cur" || dh_die "cannot write a scratch file"; else : >"$work/manifest.cur"; fi
  grep -qxF -- "$1" "$work/manifest.cur" || printf '%s\n' "$1" >>"$work/manifest.cur"
  dh_run install -S -o root -g wheel -m 0444 "$work/manifest.cur" "$_m"
}
do_install() {
  check_targets
  # Everything is recorded in install.manifest BEFORE it is made, and every file is written to a temporary name and renamed
  # (install -S), so a kill at any point leaves a record that covers whatever exists, and dhyve-host-remove.sh alone cleans
  # up. The prefix itself is the one thing that cannot be recorded first: the manifest lives inside it.
  for d in "$prefix" "$prefix/bin" "$prefix/lib" "$prefix/img"; do
    if [ ! -d "$R$d" ]; then
      if [ "$d" = "$prefix" ]; then
        dh_run install -d -o root -g wheel -m 0755 "$R$d"
        manifest_note 'dir .'
      else
        manifest_note "dir ${d#"$prefix"/}"
        dh_run install -d -o root -g wheel -m 0755 "$R$d"
      fi
    fi
  done
  while read -r mode rel; do
    manifest_note "$(grep -E "^sha256 [0-9a-f]{64} $rel\$" "$work/install.manifest")"
    dh_run install -S -o root -g wheel -m "$mode" "$work/stage/$rel" "$R$prefix/$rel"
  done <<EOF
$(install_files)
EOF
  # The final manifest: this build's hashes, then every dir and state line already recorded, here or by an earlier run.
  # It replaces the hashes an upgrade recorded for the files it has now replaced.
  cp "$work/install.manifest" "$work/install.manifest.final" || dh_die "cannot write a scratch file"
  grep -E '^(dir|state) ' "$R$prefix/install.manifest" >>"$work/install.manifest.final" || true
  dh_run install -S -o root -g wheel -m 0444 "$work/install.manifest.final" "$R$prefix/install.manifest"
}
# ---- 3. state directory ------------------------------------------------------------------------------------------
need_state() {
  # Root is about to create or trust something under the parent of the state directory, so every existing directory from
  # there up must be root's, or a planted link could redirect it.
  bad=$(dh_chain_root_owned "$(dirname "$state")") || dh_die "$bad is not owned by root or can be written by others, so root should not create or use $state under it. Fix that or choose another --state."
  [ -e "$R$state" ] || [ -L "$R$state" ] || return 0
  [ -d "$R$state" ] && [ ! -L "$R$state" ] || dh_die "$state exists and is not a plain directory"
  um=$(stat -f '%Su %Lp' "$R$state" 2>/dev/null) || dh_die "cannot read $state"
  [ "$um" = "$user 700" ] || dh_die "$state exists with owner and mode '$um'; it must be '$user 700'. Fix it by hand."
  return 1
}
show_state() { dh_say "create the state directory $state, owned by $user, mode 0700"; }
do_state() {
  [ -d "$R$(dirname "$state")" ] || dh_run install -d -o root -g wheel -m 0755 "$R$(dirname "$state")"
  # Recorded first, so dhyve-host-remove.sh --remove-state removes it only because this script made it, and a kill between
  # the two lines loses nothing (the remover skips a recorded directory that is not there).
  if manifest_valid "$R$prefix/install.manifest"; then manifest_note "state $state"; fi
  dh_run install -d -o "$user" -m 0700 "$R$state"
}

# ---- 4. a drop-in from an earlier version ------------------------------------------------------------------------
# Earlier versions wrote a sudoers rule. This one needs none. sudo ignores file names with a dot in them, so the
# backup name below is not read.
need_dropin() {
  [ -e "$dropin" ] || [ -L "$dropin" ] || return 1
  bad=$(dh_chain_root_owned "$(dirname "$dropin_logical")") || dh_die "$bad is not owned by root or can be written by others, so the old drop-in is not touched. Fix that first."
}
show_dropin() {
  dh_say "an earlier version wrote $dropin_logical, which this version does not use. Move it to $(dh_backup_name "$dropin" | sed "s|^$R||") (it is kept, not deleted; sudo ignores names with a dot)"
}
do_dropin() { dh_run mv "$dropin" "$(dh_backup_name "$dropin")"; }

# ---- run ---------------------------------------------------------------------------------------------------------
steps='install state dropin'
pending=''
for s in $steps; do
  if "need_$s"; then pending="$pending $s"; fi
done
if [ -z "$pending" ]; then
  dh_say "nothing to change: this machine is already set up as the script would set it"
  x2apic_report || { [ "$dry" = 1 ] || exit "$DH_RC_X2APIC"; }
  exit 0
fi
dh_say "Changes needed:"
n=0
for s in $pending; do
  n=$((n + 1))
  dh_say "$n. $("show_$s" | sed '2,$s/^/   /')"
done
if [ "$dry" = 1 ]; then
  x2apic_report || :
  dh_say "dry run: nothing was changed"
  exit 0
fi
skipped=''
for s in $pending; do
  if dh_ask "Apply step '$s'?"; then
    "do_$s"
    dh_say "done: $s"
  else
    dh_say "skipped: $s"
    skipped="$skipped $s"
  fi
done
[ -z "$skipped" ] || dh_say "Skipped:$skipped. Run this script again to do them."
if ! x2apic_report; then
  dh_say "Stopping here: nothing after this point works until x2APIC is active. This script does not reboot."
  exit "$DH_RC_X2APIC"
fi
dh_say "Next: dhyve-host-check.sh, then dhyve-write-env.sh, then dhyve-module.sh load --user $user."
