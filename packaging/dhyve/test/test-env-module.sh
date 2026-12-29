# shellcheck shell=sh
# shellcheck disable=SC2016,SC1091,SC2034
# Part of test-dhyve.sh: sourced by it, shares its helpers and counters.
# ==== 6. write-env ===================================================================================================
env_box() {
  freebsd_box
  mkdir -p "$SB/root/opt/p/bin" "$SB/root/opt/p/lib" "$SB/root/opt/p/img" "$SB/root/var/s"
  printf 'bhyve\n' >"$SB/root/opt/p/bin/bhyve"
  printf 'bhyvectl\n' >"$SB/root/opt/p/bin/bhyvectl"
  printf 'libbytes\n' >"$SB/root/opt/p/lib/libvmmapi.so.7"
  printf 'uvmembytes\n' >"$SB/root/opt/p/lib/libuvmem.so.1"
  printf 'kern\n' >"$SB/root/opt/p/img/kernel"
  printf 'rd\n' >"$SB/root/opt/p/img/initrd"
}
we() { run dhyve-write-env.sh --prefix /opt/p --state /var/s --kernel /opt/p/img/kernel --initrd /opt/p/img/initrd --out "$SB/dhyve.env" "$@"; }
loaded_var() { (. "$SB/dhyve.env" && eval "printf '%s' \"\${$1:-}\""); }

t_begin "write-env: the recipe's library pin follows from the manifest rule"
# The recipe records sha256 of '<lib sha>  libvmmapi.so.7' + newline as 3f5f50e3 for the one-file library directory.
got=$(printf '%s  %s\n' 5a48876b6d395fd766545731bf9eec30f9778a5741d33c260997fb133f0cb9e9 libvmmapi.so.7 | shasum -a 256 | cut -d' ' -f1)
case $got in 3f5f50e3*) ;; *) fail_now "manifest rule gives $got" ;; esac
t_end

t_begin "write-env: computes the three pins from the files on the machine and names every setting"
env_box
we
assert_rc 0
assert_eq "$(loaded_var HAIRSPRING_DHYVE_PIN_BHYVE)" "$(sha "$SB/root/opt/p/bin/bhyve")" "bhyve pin"
assert_eq "$(loaded_var HAIRSPRING_DHYVE_PIN_BHYVECTL)" "$(sha "$SB/root/opt/p/bin/bhyvectl")" "bhyvectl pin"
assert_eq "$(loaded_var HAIRSPRING_DHYVE_PIN_LIB)" "$(printf '%s  libuvmem.so.1\n%s  libvmmapi.so.7\n' "$(sha "$SB/root/opt/p/lib/libuvmem.so.1")" "$(sha "$SB/root/opt/p/lib/libvmmapi.so.7")" | shasum -a 256 | cut -d' ' -f1)" "library pin"
for v in BHYVE BHYVECTL LIB STATE KERNEL INITRD CORE PIN_BHYVE PIN_BHYVECTL PIN_LIB; do
  [ -n "$(loaded_var "HAIRSPRING_DHYVE_$v")" ] || fail_now "HAIRSPRING_DHYVE_$v is empty"
done
assert_eq "$(loaded_var HAIRSPRING_DHYVE_BHYVE)" /opt/p/bin/bhyve "logical path, not the sandbox path"
assert_eq "$(loaded_var HAIRSPRING_DHYVE_CORE)" 1
assert_eq "$(loaded_var HAIRSPRING_DHYVE_STAMP)" "" "no stamp unless asked"
t_end

t_begin "write-env: two library files are sorted by name, a stamp and core are written when asked, a second run is a no-op"
env_box
printf 'second\n' >"$SB/root/opt/p/lib/aaa.so"
we --core 3 --stamp 20261201T0540Z
assert_rc 0
want=$(printf '%s  aaa.so\n%s  libuvmem.so.1\n%s  libvmmapi.so.7\n' "$(sha "$SB/root/opt/p/lib/aaa.so")" "$(sha "$SB/root/opt/p/lib/libuvmem.so.1")" "$(sha "$SB/root/opt/p/lib/libvmmapi.so.7")" | shasum -a 256 | cut -d' ' -f1)
assert_eq "$(loaded_var HAIRSPRING_DHYVE_PIN_LIB)" "$want" "library pin over two files"
assert_eq "$(loaded_var HAIRSPRING_DHYVE_CORE)" 3
assert_eq "$(loaded_var HAIRSPRING_DHYVE_STAMP)" 20261201T0540Z
before=$(cat "$SB/dhyve.env")
we --core 3 --stamp 20261201T0540Z
assert_rc 0
assert_out_has "already up to date"
assert_eq "$(cat "$SB/dhyve.env")" "$before"
we --core 2 --stamp 20261201T0540Z
assert_rc 1
assert_err_has "was not overwritten"
t_end

t_begin "write-env: refuses when libuvmem.so.1 or libvmmapi.so.7 is missing, and writes nothing"
env_box
/bin/rm "$SB/root/opt/p/lib/libuvmem.so.1"
we
assert_rc 1
assert_err_has "libuvmem.so.1 is missing from /opt/p/lib"
assert_absent "$SB/dhyve.env"
env_box
/bin/rm "$SB/root/opt/p/lib/libvmmapi.so.7"
we
assert_rc 1
assert_err_has "libvmmapi.so.7 is missing from /opt/p/lib"
assert_absent "$SB/dhyve.env"
t_end

