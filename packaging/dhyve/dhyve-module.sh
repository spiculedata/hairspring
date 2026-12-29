#!/bin/sh
# Step 7. Loads or unloads the dhyve vmm kernel module and hands the vmm device to one account, so that account can run
# bhyve and bhyvectl without root. Run by an operator as root, never by Hairspring, and never at boot.
#
#   dhyve-module.sh load --user NAME [--prefix DIR]
#   dhyve-module.sh unload           [--prefix DIR]
#
# The record, PREFIX/module.state, goes through four phases: none (no file), loading, loaded, unloading. It is written
# before kldload and kept until everything has been put back, and it holds the boot id (kern.boot_id, which a clock step
# cannot change), the path the module was loaded from, the user, and what /dev/vmmctl and /var/run/bhyve were.
# The module is "ours" only if it is loaded, the boot id is the recorded one and kldstat -v shows the recorded path.
#
#   load    refuses (changing nothing) if a record exists and the module is ours or someone else's, or the boot id or the
#           module's path cannot be read; if the record is stale (module not loaded, or another boot) it puts the paths back
#           and removes it first. It also refuses if not root; stock vmm or hwpmc is loaded; a VM exists; x2APIC is not on;
#           the module, its manifest or any directory from bin up is not root-owned; the module hash differs from
#           install.manifest; /var/run or /var/run/bhyve is not as required. Then: record (loading), kldload, check that
#           /dev/vmmctl is root:wheel 0660, give /var/run/bhyve (0700) and /dev/vmmctl (0600) to the user, record (loaded).
#           Any failure, or INT, TERM or HUP, rolls back: paths put back, module unloaded, record removed. If a step of the
#           roll-back fails the record is kept, and the next load or unload says what is left and finishes it.
#   unload  needs the module to be ours; refuses otherwise and never unloads another vmm module. It records "unloading",
#           runs kldunload, puts both paths back (removing /var/run/bhyve if the load made it), removes the record. A
#           stale record (reboot, or the module unloaded by hand) is cleaned up the same way without any kldunload.
#           SIGKILL at any point leaves a record that the next run explains and repairs.
#
# What this gives away: NAME can use the kernel vmm interface directly. Use a dedicated account on a machine nobody else uses.
# Nothing here writes loader.conf or rc.conf, so the module does not come back after a reboot.
DH_NAME=dhyve-module
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"
dh_harden

[ $# -ge 1 ] || dh_usage "usage: dhyve-module.sh load --user NAME [--prefix DIR] | unload [--prefix DIR]"
action=$1
shift
prefix=/opt/hs-dhyve user=''
while [ $# -gt 0 ]; do
  case $1 in
    --prefix) [ $# -ge 2 ] || dh_usage "--prefix needs a directory"; prefix=$2; shift 2 ;;
    --user)
      [ "$action" = load ] || dh_usage "--user is for load only; unload reads it from module.state"
      [ $# -ge 2 ] || dh_usage "--user needs a name"
      user=$2
      shift 2
      ;;
    *) dh_usage "unknown option $1" ;;
  esac
done
case $action in load | unload) ;; *) dh_usage "the action is load or unload" ;; esac
[ "$action" != load ] || [ -n "$user" ] || dh_usage "load needs --user NAME"

dh_platform_check
dh_path_plain "$prefix" || dh_die "--prefix must be an absolute path of letters, digits and _ . / - only: $prefix"
if [ "$action" = load ]; then
  case $user in *[!A-Za-z0-9_.-]* | -*) dh_die "--user: not a usable account name: $user" ;; esac
  id "$user" >/dev/null 2>&1 || dh_die "no account named '$user'"
  [ "$(id -u "$user")" != 0 ] || dh_die "--user must be an ordinary account, not root"
fi
[ "$(id -u)" = 0 ] || dh_die "run this as root"

