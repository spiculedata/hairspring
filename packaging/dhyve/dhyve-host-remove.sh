#!/bin/sh
# Undoes dhyve-host-setup.sh. Run as root, with the vmm module unloaded (dhyve-module.sh unload).
#
#   dhyve-host-remove.sh [--dry-run] [--prefix DIR] [--state DIR] [--remove-state]
#
# --prefix DIR     the install directory that dhyve-host-setup.sh used (default /opt/hs-dhyve).
# --state DIR      the state directory it made (default /var/db/hs-dhyve).
# --remove-state   also remove the state directory, but only if it is empty. Without this flag it is left, and the
#                  script says so. It never deletes what is inside it: that is the account's data, and root does not
#                  walk through a directory the account can change. Empty it as that account, then run this again.
# --dry-run        print what would change and change nothing; needs no root.
#
# It lists every change first, asks about each one, and only then makes them (the files, then the state directory),
# after every check that can fail has been made. It refuses while a vmm module is
# loaded or while PREFIX/module.state exists (run dhyve-module.sh unload first: that puts /dev/vmmctl and /var/run/bhyve
# back). It changes only these things, and says what it left:
#   1. the five files named in PREFIX/install.manifest (bhyve, bhyvectl, vmm.ko, libvmmapi.so.7, libuvmem.so.1), each only if it is a
#      root-owned plain file whose SHA-256 still matches the manifest; then install.manifest itself, but only when all
#      five are gone; then the directories the manifest names, each only if it is empty (rmdir, never rm -r), and
#      the manifest last of all, so a rerun after an interruption can still finish. The manifest names only directories
#      that setup itself created ("dir bin" and so on). Anything else in them, and any file that has changed, is left
#      where it is. With no install.manifest it removes nothing at all and says what to check by hand: without the manifest
#      nothing under the prefix is known to be ours (a prefix of /mnt must never lose /mnt).
#   2. the state directory, with --remove-state, if it is empty
# It never writes, copies or replaces /boot/loader.conf. Any hw.apic.x2apic_mode line in the loader files is printed as
# found, with the line before it (an older setup added a comment there), and the script says that it stays in force
# until the line is removed and the machine rebooted, and that it is the user's to remove if added for Hairspring.
# It does not restore a sudoers drop-in that setup moved aside, and it never reboots or loads or unloads a module.
DH_NAME=dhyve-host-remove
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"
dh_harden

prefix=/opt/hs-dhyve state=/var/db/hs-dhyve dry=0 rm_state=0
while [ $# -gt 0 ]; do
  case $1 in
    --dry-run) dry=1; shift ;;
    --remove-state) rm_state=1; shift ;;
    --prefix) [ $# -ge 2 ] || dh_usage "--prefix needs a directory"; prefix=$2; shift 2 ;;
    --state) [ $# -ge 2 ] || dh_usage "--state needs a directory"; state=$2; shift 2 ;;
    *) dh_usage "usage: dhyve-host-remove.sh [--dry-run] [--prefix DIR] [--state DIR] [--remove-state]" ;;
  esac
done

dh_platform_check
dh_path_plain "$prefix" || dh_die "--prefix must be an absolute path of letters, digits and _ . / - only: $prefix"
dh_path_plain "$state" || dh_die "--state must be an absolute path of letters, digits and _ . / - only: $state"
if [ "$dry" = 0 ] && [ "$(id -u)" != 0 ]; then
  dh_die "run this as root (or add --dry-run to see what it would do)"
fi

R=$DHYVE_ROOT
loader=$R/boot/loader.conf

kldstat=$(dh_real /sbin/kldstat)
[ -x "$kldstat" ] || dh_die "/sbin/kldstat not found"
if "$kldstat" -q -n vmm 2>/dev/null; then
  dh_die "a vmm module is loaded. Run dhyve-module.sh unload first (or kldunload a module that is not ours). Nothing was changed."