t_begin "write-env: guest files may be anywhere plain"
env_box
mkdir -p "$SB/root/elsewhere"
printf 'k\n' >"$SB/root/elsewhere/kernel"
run dhyve-write-env.sh --prefix /opt/p --state /var/s --kernel /elsewhere/kernel --initrd /opt/p/img/initrd --out "$SB/dhyve2.env"
assert_rc 0
assert_err_lacks "warning"
t_end

t_begin "write-env: refuses links, missing files, unusable paths and bad values"
env_box
rm "$SB/root/opt/p/bin/bhyve"
ln -s "$SB/root/opt/p/bin/bhyvectl" "$SB/root/opt/p/bin/bhyve"
we
assert_rc 1
assert_err_has "not a regular file (a link is refused too): /opt/p/bin/bhyve"
env_box
ln -s "$SB/root/opt/p/img/kernel" "$SB/root/opt/p/lib/extra.so"
we
assert_rc 1
assert_err_has "is not a regular file (a link is refused)"
env_box
rm "$SB/root/opt/p/img/initrd"
we
assert_rc 1
assert_err_has "not a regular file"
env_box
rmdir "$SB/root/var/s"
we
assert_rc 1
assert_err_has "state directory does not exist"
env_box
run dhyve-write-env.sh --prefix "/opt/p q" --state /var/s --kernel /opt/p/img/kernel --initrd /opt/p/img/initrd --out "$SB/e"
assert_rc 1
assert_err_has "not an absolute path of letters"
run dhyve-write-env.sh --prefix /opt/p --state /var/s --kernel "/opt/p/img/a=b" --initrd /opt/p/img/initrd --out "$SB/e"
assert_rc 1
run dhyve-write-env.sh --prefix /opt/p --state /var/s --kernel "/opt/p/img/../img/kernel" --initrd /opt/p/img/initrd --out "$SB/e"
assert_rc 1
we --core 4
assert_rc 1
assert_err_has "--core must be 1, 2 or 3"
we --core 0
assert_rc 1
assert_err_has "--core must be 1, 2 or 3"
we --stamp nonsense
assert_rc 1
assert_err_has "--stamp must look like"
assert_absent "$SB/dhyve.env"
t_end

# ==== 7. module ======================================================================================================
mod_box() {
  freebsd_box
  owner_fakes
  mkdir -p "$SB/root/opt/hs-dhyve/bin" "$SB/root/var/run" "$SB/root/dev"
  printf 'module-bytes\n' >"$SB/root/opt/hs-dhyve/bin/vmm.ko"
  printf 'sha256 %s bin/vmm.ko\n' "$(sha "$SB/root/opt/hs-dhyve/bin/vmm.ko")" >"$SB/root/opt/hs-dhyve/install.manifest"
  fake kldload "$COUNTSNIP"'
case "$(cat "$SB/kldmode" 2>/dev/null)" in
  stock-fail) printf "/boot/kernel/vmm.ko\n" >"$SB/loaded/vmm"; exit 1 ;;
  ours-fail) printf "%s\n" "$1" >"$SB/loaded/vmm"; : >"$SB/root/dev/vmmctl"; exit 1 ;;
esac
n=$(basename "$1" .ko); printf "%s\n" "$1" >"$SB/loaded/$n"; : >"$SB/root/dev/vmmctl"
printf "%s\t0\troot\twheel\t%s\n" "$SB/root/dev/vmmctl" "${SB_VMMCTL_MODE:-660}" >>"$SB/stat.map"' "$SB/root/sbin"
  fake mv "$COUNTSNIP"'
exec "$SB/../real/mv" "$@"' "$SB/bin"
  fake kldunload "$COUNTSNIP"'
[ ! -f "$SB/kldunload.fail" ] || exit 1
[ -f "$SB/loaded/$1" ] || exit 1
rm -f "$SB/loaded/$1" "$SB/root/dev/vmmctl"; : >"$SB/unloaded"' "$SB/root/sbin"
  printf '0\n' >"$SB/uid"
  rm -f "$SB/unloaded" "$SB/cnt" "$SB/failat" "$SB/failmode" "$SB/sticky" "$SB/failing" "$SB/bootid.fail" "$SB/kldstat.nopath" "$SB/kldmode" "$SB/kldunload.fail"
  cp "$SB/root/boot/loader.conf" "$SB/loader.before"
  CTL=$SB/root/dev/vmmctl
  BDIR=$SB/root/var/run/bhyve
}
md() { run dhyve-module.sh "$@"; }
last_of() { grep -F -- "$1	" "$SB/stat.map" | tail -n 1 | cut -f"$2"; }

t_begin "module load: loads the checked module, gives /dev/vmmctl and /var/run/bhyve to the user, records what was there"
mod_box
md load --user alice
assert_rc 0
assert_log_has "kldload /opt/hs-dhyve/bin/vmm.ko"
assert_log_lacks "sudo"
assert_exists "$SB/loaded/vmm"
assert_eq "$(last_of "$CTL" 3)" alice "vmmctl owner"
assert_eq "$(last_of "$CTL" 5)" 600 "vmmctl mode"
assert_eq "$(last_of "$BDIR" 3)" alice "bhyve dir owner"
assert_eq "$(last_of "$BDIR" 5)" 700 "bhyve dir mode"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "phase loaded"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "module /opt/hs-dhyve/bin/vmm.ko"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "boot_id 00000000000000000000000000000001"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "vmmctl root wheel 660"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "bhyvedir absent"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "user alice"
assert_out_has "dedicated account"
assert_eq "$(cat "$SB/root/boot/loader.conf")" "$(cat "$SB/loader.before")" "loader.conf"
assert_absent "$SB/root/etc/rc.conf"
assert_no_forbidden
t_end