kldstat=$(dh_real /sbin/kldstat)
[ -x "$kldstat" ] || dh_die "/sbin/kldstat not found"
ctl=/dev/vmmctl
bdir=/var/run/bhyve
state_file=$prefix/module.state

# Any entry under /dev/vmm is a virtual machine, running or left over.
vms=''
if [ -d "$(dh_real /dev/vmm)" ]; then vms=$(ls -A "$(dh_real /dev/vmm)"); fi
if [ -n "$vms" ]; then
  dh_err "a virtual machine exists:"
  printf '%s\n' "$vms" | sed 's/^/  /' >&2
  dh_die "destroy it first (bhyvectl --destroy --vm=NAME). Nothing was changed."
fi

run() {
  printf '+ %s\n' "$*"
  "$@" || dh_die "command failed: $*"
}
# "OWNER GROUP MODE" of a real path.
owner_group_mode() { stat -f '%Su %Sg %Lp' "$1" 2>/dev/null; }
sf=$(dh_real "$state_file")
is_loaded() { "$kldstat" -q -n vmm 2>/dev/null; }
module=$prefix/bin/vmm.ko

# Every refusal is made before anything is changed, and says so. A later failure is reported with dh_die and does not.
refuse() { dh_die "$* Nothing was changed."; }
# After a stale record was cleaned up the paths have been changed, so that is what is said.
cleaned=0
refuse_late() {
  [ "$cleaned" = 0 ] || dh_die "$* The stale record was cleaned up first; nothing else was changed."
  refuse "$@"
}

# "OWNER GROUP MODE", "absent" or "link" for a logical path.
path_now() {
  _r=$(dh_real "$1")
  if [ -L "$_r" ]; then echo link
  elif [ -e "$_r" ]; then owner_group_mode "$_r" || echo unreadable
  else echo absent
  fi
}

# ---- the record --------------------------------------------------------------------------------------------------
# Reads module.state into st_phase, want_user, ctl_was, bdir_was, boot_was and mod_was. Fails if it is not root-owned
# or incomplete.
read_state() {
  { [ -f "$sf" ] && dh_root_owned_strict "$sf"; } || return 1
  st_phase=$(awk '$1 == "phase" { print $2; exit }' "$sf")
  want_user=$(awk '$1 == "user" { print $2; exit }' "$sf")
  ctl_was=$(awk '$1 == "vmmctl" { print $2 " " $3 " " $4; exit }' "$sf")
  bdir_was=$(awk '$1 == "bhyvedir" { $1 = ""; sub(/^ /, ""); print; exit }' "$sf")
  boot_was=$(awk '$1 == "boot_id" { print $2; exit }' "$sf")
  mod_was=$(awk '$1 == "module" { print $2; exit }' "$sf")
  case $st_phase in loading | loaded | unloading) ;; *) return 1 ;; esac
  [ -n "$want_user" ] && [ -n "$ctl_was" ] && [ -n "$bdir_was" ] && [ -n "$boot_was" ] && [ -n "$mod_was" ]
}
# Writes the whole record to a new file and renames it over the old one, so it is never half written.
write_state() { # PHASE
  {
    printf 'phase %s\n' "$1"
    printf 'vmmctl %s\n' "$ctl_was"
    printf 'bhyvedir %s\n' "$bdir_was"
    printf 'user %s\n' "$want_user"
    printf 'boot_id %s\n' "$boot_id"
    printf 'module %s\n' "$module"
  } >"$sf.new" || return 1
  chmod 0444 "$sf.new" || return 1
  mv -f "$sf.new" "$sf"
}

# Where things stand, in one word, in cls (and the record in the variables above):
#   none     no record
#   bad      a record that is incomplete or not root-owned
#   stale    a record, and the module is not loaded or this is another boot
#   ours     a record, and the module loaded is the one it describes
#   foreign  a record, and a different vmm module is loaded now
#   nopath   a record, the module is loaded in this boot, but kldstat -v does not show its path
classify() {
  if [ ! -e "$sf" ] && [ ! -L "$sf" ]; then cls=none; return 0; fi
  read_state || { cls=bad; return 0; }
  is_loaded || { cls=stale; return 0; }
  [ "$boot_id" = "$boot_was" ] || { cls=stale; return 0; }
  _vp=$(dh_vmm_path) || { cls=nopath; return 0; }
  if [ "$_vp" = "$mod_was" ]; then cls=ours; else cls=foreign; fi
}