fi
if [ -e "$R$prefix/module.state" ] || [ -L "$R$prefix/module.state" ]; then
  dh_die "$prefix/module.state exists: an earlier load left a record. Run dhyve-module.sh unload first; it puts /dev/vmmctl and /var/run/bhyve back and removes the record. Nothing was changed."
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/dhyve-host-remove.XXXXXX") || dh_die "cannot make a scratch directory"
cleanup() {
  rm -rf "$work"
}
trap cleanup EXIT
applying=0
on_signal() {
  if [ "$applying" = 1 ]; then
    dh_err "interrupted part way: some of the changes were made and others were not. Run this script again; it finishes what is left."
  fi
  exit 130
}
trap on_signal HUP INT TERM
: >"$work/remove.list"
: >"$work/dirs.list"
: >"$work/state.list"
: >"$work/left.list"
note_left() { printf '%s\n' "$*" >>"$work/left.list"; }

# ---- 1. the install ----------------------------------------------------------------------------------------------
# The only names a manifest may list. A manifest that names anything else is refused, whatever is in it.
allowed_rel() { case $1 in bin/bhyve | bin/bhyvectl | bin/vmm.ko | lib/libvmmapi.so.7 | lib/libuvmem.so.1) return 0 ;; *) return 1 ;; esac; }
allowed_dir() { case $1 in . | bin | lib | img) return 0 ;; *) return 1 ;; esac; }
manifest=$R$prefix/install.manifest
# The directories the manifest names, in the order they are removed: "." is the prefix itself.
dir_path() { if [ "$1" = . ]; then printf '%s\n' "$prefix"; else printf '%s/%s\n' "$prefix" "$1"; fi; }