t_begin "module load and unload: need root"
mod_box
printf '1000\n' >"$SB/uid"
md load --user alice
assert_rc 1
assert_err_has "run this as root"
assert_log_lacks "kldload"
t_end

t_begin "module load: an existing root-owned /var/run/bhyve is recorded and changed"
mod_box
mkdir -p "$BDIR"
map_set "$BDIR" 0 root wheel 755
md load --user alice
assert_rc 0
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "bhyvedir root wheel 755"
assert_eq "$(last_of "$BDIR" 3)" alice
t_end

t_begin "module load: needs a real, ordinary --user"
mod_box
md load
assert_rc 2
md load --user root
assert_rc 1
assert_err_has "ordinary account"
md load --user nobody-such
assert_rc 1
assert_err_has "no account named"
assert_log_lacks "kldload"
t_end

refuse_load() {
  assert_rc 1
  assert_err_has "$1"
  assert_log_lacks "kldload"
}
t_begin "module load: refuses when the stock vmm is loaded"
mod_box
: >"$SB/loaded/vmm"
md load --user alice
refuse_load "a vmm module is loaded already"
t_end

t_begin "module load: refuses when hwpmc is loaded"
mod_box
: >"$SB/loaded/hwpmc"
md load --user alice
refuse_load "hwpmc is loaded"
t_end

t_begin "module load and unload: refuse while a virtual machine exists"
mod_box
mkdir -p "$SB/root/dev/vmm"
: >"$SB/root/dev/vmm/vmvx_20261201T0540Z_XB_r02"
md load --user alice
refuse_load "a virtual machine exists"
: >"$SB/loaded/vmm"
md unload
assert_rc 1
assert_err_has "a virtual machine exists"
assert_absent "$SB/unloaded"
t_end

t_begin "module load: refuses when the module hash differs from the install manifest"
mod_box
printf 'tampered\n' >"$SB/root/opt/hs-dhyve/bin/vmm.ko"
md load --user alice
refuse_load "the module differs from"
t_end

t_begin "module load: refuses without the manifest, with x2APIC off, or with a module root does not own"
mod_box
rm "$SB/root/opt/hs-dhyve/install.manifest"
md load --user alice
refuse_load "no /opt/hs-dhyve/install.manifest"
mod_box
sysctl_set hw.apic.x2apic_mode 0
md load --user alice
refuse_load "not 1"
mod_box
map_set "$SB/root/opt/hs-dhyve/bin/vmm.ko" 1001 alice wheel 755
md load --user alice
refuse_load "vmm.ko is not owned by root"
mod_box
map_set "$SB/root/opt" 1001 alice wheel 777
md load --user alice
refuse_load "/opt is not owned by root"
mod_box
map_set "$SB/root/opt/hs-dhyve/bin" 1001 alice wheel 755
md load --user alice
refuse_load "/opt/hs-dhyve/bin is not owned by root"
mod_box
map_set "$SB/root/opt/hs-dhyve/bin" 0 root wheel 775
md load --user alice
refuse_load "/opt/hs-dhyve/bin is not owned by root"
t_end

t_begin "module load: refuses before loading when /var/run/bhyve is not what is expected"
mod_box
mkdir -p "$BDIR"
map_set "$BDIR" 1001 bob wheel 755
md load --user alice
refuse_load "/var/run/bhyve"
mod_box
mkdir -p "$BDIR"
map_set "$BDIR" 0 root wheel 777
md load --user alice
refuse_load "/var/run/bhyve"
mod_box
ln -s "$SB/elsewhere" "$BDIR"
md load --user alice
refuse_load "/var/run/bhyve"
t_end

t_begin "module load: if /dev/vmmctl is not root:wheel 0660 after the load, nothing is given away"
mod_box
RUN_EXTRA=SB_VMMCTL_MODE=666
md load --user alice
RUN_EXTRA=
assert_rc 1
assert_err_has "/dev/vmmctl is not what was expected"
assert_log_lacks "chown"
assert_absent "$SB/root/opt/hs-dhyve/module.state"
t_end

t_begin "module unload: puts both back, removes the directory it made, unloads, and refuses without the record"
mod_box
md unload
assert_rc 1
assert_err_has "no vmm module is loaded"
md load --user alice
assert_rc 0
: >"$SB/calls.log"
md unload
assert_rc 0
assert_exists "$SB/unloaded"
assert_eq "$(grep -E '^(kldunload|chown)' "$SB/calls.log" | head -n 1)" "kldunload vmm" "kldunload runs before any path is changed back"
assert_absent "$BDIR"
assert_absent "$SB/root/opt/hs-dhyve/module.state"
mod_box
: >"$SB/loaded/vmm"
md unload
assert_rc 1
assert_err_has "no record of an earlier load"
assert_absent "$SB/unloaded"
t_end

t_begin "module unload: restores an existing /var/run/bhyve to what it was"
mod_box
mkdir -p "$BDIR"
map_set "$BDIR" 0 root wheel 755
md load --user alice
md unload
assert_rc 0
assert_exists "$BDIR"
assert_eq "$(last_of "$BDIR" 3)" root
assert_eq "$(last_of "$BDIR" 5)" 755
t_end