# ---- the paths ---------------------------------------------------------------------------------------------------
# Owner and mode may each be the user's/ours or the recorded one, so a restore that stopped between chown and chmod can be
# finished by the next run. The mode is the one the load sets, or the recorded one.
mixed_ok() { # CURRENT RECORDED LOADMODE
  [ "$1" != link ] && [ "$1" != unreadable ] || return 1
  _cur_o=${1%% *}
  _cur_m=${1##* }
  _rec_o=${2%% *}
  _rec_m=${2##* }
  { [ "$_cur_o" = "$want_user" ] || [ "$_cur_o" = "$_rec_o" ]; } && { [ "$_cur_m" = "$3" ] || [ "$_cur_m" = "$_rec_m" ]; }
}
ctl_ok() {
  _n=$(path_now "$ctl")
  [ "$_n" = absent ] || [ "$_n" = "$ctl_was" ] || mixed_ok "$_n" "$ctl_was" 600
}
bdir_ok() {
  _n=$(path_now "$bdir")
  [ "$_n" = "$bdir_was" ] && return 0
  if [ "$bdir_was" = absent ]; then
    mixed_ok "$_n" "root wheel 755" 700
  else
    [ "$_n" = absent ] || mixed_ok "$_n" "$bdir_was" 700
  fi
}
soft_run() {
  printf '+ %s\n' "$*"
  "$@" && return 0
  dh_err "command failed: $*"
  _failed=1
  [ "$_soft" = 1 ] || exit "$DH_RC_FAIL"
}
# Puts the two paths back as recorded. Idempotent: a path already restored is left alone. With "best" it goes on after an
# error; it then returns 1 if anything failed.
restore_paths() {
  _soft=0 _failed=0
  [ "${1:-}" != best ] || _soft=1
  _n=$(path_now "$ctl")
  if [ "$_n" != absent ] && [ "$_n" != "$ctl_was" ]; then
    # shellcheck disable=SC2086
    set -- $ctl_was
    soft_run chown "$1:$2" "$(dh_real "$ctl")"
    soft_run chmod "$3" "$(dh_real "$ctl")"
  fi
  _n=$(path_now "$bdir")
  if [ "$bdir_was" = absent ]; then
    if [ "$_n" != absent ] && ! rmdir "$(dh_real "$bdir")" 2>/dev/null; then
      dh_err "warning: $bdir could not be removed (not empty?); it is handed back to root:wheel mode 0755"
      soft_run chown root:wheel "$(dh_real "$bdir")"
      soft_run chmod 755 "$(dh_real "$bdir")"
    fi
  elif [ "$_n" != absent ] && [ "$_n" != "$bdir_was" ]; then
    # shellcheck disable=SC2086
    set -- $bdir_was
    soft_run chown "$1:$2" "$(dh_real "$bdir")"
    soft_run chmod "$3" "$(dh_real "$bdir")"
  fi
  return "$_failed"
}

# A record that is stale: put the paths back and remove it. Refuses, with nothing changed, if a path is not as recorded.
clean_stale() {
  dh_err "module.state ($st_phase) is left from an earlier boot, or the module it describes is no longer loaded. Putting the paths back and removing it."
  { ctl_ok && bdir_ok; } || refuse "$ctl or $bdir is neither as $state_file recorded nor as the load left it. Fix them by hand and remove $state_file."
  restore_paths || dh_die "could not put everything back; $state_file is kept. Run this again after fixing the error above."
  rm -f "$sf" "$sf.new"
  cleaned=1
}

# ---- unload ------------------------------------------------------------------------------------------------------
cannot_read_boot_id() {
  refuse "cannot read kern.boot_id (sysctl -b), so a record from this boot cannot be told from an old one."
}
refuse_by_class() {
  case $cls in
    bad) refuse "$state_file is incomplete or not root-owned." ;;
    nopath) refuse "a vmm module is loaded but kldstat -v does not show where it came from, so it cannot be told whether it is the one $state_file describes." ;;
    foreign) refuse "the vmm module loaded now (from $(dh_vmm_path)) is not the one $state_file describes (from $mod_was). It is not touched. Unload it yourself, then run this again to put the paths back." ;;
  esac
}