need_files() {
  [ -e "$R$prefix" ] || [ -L "$R$prefix" ] || return 1
  bad=$(dh_chain_root_owned "$prefix") || dh_die "$bad is not owned by root or can be written by others, so nothing under $prefix is removed. Nothing was changed."
  for d in "$prefix/bin" "$prefix/lib" "$prefix/img"; do
    if [ -e "$R$d" ] || [ -L "$R$d" ]; then
      { dh_root_owned_strict "$R$d" && [ -d "$R$d" ]; } || dh_die "$d is a link, is not a directory, is not owned by root or can be written by others. Fix it by hand. Nothing was changed."
    fi
  done
  if [ ! -e "$manifest" ] && [ ! -L "$manifest" ]; then
    # shellcheck disable=SC2012 # a listing for a message, not for further use
    _holds=$(ls -A "$R$prefix" 2>/dev/null | tr '\n' ' ' | sed 's/ $//')
    note_left "$prefix: no install.manifest, so nothing in it is known to be ours and nothing was removed. It holds: ${_holds:-nothing}. Look at it (ls -la $prefix). If setup was killed before it wrote its record, all it made is $prefix itself and perhaps one file named INS@ followed by letters: if that is what you see, remove that file, then the directory with: rmdir $prefix"
    return 1
  fi
  { dh_root_owned_strict "$manifest" && [ -f "$manifest" ]; } || dh_die "$prefix/install.manifest is a link, is not a plain file, is not owned by root or can be written by others, so it is not trusted. Nothing was changed."
  # shellcheck disable=SC2094 # the manifest is only read, by the loop and by the grep inside it
  while read -r kind a1 a2 extra; do
    [ -n "$kind$a1$a2" ] || continue
    if [ "$kind" = state ] && [ -z "$a2" ] && [ -z "$extra" ]; then
      printf '%s\n' "$a1" >>"$work/state.list"
      continue
    fi
    if [ "$kind" = dir ] && [ -z "$a2" ] && [ -z "$extra" ] && allowed_dir "$a1"; then
      printf '%s\n' "$a1" >>"$work/dirs.list"
      continue
    fi
    if [ "$kind" != sha256 ] || [ -z "$a2" ] || [ -n "$extra" ] || ! allowed_rel "$a2"; then
      dh_die "$prefix/install.manifest has a line this script does not expect: '$kind $a1 $a2 $extra'. Nothing was changed."
    fi
    f=$R$prefix/$a2
    if [ ! -e "$f" ] && [ ! -L "$f" ]; then continue; fi
    if [ -L "$f" ] || [ ! -f "$f" ]; then note_left "$prefix/$a2 (not a plain file)"; continue; fi
    if ! dh_root_owned_strict "$f"; then note_left "$prefix/$a2 (not owned by root, or others can write it)"; continue; fi
    _fh=$(dh_sha256 "$f")
    if [ "$_fh" != "$a1" ]; then
      # An interrupted upgrade records the new hash before the file is replaced, so a file may match another line for it.
      grep -qxF "sha256 $_fh $a2" "$manifest" || note_left "$prefix/$a2 (its SHA-256 differs from install.manifest; remove it yourself with: rm $prefix/$a2)"
      continue
    fi
    printf '%s\n' "$a2" >>"$work/remove.list"
  done <"$manifest"
  _any=1
  [ ! -s "$work/remove.list" ] || _any=0
  # The manifest itself goes when all five files will be gone.
  _gone=0
  for rel in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1; do
    if { [ -e "$R$prefix/$rel" ] || [ -L "$R$prefix/$rel" ]; } && ! grep -qxF "$rel" "$work/remove.list"; then _gone=1; fi
  done
  [ "$_gone" = 1 ] || _any=0
  if [ ! -s "$work/dirs.list" ]; then
    note_left "$prefix/install.manifest names no directories (an earlier version wrote it), so no directory is removed; remove the empty ones by hand"
  fi
  for d in img lib bin .; do
    grep -qxF "$d" "$work/dirs.list" || continue
    _p=$(dir_path "$d")
    [ -d "$R$_p" ] && [ -z "$(ls -A "$R$_p")" ] && _any=0
  done
  return "$_any"
}
show_files() {
  if [ -s "$work/remove.list" ]; then
    dh_say "remove from $prefix the files whose SHA-256 still matches install.manifest:"
    while read -r rel; do dh_say "    $prefix/$rel"; done <"$work/remove.list"
    dh_say "    then install.manifest (if all five are gone), then the directories it names (img, lib, bin and $prefix) if empty"
  else
    dh_say "remove install.manifest and the empty directories it names under $prefix"
  fi
}
do_files() {
  while read -r rel; do dh_run rm -f "$R$prefix/$rel"; done <"$work/remove.list"
  _gone=0
  for rel in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1; do
    if [ -e "$R$prefix/$rel" ] || [ -L "$R$prefix/$rel" ]; then _gone=1; fi
  done
  # Directories first (the prefix itself after the manifest), the manifest last of all: until it is gone a rerun can
  # still read it and finish.
  for d in img lib bin; do rmdir_listed "$d"; done
  # Something is still in a directory setup made (a half-written INS@ file, say): keep the record, or the rerun that the
  # message asks for would find none and could not remove the directory.
  if listed_not_empty; then
    note_left "$prefix/install.manifest (kept, so that running this script again can finish)"
    return 0
  fi
  if [ "$_gone" = 0 ]; then
    dh_run rm -f "$manifest"
  fi
  rmdir_listed .
}
# True when a directory the manifest names is still there, or the prefix, if named, holds more than the manifest.
listed_not_empty() {
  for d in img lib bin; do
    if grep -qxF "$d" "$work/dirs.list" && [ -d "$R$prefix/$d" ]; then return 0; fi
  done
  grep -qxF . "$work/dirs.list" || return 1
  # shellcheck disable=SC2010 # names are only compared with one fixed name
  _more=$(ls -A "$R$prefix" | grep -vxF install.manifest | tr '\n' ' ' | sed 's/ $//')
  [ -n "$_more" ] || return 1
  note_left "$prefix holds: $_more. A half-written file of set-up is named INS@ followed by letters. Remove what is not yours to keep, then run this script again"
}
rmdir_listed() {
  grep -qxF "$1" "$work/dirs.list" || return 0
  _p=$(dir_path "$1")
  if [ -d "$R$_p" ] && [ ! -L "$R$_p" ]; then
    printf '+ rmdir %s\n' "$_p"
    if ! rmdir "$R$_p" 2>/dev/null; then
      # shellcheck disable=SC2012 # a listing for a message
      _names=$(ls -A "$R$_p" | tr '\n' ' ' | sed 's/ $//')
      # shellcheck disable=SC2012 # a listing for a message
      _cmd=$(ls -A "$R$_p" | sed "s|^|$_p/|" | tr '\n' ' ' | sed 's/ $//')
      note_left "$_p is not empty and holds: $_names. If they are not yours to keep (a half-written file of set-up is named INS@ followed by letters), remove them with: rm $_cmd   then run this script again to remove the directory"
    fi
  fi
}