t_begin "module unload: refuses when ownership is not as it was left"
mod_box
md load --user alice
map_set "$CTL" 1001 bob wheel 600
md unload
assert_rc 1
assert_err_has "/dev/vmmctl is not as the load left it"
assert_absent "$SB/unloaded"
mod_box
md load --user alice
map_set "$BDIR" 1001 bob wheel 700
md unload
assert_rc 1
assert_err_has "/var/run/bhyve is not as the load left it"
assert_absent "$SB/unloaded"
t_end

t_begin "module: bad usage and unusable prefix"
mod_box
md
assert_rc 2
md sideways
assert_rc 2
md load --user alice --prefix "/opt/a b"
assert_rc 1
assert_err_has "--prefix must be an absolute path"
t_end

# ---- a reboot, a failed unload, a half-done load -----------------------------------------------------------------------
reboot_box() { # what a reboot does: the module and its device are gone, /var/run is empty, the boot time changes
  rm -f "$SB/loaded/vmm" "$CTL"
  rm -rf "$BDIR"
  set_boot_id 2
}
t_begin "module: after a reboot the stale state is reported and cleared by load"
mod_box
md load --user alice
assert_rc 0
reboot_box
md load --user alice
assert_rc 0
assert_err_has "left from an earlier boot"
assert_exists "$SB/loaded/vmm"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "boot_id 00000000000000000000000000000002"
t_end

t_begin "module: after a reboot unload clears the stale state without touching a module it did not load"
mod_box
md load --user alice
reboot_box
md unload
assert_rc 0
assert_out_has "cleaned up the stale record"
assert_absent "$SB/root/opt/hs-dhyve/module.state"
assert_absent "$SB/unloaded"
mod_box
md load --user alice
rm -rf "$BDIR"
set_boot_id 2
: >"$SB/loaded/vmm"
md unload
assert_rc 0
assert_out_has "was not unloaded"
assert_absent "$SB/unloaded"
t_end

t_begin "module: a leftover user-owned /var/run/bhyve after a reboot is put back by load"
mod_box
md load --user alice
rm -f "$SB/loaded/vmm" "$CTL"
set_boot_id 2
md load --user alice
assert_rc 0
assert_eq "$(last_of "$BDIR" 3)" alice
t_end

t_begin "module load: a second load while one is in place is refused"
mod_box
md load --user alice
md load --user alice
assert_rc 1
assert_err_has "an earlier load is still in place"
t_end

clean_after_failed_load() {
  assert_absent "$SB/loaded/vmm"
  assert_absent "$SB/root/opt/hs-dhyve/module.state"
  assert_absent "$SB/root/opt/hs-dhyve/module.state.new"
}
t_begin "module load: a failure at every step is rolled back, and the next load works"
n=1
more=1
while [ "$more" = 1 ] && [ $n -le 15 ]; do
  mod_box
  mkdir -p "$BDIR"
  map_set "$BDIR" 0 root wheel 755
  printf '%s\n' "$n" >"$SB/failat"
  md load --user alice
  if [ "$RC" = 0 ]; then
    more=0
  else
    assert_rc 1
    clean_after_failed_load
    assert_eq "$(last_of "$BDIR" 3)" root "step $n: bhyve dir owner back"
    assert_eq "$(last_of "$BDIR" 5)" 755 "step $n: bhyve dir mode back"
    rm -f "$SB/failat"
    md load --user alice
    assert_rc 0
    assert_exists "$SB/loaded/vmm"
  fi
  n=$((n + 1))
done
[ $n -ge 8 ] || fail_now "only $n steps were exercised"
t_end

t_begin "module load: a failure at every step, with /var/run/bhyve absent, leaves it absent"
n=1
more=1
while [ "$more" = 1 ] && [ $n -le 15 ]; do
  mod_box
  printf '%s\n' "$n" >"$SB/failat"
  md load --user alice
  if [ "$RC" = 0 ]; then
    more=0
  else
    clean_after_failed_load
    assert_absent "$BDIR"
    rm -f "$SB/failat"
    md load --user alice
    assert_rc 0
  fi
  n=$((n + 1))
done
t_end

t_begin "module unload: a failure at every step, and the next unload finishes the job"
n=1
more=1
while [ "$more" = 1 ] && [ $n -le 15 ]; do
  mod_box
  mkdir -p "$BDIR"
  map_set "$BDIR" 0 root wheel 755
  md load --user alice
  assert_rc 0
  rm -f "$SB/cnt"
  printf '%s\n' "$n" >"$SB/failat"
  md unload
  if [ "$RC" = 0 ]; then
    more=0
  else
    assert_rc 1
    rm -f "$SB/failat"
    md unload
    assert_rc 0
  fi
  assert_absent "$SB/loaded/vmm"
  assert_absent "$SB/root/opt/hs-dhyve/module.state"
  assert_eq "$(last_of "$BDIR" 3)" root "step $n: owner back"
  assert_eq "$(last_of "$BDIR" 5)" 755 "step $n: mode back"
  n=$((n + 1))
done
[ $n -ge 3 ] || fail_now "only $n steps were exercised"
t_end