trap 'exit 130' HUP INT TERM
boot_id=$(dh_boot_id) || boot_id=''

if [ "$action" = unload ]; then
  [ -n "$boot_id" ] || cannot_read_boot_id
  classify
  case $cls in
    none)
      is_loaded || dh_die "no vmm module is loaded; nothing to unload"
      dh_die "no record of an earlier load ($state_file is missing), so the vmm module loaded now is not known to be ours. Nothing was changed; unload it yourself with kldunload if you want it gone."
      ;;
    bad | nopath | foreign) refuse_by_class ;;
    stale)
      clean_stale
      if is_loaded; then dh_say "a vmm module is loaded now, but not the one the record described, so it was not unloaded"; fi
      dh_say "cleaned up the stale record"
      exit 0
      ;;
  esac
  # ours
  ctl_ok || refuse "$ctl is not as the load left it (now '$(path_now "$ctl")', expected '$want_user ... 600')."
  bdir_ok || refuse "$bdir is not as the load left it (now '$(path_now "$bdir")', expected '$want_user ... 700')."
  write_state unloading || dh_die "cannot write $state_file"
  run "$(dh_real /sbin/kldunload)" vmm
  restore_paths
  rm -f "$sf"
  dh_say "unloaded vmm and put $ctl and $bdir back"
  exit 0
fi

# ---- load --------------------------------------------------------------------------------------------------------
fail_and_roll_back() {
  trap '' HUP INT TERM
  dh_err "$1; rolling back"
  _ok=1
  restore_paths best || _ok=0
  # Only a module that is ours is unloaded: our kldload exited 0, or kldstat -v shows the path we loaded from. A vmm
  # that someone else loaded (the stock one, just before ours failed) is left alone.
  if is_loaded; then
    if [ "$kl_ok" = 1 ] || [ "$(dh_vmm_path 2>/dev/null)" = "$module" ]; then
      "$(dh_real /sbin/kldunload)" vmm || { dh_err "kldunload failed"; _ok=0; }
    else
      dh_err "a vmm module is loaded that is not ours (not from $module); it is left loaded"
    fi
  fi
  if [ "$_ok" = 1 ]; then
    rm -f "$sf" "$sf.new"
  else
    dh_err "not everything could be undone, so $state_file is kept. Run dhyve-module.sh unload (or load) again to finish it."
  fi
  exit "${rb_rc:-$DH_RC_FAIL}"
}
lrun() {
  printf '+ %s\n' "$*"
  "$@" || fail_and_roll_back "command failed: $*"
}
kl_ok=0

[ -n "$boot_id" ] || cannot_read_boot_id
classify
case $cls in
  none | stale) ;;
  ours)
    if [ "$st_phase" = loaded ]; then refuse "an earlier load is still in place. Run dhyve-module.sh unload first."; fi
    refuse "an earlier $st_phase was interrupted ($state_file says $st_phase). Run dhyve-module.sh unload to put things back."
    ;;
  *) refuse_by_class ;;
esac
if is_loaded; then
  refuse "a vmm module is loaded already (the stock one, or one this script did not load). It is not unloaded for you."
fi
if "$kldstat" -q -n hwpmc 2>/dev/null; then
  refuse "hwpmc is loaded; the dhyve module uses a performance counter that hwpmc owns. Reboot to clear it."