# ---- 2. the state directory --------------------------------------------------------------------------------------
need_state() {
  [ -e "$R$state" ] || [ -L "$R$state" ] || return 1
  bad=$(dh_chain_root_owned "$(dirname "$state")") || dh_die "$bad is not owned by root or can be written by others, so root should not touch $state under it. Nothing was changed."
  { [ -d "$R$state" ] && [ ! -L "$R$state" ]; } || dh_die "$state is a link or not a plain directory. Nothing was changed."
  if [ "$rm_state" = 0 ]; then
    note_left "$state (the state directory; pass --remove-state to remove it when it is empty)"
    return 1
  fi
  if ! grep -qxF "$state" "$work/state.list"; then
    note_left "$state (install.manifest does not record that setup made it, so it is not removed)"
    return 1
  fi
  if [ -n "$(ls -A "$R$state")" ]; then
    note_left "$state (not empty, so not removed: empty it as its owner, then run this again with --remove-state)"
    return 1
  fi
  return 0
}
show_state() { dh_say "remove the empty state directory $state"; }
do_state() { dh_run rmdir "$R$state"; }

# ---- 3. loader.conf: never edited, only shown ------------------------------------------------------------------
# Setup no longer writes loader.conf (an older version added a comment line and the setting under it), so any line that
# sets hw.apic.x2apic_mode in loader.conf, loader.conf.local or loader.conf.d is printed as found, with its line number,
# and left alone. This script cannot know why the line is there.
note_loader() {
  _shown=0
  for f in "$loader" "$loader.local" "$R"/boot/loader.conf.d/*.conf; do
    [ -f "$f" ] || continue
    grep -q '^[[:space:]]*hw\.apic\.x2apic_mode[[:space:]]*=' "$f" 2>/dev/null || continue
    _shown=1
    note_left "${f#"$R"} sets hw.apic.x2apic_mode (this script never edits it):"
    grep -n -B1 '^[[:space:]]*hw\.apic\.x2apic_mode[[:space:]]*=' "$f" | sed 's/^/    /' >>"$work/left.list"
  done
  [ "$_shown" = 1 ] || return 0
  note_left "    That setting changes the interrupt controller mode of the whole machine at every boot, with or without our module, and stays in force until the line is removed and the machine is rebooted. If you added it for Hairspring and no longer want it, delete the line yourself (keep a copy of the file first, and have console or rescue access before you reboot). This script cannot know whether you also had it for another reason, so it leaves it."
}

# ---- run ---------------------------------------------------------------------------------------------------------
steps='files state'
pending=''
for s in $steps; do
  if "need_$s"; then pending="$pending $s"; fi
done
note_loader
report_left() {
  if [ -s "$work/left.list" ]; then
    dh_say "Left in place:"
    sed 's/^/    /' "$work/left.list"
  fi
}
if [ -z "$pending" ]; then
  dh_say "nothing to remove: no file or setting that dhyve-host-setup.sh made is left"
  report_left
  exit 0
fi
dh_say "Changes to make:"
n=0
for s in $pending; do
  n=$((n + 1))
  dh_say "$n. $("show_$s" | sed '2,$s/^/   /')"
done
if [ "$dry" = 1 ]; then
  report_left
  dh_say "dry run: nothing was changed"
  exit 0
fi
# Ask about every step first; nothing is changed until all the answers are in.
chosen=''
skipped=''
for s in $pending; do
  if dh_ask "Apply step '$s'?"; then
    chosen="$chosen $s"
  else
    dh_say "skipped: $s"
    skipped="$skipped $s"
  fi
done
applying=1
for s in $chosen; do
  "do_$s"
  dh_say "done: $s"
done
if [ -z "$skipped" ]; then dh_say "all done: everything this script removes has been removed (what is listed below is left on purpose)"; else dh_say "Skipped:$skipped. Run this script again to do them."; fi
report_left