t_begin "module: paths already restored are accepted, and a bad record is refused"
mod_box
md load --user alice
map_set "$BDIR" 0 root wheel 755
rm -rf "$BDIR"
md unload
assert_rc 0
mod_box
md load --user alice
map_set "$SB/root/opt/hs-dhyve/module.state" 1001 alice wheel 444
md unload
assert_rc 1
assert_err_has "not root-owned"
assert_absent "$SB/unloaded"
mod_box
md load --user alice
rm -rf "$BDIR"
ln -s "$SB/elsewhere" "$BDIR"
md unload
assert_rc 1
assert_err_has "/var/run/bhyve is not as the load left it"
assert_absent "$SB/unloaded"
t_end

t_begin "module load: a manifest that is not root-owned, or a user-owned /var/run, is refused"
mod_box
map_set "$SB/root/opt/hs-dhyve/install.manifest" 1001 alice wheel 644
md load --user alice
refuse_load "install.manifest is not owned by root"
mod_box
map_set "$SB/root/var/run" 1001 alice wheel 755
md load --user alice
refuse_load "/var/run is not owned by root"
t_end

# ==== 7b. module: the boot id, the module's path, the phases, interrupted runs ======================================
# A fingerprint of everything a refused run must leave alone: the owners and modes, the module and the record.
sig() { { cat "$SB/stat.map"; ls "$SB/loaded"; cat "$SB/root/opt/hs-dhyve/module.state" 2>/dev/null; ls "$SB/root/var/run" "$SB/root/dev"; } | cksum; }
nothing_called() { assert_log_lacks "kldload"; assert_log_lacks "kldunload"; assert_log_lacks "chown"; assert_log_lacks "chmod"; assert_log_lacks "install"; }

t_begin "module: a step of the clock (kern.boottime) does not make a loaded module look stale"
mod_box
md load --user alice
sysctl_set kern.boottime '{ sec = 9999, usec = 0 }'
md load --user alice
assert_rc 1
assert_err_has "an earlier load is still in place"
md unload
assert_rc 0
assert_exists "$SB/unloaded"
assert_absent "$SB/root/opt/hs-dhyve/module.state"
t_end

# kern.boot_id is read with sysctl -b and must be exactly 16 bytes from a command that succeeded. The stand-in prints nothing
# for -n, as the real one does, so a script that read it with -n would fail every test here.
unreadable_id() { # WHAT
  case $1 in
    missing) rm -f "$SB/bootid.raw" ;;
    fails) printf 'early\n' >"$SB/bootid.fail" ;;
    fails-after-output) printf 'late\n' >"$SB/bootid.fail" ;;
    short) printf '\001\002\003' >"$SB/bootid.raw" ;;
    long) printf '\001\002\003\004\005\006\007\010\011\012\013\014\015\016\017\020\021' >"$SB/bootid.raw" ;;
    empty) : >"$SB/bootid.raw" ;;
  esac
}
t_begin "module: an unreadable boot id stops load and unload before anything is changed"
for what in missing fails fails-after-output short long empty; do
  mod_box
  unreadable_id "$what"
  : >"$SB/calls.log"
  md load --user alice
  assert_rc 1
  assert_err_has "cannot read kern.boot_id"
  assert_err_has "Nothing was changed"
  nothing_called
  assert_absent "$SB/root/opt/hs-dhyve/module.state"
  mod_box
  md load --user alice
  assert_rc 0
  before=$(sig)
  unreadable_id "$what"
  : >"$SB/calls.log"
  md unload
  assert_rc 1
  assert_err_has "cannot read kern.boot_id"
  assert_err_has "Nothing was changed"
  nothing_called
  assert_eq "$(sig)" "$before" "$what: nothing changed by unload"
done
t_end

t_begin "module: the boot id is read with sysctl -b, never -n"
mod_box
md load --user alice
assert_rc 0
assert_log_has "sysctl -b kern.boot_id"
assert_log_lacks "sysctl -n kern.boot_id"
t_end