fi
x2=$(sysctl -n hw.apic.x2apic_mode 2>/dev/null || true)
[ "$x2" = 1 ] || refuse "hw.apic.x2apic_mode is '${x2:-unreadable}', not 1. The module may fault the host in that state, so it is not loaded. dhyve-host-setup.sh adds the loader setting; reboot, then try again."

sl=$(dh_splitlock_problem) || refuse "$sl"

manifest=$prefix/install.manifest
[ -f "$(dh_real "$module")" ] && [ ! -L "$(dh_real "$module")" ] || refuse "no module file at $module (a link is refused too)."
[ -f "$(dh_real "$manifest")" ] || refuse "no $manifest; run dhyve-host-setup.sh."
# The chain from bin up to / : bin itself, the prefix and every parent.
if bad=$(dh_chain_root_owned "$prefix/bin"); then
  :
else
  refuse "$bad is not owned by root or can be written by others; root would load a module someone else can swap."
fi
dh_root_owned_strict "$(dh_real "$module")" || refuse "$module is not owned by root or can be written by others."
dh_root_owned_strict "$(dh_real "$manifest")" || refuse "$manifest is not owned by root or can be written by others."

want=$(awk '$1 == "sha256" && $3 == "bin/vmm.ko" { print $2; exit }' "$(dh_real "$manifest")")
[ -n "$want" ] || refuse "$manifest has no entry for bin/vmm.ko."
got=$(dh_sha256 "$(dh_real "$module")")
[ "$got" = "$want" ] || refuse "the module differs from $manifest (file $got, manifest $want). It was not loaded."
if bad=$(dh_chain_root_owned "$(dirname "$bdir")"); then
  :
else
  refuse "$bad is not owned by root or can be written by others, so root should not create $bdir under it."
fi

[ "$cls" != stale ] || clean_stale

# /var/run/bhyve: absent, or a real directory that root owns and nobody else can write to.
bdir_real=$(dh_real "$bdir")
if [ -e "$bdir_real" ] || [ -L "$bdir_real" ]; then
  dh_root_owned_strict "$bdir_real" && [ -d "$bdir_real" ] || refuse_late "$bdir exists but is a link, is not a directory, is not owned by root or can be written by others. Fix that first."
  bdir_was=$(owner_group_mode "$bdir_real") || refuse_late "cannot read $bdir."
else
  bdir_was=absent
fi
ctl_was='root wheel 660'
want_user=$user

dh_say "module sha256 $got matches $manifest"
trap 'rb_rc=130; fail_and_roll_back "interrupted"' HUP INT TERM
write_state loading || fail_and_roll_back "cannot write $state_file; nothing was loaded"
lrun "$(dh_real /sbin/kldload)" "$module"
kl_ok=1

# The device must be what the source says it is before it is given away.
now=$(owner_group_mode "$(dh_real "$ctl")") || now=missing
if [ "$now" != "$ctl_was" ]; then
  _expected=$ctl_was
  ctl_was=$now # not ours to change: the roll-back must leave it as it is
  fail_and_roll_back "$ctl is not what was expected (now '$now', expected '$_expected'), so it was not given to $user"
fi

if [ "$bdir_was" = absent ]; then
  lrun install -d -o "$user" -m 0700 "$bdir_real"
else
  lrun chown "$user" "$bdir_real"
  lrun chmod 0700 "$bdir_real"
fi
lrun chown "$user" "$(dh_real "$ctl")"
lrun chmod 0600 "$(dh_real "$ctl")"
write_state loaded || fail_and_roll_back "cannot write $state_file"

dh_say "loaded. $("$kldstat" -n vmm | tail -n 1 | sed 's/^[[:space:]]*//')"
dh_say "$ctl and $bdir now belong to $user. $user can use the kernel vmm interface; use a dedicated account on a machine nobody else uses."
dh_say "Next: dhyve-host-check.sh --loaded"