# One row for each state a run can find, and what load and unload do with it. Each row is a function that builds the state
# from a fresh machine; the expectations are: exit code, a text in the error output, and whether kldunload ran.
st_none() { :; }
st_loaded() { md load --user alice; }
st_reboot() { md load --user alice; reboot_box; }
st_handunload() { md load --user alice; rm -f "$SB/loaded/vmm" "$CTL"; }
st_foreign() { md load --user alice; rm -f "$SB/loaded/vmm" "$CTL"; : >"$SB/loaded/vmm"; }
st_foreign_reboot() { md load --user alice; reboot_box; : >"$SB/loaded/vmm"; }
st_nopath() { md load --user alice; : >"$SB/kldstat.nopath"; }
st_stock() { : >"$SB/loaded/vmm"; }
st_badrecord() { md load --user alice; map_set "$SB/root/opt/hs-dhyve/module.state" 1001 alice wheel 444; }
st_incomplete() { md load --user alice; printf 'phase loaded\nuser alice\n' >"$SB/root/opt/hs-dhyve/module.state"; }
st_dangling() { ln -s "$SB/nowhere" "$SB/root/opt/hs-dhyve/module.state"; }
st_clockstep() { md load --user alice; sysctl_set kern.boottime '{ sec = 7777, usec = 0 }'; }
st_noid() { md load --user alice; printf 'early\n' >"$SB/bootid.fail"; }
# name | load: rc, text, kldunload? | unload: rc, text, kldunload?
STATES='
none|0|loaded|no|1|no vmm module is loaded|no
loaded|1|still in place|no|0|unloaded vmm|yes
reboot|0|earlier boot|no|0|cleaned up the stale record|no
handunload|0|no longer loaded|no|0|cleaned up the stale record|no
foreign|1|is not the one|no|1|is not the one|no
foreign_reboot|1|loaded already|no|0|was not unloaded|no
nopath|1|does not show where|no|1|does not show where|no
stock|1|loaded already|no|1|no record of an earlier load|no
badrecord|1|incomplete or not root-owned|no|1|incomplete or not root-owned|no
incomplete|1|incomplete or not root-owned|no|1|incomplete or not root-owned|no
dangling|1|incomplete or not root-owned|no|1|incomplete or not root-owned|no
clockstep|1|still in place|no|0|unloaded vmm|yes
noid|1|cannot read kern.boot_id|no|1|cannot read kern.boot_id|no
'
check_state_row() { # NAME ACTION RC TEXT KLDUNLOAD
  mod_box
  "st_$1"
  : >"$SB/calls.log"
  rm -f "$SB/unloaded"
  _before=$(sig)
  if [ "$2" = load ]; then md load --user alice; else md unload; fi
  [ "$RC" = "$3" ] || fail_now "state $1, $2: exit code $RC, expected $3" "$(dump)"
  grep -qF -- "$4" "$SB/err" "$SB/out" || fail_now "state $1, $2: no '$4' in the output" "$(dump)"
  if [ "$5" = yes ]; then assert_exists "$SB/unloaded"; else assert_absent "$SB/unloaded"; fi
  if [ "$3" = 1 ]; then
    assert_eq "$(sig)" "$_before" "state $1, $2: a refused run changed something"
  fi
}
t_begin "module: every state of the record and the machine, for load and for unload (table)"
old_ifs=$IFS
IFS='
'
for row in $STATES; do
  IFS=$old_ifs
  [ -n "$row" ] || continue
  oldifs2=$IFS
  IFS='|'
  # shellcheck disable=SC2086
  set -- $row
  IFS=$oldifs2
  check_state_row "$1" load "$2" "$3" "$4"
  check_state_row "$1" unload "$5" "$6" "$7"
  IFS='
'
done
IFS=$old_ifs
t_end

t_begin "module: a vmm module from another path, loaded in this boot, is never unloaded by unload"
mod_box
md load --user alice
printf '/boot/kernel/vmm.ko\n' >"$SB/loaded/vmm"
: >"$SB/calls.log"
md unload
assert_rc 1
assert_err_has "is not the one"
assert_log_lacks "kldunload"
assert_exists "$SB/loaded/vmm"
assert_exists "$SB/root/opt/hs-dhyve/module.state"
t_end

# ---- a failure, a signal or a SIGKILL at every step -----
# A shell started in the background ignores SIGINT and cannot trap it. The INT rows run only where it can.
SIGNAL_MODES='fail kill TERM HUP'
int_probe=$("$TEST_SH" -c 'trap "echo yes" INT; kill -INT $$' 2>/dev/null)
if [ "$int_probe" = yes ]; then
  SIGNAL_MODES="$SIGNAL_MODES INT"
else
  printf 'note: SIGINT is ignored in this session, so the INT rows were skipped\n'
fi

inject() { printf '%s\n' "$2" >"$SB/failat"; printf '%s\n' "$1" >"$SB/failmode"; rm -f "$SB/cnt"; }
clear_inject() { rm -f "$SB/failat" "$SB/failmode" "$SB/cnt" "$SB/sticky" "$SB/failing"; }
bdir_setup() { # present or absent
  if [ "$1" = present ]; then mkdir -p "$BDIR"; map_set "$BDIR" 0 root wheel 755; fi
}
all_back() { # VARIANT LABEL: what a finished unload or roll-back leaves
  assert_absent "$SB/loaded/vmm"
  assert_absent "$SB/root/opt/hs-dhyve/module.state"
  assert_absent "$SB/root/opt/hs-dhyve/module.state.new"
  if [ "$1" = present ]; then
    assert_eq "$(last_of "$BDIR" 3)" root "$2: bhyve dir owner"
    assert_eq "$(last_of "$BDIR" 5)" 755 "$2: bhyve dir mode"
  else
    assert_absent "$BDIR"
  fi
  assert_absent "$CTL"
}
t_begin "module load: a failure, a signal or a SIGKILL at every step ends with everything back, or with a record the next run repairs"
for mode in $SIGNAL_MODES; do
  variants=present
  [ "$mode" != fail ] || variants='present absent'
  for variant in $variants; do
    n=1
    more=1
    while [ "$more" = 1 ] && [ $n -le 15 ]; do
      mod_box
      bdir_setup "$variant"
      : >"$SB/calls.log"
      inject "$mode" "$n"
      md load --user alice
      clear_inject
      label="$mode/$variant step $n"
      if [ "$RC" = 0 ]; then
        more=0
      else
        # "Nothing was changed" is only ever said when nothing was.
        if grep -qE '^(kldload|chown|chmod|install)' "$SB/calls.log"; then
          assert_err_lacks "Nothing was changed"
        fi
        if [ "$mode" = kill ]; then
          assert_rc 137
          md load --user alice
          if [ "$RC" = 0 ]; then
            assert_exists "$SB/loaded/vmm"
            md unload
            assert_rc 0
          else
            assert_rc 1
            assert_err_has "interrupted"
            md unload
            assert_rc 0
          fi
        else
          case $mode in fail) assert_rc 1 ;; *) assert_rc 130 ;; esac
          assert_err_has "rolling back"
        fi
        all_back "$variant" "$label"
        md load --user alice
        assert_rc 0
        assert_exists "$SB/loaded/vmm"
      fi
      n=$((n + 1))
    done
    [ $n -ge 8 ] || fail_now "$mode/$variant: only $n steps were exercised"
  done
done
t_end

t_begin "module unload: a failure, a signal or a SIGKILL at every step; the next unload finishes the job"
for mode in $SIGNAL_MODES; do
  variants=present
  [ "$mode" != fail ] || variants='present absent'
  for variant in $variants; do
    n=1
    more=1
    while [ "$more" = 1 ] && [ $n -le 15 ]; do
      mod_box
      bdir_setup "$variant"
      md load --user alice
      assert_rc 0
      inject "$mode" "$n"
      md unload
      clear_inject
      label="unload $mode/$variant step $n"
      if [ "$RC" = 0 ]; then
        more=0
      else
        case $mode in fail) assert_rc 1 ;; kill) assert_rc 137 ;; *) assert_rc 130 ;; esac
        md unload
        assert_rc 0
      fi
      all_back "$variant" "$label"
      n=$((n + 1))
    done
    [ $n -ge 4 ] || fail_now "unload $mode/$variant: only $n steps were exercised"
  done
done
t_end

t_begin "module load: a record is on disk before kldload runs, and a kill right after kldload leaves a loaded module with a record"
mod_box
inject kill 3
md load --user alice
clear_inject
assert_rc 137
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "phase loading"
assert_absent "$SB/loaded/vmm"
mod_box
inject kill 4
md load --user alice
clear_inject
assert_rc 137
assert_exists "$SB/loaded/vmm"
assert_file_has "$SB/root/opt/hs-dhyve/module.state" "phase loading"
md load --user alice
assert_rc 1
assert_err_has "interrupted"
assert_err_lacks "Nothing was changed.Nothing"
md unload
assert_rc 0
assert_absent "$SB/loaded/vmm"
t_end

t_begin "module load: when a roll-back step fails the module is still unloaded, the record is kept, and the next run repairs it"
n=1
more=1
while [ "$more" = 1 ] && [ $n -le 15 ]; do
  mod_box
  mkdir -p "$BDIR"
  map_set "$BDIR" 0 root wheel 755
  : >"$SB/sticky"
  inject fail "$n"
  md load --user alice
  if [ "$RC" = 0 ]; then
    more=0
  elif [ -f "$SB/failing" ]; then
    # a chown or chmod failed at step n and kept failing through the roll-back
    assert_rc 1
    assert_err_has "rolling back"
    if [ ! -f "$SB/loaded/vmm" ]; then
      :
    fi
    if [ -f "$SB/root/opt/hs-dhyve/module.state" ]; then
      assert_err_has "is kept"
      assert_exists "$SB/unloaded"
      assert_absent "$SB/loaded/vmm"
      clear_inject
      md unload
      assert_rc 0
      assert_out_has "cleaned up the stale record"
    fi
    all_back present "sticky step $n"
  fi
  clear_inject
  n=$((n + 1))
done
t_end

# ---- the paths: owner and mode both have to be right -------------------------------------------------------------------
t_begin "module unload: /dev/vmmctl and /var/run/bhyve are accepted only with an owner and a mode the load could have left"
mod_box
md load --user alice
# CTL after load: alice, 600. Recorded: root, 660. Any mix of the two is a half-finished restore; anything else is not.
for combo in "alice 600:0" "root 660:0" "alice 660:0" "root 600:0" "alice 666:1" "alice 644:1" "alice 000:1" "root 666:1" "bob 600:1" "bob 660:1"; do
  spec=${combo%:*}
  want=${combo##*:}
  owner=${spec% *}
  mode=${spec#* }
  mod_box
  md load --user alice
  map_set "$CTL" 1001 "$owner" wheel "$mode"
  before=$(sig)
  md unload
  if [ "$want" = 0 ]; then
    [ "$RC" = 0 ] || fail_now "vmmctl $spec: refused" "$(dump)"
  else
    assert_rc 1
    assert_err_has "/dev/vmmctl is not as the load left it"
    assert_eq "$(sig)" "$before" "vmmctl $spec: refused but changed something"
  fi
done
for combo in "alice 700:0" "root 755:0" "alice 755:0" "root 700:0" "alice 777:1" "alice 750:1" "root 777:1" "bob 700:1" "bob 755:1"; do
  spec=${combo%:*}
  want=${combo##*:}
  owner=${spec% *}
  mode=${spec#* }
  mod_box
  mkdir -p "$BDIR"
  map_set "$BDIR" 0 root wheel 755
  md load --user alice
  map_set "$BDIR" 1001 "$owner" wheel "$mode"
  md unload
  if [ "$want" = 0 ]; then
    [ "$RC" = 0 ] || fail_now "bhyve dir $spec: refused" "$(dump)"
  else
    assert_rc 1
    assert_err_has "/var/run/bhyve is not as the load left it"
  fi
done
t_end

t_begin "module load: a refusal after a stale record was cleaned up does not claim that nothing was changed"
mod_box
mkdir -p "$BDIR"
map_set "$BDIR" 0 root wheel 755
md load --user alice
rm -f "$SB/loaded/vmm" "$CTL"
set_boot_id 2
: >"$SB/chownnoop"
md load --user alice
assert_rc 1
assert_err_has "The stale record was cleaned up first"
assert_err_lacks "Nothing was changed"
assert_absent "$SB/root/opt/hs-dhyve/module.state"
rm -f "$SB/chownnoop"
t_end

# ==== 7c. module: a stock vmm loaded just before ours, kldunload failing, wording, split locks =======================
t_begin "module load: when the stock vmm appears just before our kldload fails, the roll-back leaves it loaded"
mod_box
mkdir -p "$BDIR"
map_set "$BDIR" 0 root wheel 755
printf 'stock-fail\n' >"$SB/kldmode"
: >"$SB/calls.log"
md load --user alice
assert_rc 1
assert_err_has "rolling back"
assert_err_has "not ours"
assert_log_lacks "kldunload"
assert_exists "$SB/loaded/vmm"
assert_eq "$(cat "$SB/loaded/vmm")" "/boot/kernel/vmm.ko" "the stock module is still the one loaded"
assert_absent "$SB/root/opt/hs-dhyve/module.state"
assert_eq "$(last_of "$BDIR" 3)" root "bhyve dir owner"
t_end

t_begin "module load: when our kldload fails but our module is the one loaded, the roll-back unloads it"
mod_box
printf 'ours-fail\n' >"$SB/kldmode"
md load --user alice
assert_rc 1
assert_exists "$SB/unloaded"
assert_absent "$SB/loaded/vmm"
assert_absent "$SB/root/opt/hs-dhyve/module.state"
t_end

t_begin "module load: when the roll-back's kldunload fails, the record is kept, and the next unload finishes the job"
n=1
more=1
tried=0
while [ "$more" = 1 ] && [ $n -le 15 ]; do
  mod_box
  mkdir -p "$BDIR"
  map_set "$BDIR" 0 root wheel 755
  : >"$SB/kldunload.fail"
  inject fail "$n"
  md load --user alice
  clear_inject
  if [ "$RC" = 0 ]; then
    more=0
  elif [ -f "$SB/loaded/vmm" ]; then
    tried=$((tried + 1))
    assert_err_has "kldunload failed"
    assert_err_has "is kept"
    assert_exists "$SB/root/opt/hs-dhyve/module.state"
    rm -f "$SB/kldunload.fail"
    md unload
    assert_rc 0
    all_back present "kldunload failure after step $n"
  fi
  n=$((n + 1))
done
[ "$tried" -ge 3 ] || fail_now "only $tried steps with the module loaded were exercised"
t_end

t_begin "module load: when kldstat -v cannot show the path, a roll-back still unloads the module our kldload loaded"
n=1
more=1
tried=0
while [ "$more" = 1 ] && [ $n -le 15 ]; do
  mod_box
  : >"$SB/kldstat.nopath"
  : >"$SB/calls.log"
  inject fail "$n"
  md load --user alice
  clear_inject
  if [ "$RC" = 0 ]; then
    more=0
  elif grep -q '^kldload' "$SB/calls.log"; then
    tried=$((tried + 1))
    assert_absent "$SB/loaded/vmm"
    assert_absent "$SB/root/opt/hs-dhyve/module.state"
  fi
  n=$((n + 1))
done
[ "$tried" -ge 3 ] || fail_now "only $tried steps after kldload were exercised"
t_end

t_begin "module: a stale record whose paths are not as recorded or as the load left them is refused, with nothing changed"
mod_box
mkdir -p "$BDIR"
map_set "$BDIR" 0 root wheel 755
md load --user alice
reboot_box
mkdir -p "$BDIR"
map_set "$BDIR" 1001 bob wheel 700
before=$(sig)
md load --user alice
assert_rc 1
assert_err_has "neither as"
assert_err_has "Nothing was changed"
assert_eq "$(sig)" "$before" "load changed something"
md unload
assert_rc 1
assert_err_has "neither as"
assert_eq "$(sig)" "$before" "unload changed something"
assert_exists "$SB/root/opt/hs-dhyve/module.state"
mod_box
md load --user alice
reboot_box
: >"$CTL"
map_set "$CTL" 1001 bob wheel 600
before=$(sig)
md unload
assert_rc 1
assert_err_has "neither as"
assert_eq "$(sig)" "$before" "ctl: unload changed something"
t_end

t_begin "module load: the mode that was found is reported as found, and 'expected' is the mode it should have been"
mod_box
RUN_EXTRA=SB_VMMCTL_MODE=666
md load --user alice
RUN_EXTRA=
assert_rc 1
assert_err_has "(now 'root wheel 666', expected 'root wheel 660')"
t_end

t_begin "module load: hw.splitlock_force must be 0 when it exists; the command that sets it is given; nothing is set"
mod_box
sysctl_set hw.splitlock_force 0
md load --user alice
assert_rc 0
mod_box
sysctl_set hw.splitlock_force 1
: >"$SB/calls.log"
md load --user alice
assert_rc 1
assert_err_has "hw.splitlock_force is '1', it must be 0"
assert_err_has "a guest's behaviour would depend on the processor"
assert_err_has "sysctl hw.splitlock_force=0"
assert_err_has "Nothing was changed"
nothing_called
assert_no_forbidden
mod_box
md load --user alice
assert_rc 0
t_end

t_begin "module load: without hw.splitlock_force it is refused and nothing is loaded"
mod_box
rm -f "$SB/sysctl/hw.splitlock_force"
: >"$SB/calls.log"
md load --user alice
assert_rc 1
assert_err_has "hw.splitlock_force cannot be read"
assert_log_lacks "kldload"
t_end
