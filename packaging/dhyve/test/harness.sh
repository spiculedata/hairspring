# shellcheck shell=sh
# shellcheck disable=SC2016 # the fake commands are written as single-quoted scripts on purpose
# Helpers for test-dhyve.sh: a sandbox with fake commands on PATH and a temporary root, plus assertions. Sourced.
# Every script under test runs with a PATH that holds only the fakes and a short list of real tools, and with
# DHYVE_ROOT pointing into the sandbox. Nothing here touches the real machine.

PASS=0
FAIL=0
CUR=''
REAL_TOOLS="sh awk sed grep cut tr sort head tail wc mkdir rm cp mv ln chmod ls dirname basename mktemp date touch find cmp od cat rmdir mkfifo sleep kill
git patch diff stat shasum sha256sum tee env readlink cksum expr uniq printf true false"

link_real_tools() {
  mkdir -p "$TMP/real"
  for tool in $REAL_TOOLS; do
    path=$(command -v "$tool" 2>/dev/null || true)
    case $path in /*) ln -sf "$path" "$TMP/real/$tool" ;; esac
  done
}

fail_now() {
  FAIL=$((FAIL + 1))
  printf 'FAIL %s: %s\n' "$CUR" "$1"
  [ -z "${2:-}" ] || printf '%s\n' "$2" | sed 's/^/    | /'
  TEST_FAILED=1
  # FAIL_FAST=1 stops at the first failure (used when checking that a deliberately broken script is caught)
  [ -z "${FAIL_FAST:-}" ] || exit 1
}
t_begin() {
  CUR=$1
  TEST_FAILED=0
  SB="$TMP/$(printf '%s' "$1" | tr -c 'A-Za-z0-9' '_')"
  rm -rf "$SB"
  mkdir -p "$SB/bin" "$SB/root" "$SB/tmp" "$SB/home" "$SB/sysctl" "$SB/loaded"
  : >"$SB/calls.log"
  : >"$SB/forbidden.log"
}
t_end() {
  if [ "$TEST_FAILED" = 0 ]; then PASS=$((PASS + 1)); fi
}

dump() { printf 'stdout:\n%s\nstderr:\n%s\n' "$(cat "$SB/out")" "$(cat "$SB/err")"; }
assert_rc() { [ "$RC" = "$1" ] || fail_now "exit code $RC, expected $1" "$(dump)"; }
assert_out_has() { grep -qF -- "$1" "$SB/out" || fail_now "stdout lacks: $1" "$(dump)"; }
assert_out_lacks() { ! grep -qF -- "$1" "$SB/out" || fail_now "stdout has: $1" "$(dump)"; }
assert_err_has() { grep -qF -- "$1" "$SB/err" || fail_now "stderr lacks: $1" "$(dump)"; }
assert_err_lacks() { ! grep -qF -- "$1" "$SB/err" || fail_now "stderr has: $1" "$(dump)"; }
assert_log_has() { grep -qF -- "$1" "$SB/calls.log" || fail_now "no call matching: $1" "$(cat "$SB/calls.log")"; }
assert_log_lacks() { ! grep -qF -- "$1" "$SB/calls.log" || fail_now "unexpected call: $1" "$(cat "$SB/calls.log")"; }
assert_no_forbidden() { [ ! -s "$SB/forbidden.log" ] || fail_now "a forbidden command was called" "$(cat "$SB/forbidden.log")"; }
assert_exists() { [ -e "$1" ] || fail_now "missing: $1"; }
assert_absent() { [ ! -e "$1" ] || fail_now "should not exist: $1"; }
assert_eq() { [ "$1" = "$2" ] || fail_now "${3:-values differ}: '$1' vs '$2'"; }
assert_file_has() { grep -qF -- "$2" "$1" || fail_now "$1 lacks: $2" "$(cat "$1" 2>/dev/null)"; }
assert_file_lacks() { ! grep -qF -- "$2" "$1" || fail_now "$1 has: $2"; }

sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
# A fingerprint of every file and directory name and content under a path.
# The .git directory is left out: git status refreshes its index.
snapshot() { (cd "$1" && find . -name .git -prune -o -print | LC_ALL=C sort && find . -name .git -prune -o -type f -exec shasum -a 256 {} + | LC_ALL=C sort) | cksum; }

# run SCRIPT ARGS...: runs a script of the package under the sandbox. Sets RC; output in $SB/out and $SB/err.
# Standard input is $SB/stdin when it exists, else empty.
run() {
  _s=$1
  shift
  [ -f "$SB/stdin" ] || : >"$SB/stdin"
  mkdir -p "$SB/root" && : >"$SB/root/.dhyve-test-root"
  RC=0
  # shellcheck disable=SC2086 # RUN_EXTRA is a list of NAME=value words
  { (
    cd "$SB" || exit 99
    exec env -i PATH="$SB/bin:$TMP/real" HOME="$SB/home" TMPDIR="$SB/tmp" DHYVE_ROOT="$SB/root" SB="$SB" \
      SB_CALLS="$SB/calls.log" SB_FORBIDDEN="$SB/forbidden.log" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
      LC_ALL=C ${RUN_EXTRA:-} "$TEST_SH" "$PKG/$_s" "$@"
  ) <"$SB/stdin" >"$SB/out" 2>"$SB/err" || RC=$?; } 2>/dev/null
}

# fake NAME BODY [DIR]: an executable that logs its call line, then runs BODY.
fake() {
  _d=${3:-$SB/bin}
  mkdir -p "$_d"
  cat >"$_d/$1" <<EOF
#!/bin/sh
printf '%s' '$1' >>"\$SB_CALLS"
for _a in "\$@"; do printf ' %s' "\$_a" >>"\$SB_CALLS"; done
printf '\n' >>"\$SB_CALLS"
$2
EOF
  chmod +x "$_d/$1"
}
# A command that must never run: it is logged to the forbidden file and fails.
tripwire() {
  cat >"$SB/bin/$1" <<EOF
#!/bin/sh
echo "$1 \$*" >>"\$SB_FORBIDDEN"
exit 9
EOF
  chmod +x "$SB/bin/$1"
}

# ---- a FreeBSD 15.2 Intel machine in the sandbox ------------------------------------------------------------------
sysctl_set() { printf '%s\n' "$2" >"$SB/sysctl/$1"; }

freebsd_box() {
  rm -rf "$SB/root" "$SB/loaded" "$SB/sysctl"
  mkdir -p "$SB/loaded" "$SB/sysctl" "$SB/root"
  : >"$SB/root/.dhyve-test-root"
  # The OS, the architecture and the version are read from files so that a test can change them.
  printf 'FreeBSD\n' >"$SB/os"
  printf 'amd64\n' >"$SB/arch"
  printf '15.2-RELEASE-p1\n' >"$SB/fbsd"
  fake uname 'case "$1" in -s) cat "$SB/os" ;; -m) cat "$SB/arch" ;; *) cat "$SB/os" ;; esac'
  cp "$SB/fbsd" "$SB/fbsd_k"
  fake freebsd-version 'case "$1" in -kru) cat "$SB/fbsd_k"; cat "$SB/fbsd"; cat "$SB/fbsd" ;; -k) cat "$SB/fbsd_k" ;; *) cat "$SB/fbsd" ;; esac'
  # Like the real one, kern.boot_id is 16 raw bytes: -n prints nothing for it and only -b writes the bytes. Bytes come from
  # $SB/bootid.raw; $SB/bootid.fail makes -b exit 1 (after writing the bytes when it holds "late", else before).
  fake sysctl 'case "$1" in -w | *=*) echo "sysctl $*" >>"$SB_FORBIDDEN"; exit 9 ;; esac
if [ "$1" = -b ]; then
  [ "$2" = kern.boot_id ] && [ -f "$SB/bootid.raw" ] || exit 1
  if [ -f "$SB/bootid.fail" ]; then
    [ "$(cat "$SB/bootid.fail")" = late ] && cat "$SB/bootid.raw"
    exit 1
  fi
  cat "$SB/bootid.raw"
  exit 0
fi
[ "$1" = -n ] && n=$2 || n=$1
[ "$n" != kern.boot_id ] || exit 0
[ -f "$SB/sysctl/$n" ] || exit 1
cat "$SB/sysctl/$n"'
  set_boot_id 1
  sysctl_set hw.apic.x2apic_mode 1
  sysctl_set hw.splitlock_force 0
  sysctl_set kern.boottime '{ sec = 1000, usec = 0 }'
  sysctl_set hw.ncpu 8
  sysctl_set hw.model 'Intel Xeon @ 2.80GHz'
  sysctl_set kern.version 'FreeBSD 15.2-RELEASE-p1 GENERIC'
  printf '1000\n' >"$SB/uid"
  fake id 'case "$1" in -u) if [ -n "$2" ]; then [ "$2" = root ] && echo 0 || echo 1001; else cat "$SB/uid"; fi ;;
  nobody-such) exit 1 ;; *) echo "uid=1001($1)" ;; esac'
  printf '99999999\n' >"$SB/df.kib"
  fake df 'echo "Filesystem 1024-blocks Used Available Capacity Mounted on"; echo "/dev/x 1 1 $(cat "$SB/df.kib") 1% /"'
  for c in reboot shutdown halt efibootmgr nvram; do tripwire "$c"; done
  fake sync 'exit 0'
  mkdir -p "$SB/root/var/run" "$SB/root/boot" "$SB/root/usr/local/bin" "$SB/root/usr/local/etc" "$SB/root/usr/bin" "$SB/root/sbin"
  cat >"$SB/root/var/run/dmesg.boot" <<'EOF'
  Origin="GenuineIntel"  Id=0x306e4  Family=0x6  Model=0x3e  Stepping=4
  VT-x: PAT,HLT,MTF,PAUSE,EPT,UG,VPID,VID,PostIntr
EOF
  printf '# loader\n' >"$SB/root/boot/loader.conf"
  printf '#includedir /usr/local/etc/sudoers.d\n' >"$SB/root/usr/local/etc/sudoers"
  fake sudo 'case "$1" in -V) echo "Sudo version ${SB_SUDO_VERSION:-1.9.17p2}" ;; *) exec "$@" ;; esac' "$SB/root/usr/local/bin"
  fake env 'exit 0' "$SB/root/usr/bin"
  fake cpuset 'exit 0' "$SB/root/usr/bin"
  # What kldstat -v prints: "Id Refs Address Size Name (path)", then the modules. A module loaded by a test with no path
  # in its file is the stock one from /boot/kernel.
  fake kldstat 'case "$1" in
  -q) [ -f "$SB/loaded/$3" ] ;;
  -n) [ -f "$SB/loaded/$2" ] && echo " 5    1 0xffffffff82000000    a000 $2.ko" ;;
  -v) [ "$2" = -n ] && [ -f "$SB/loaded/$3" ] || exit 1
      p=$(cat "$SB/loaded/$3"); [ -n "$p" ] || p=/boot/kernel/$3.ko
      [ ! -f "$SB/kldstat.nopath" ] || exit 0
      echo "Id Refs Address                Size Name"
      echo " 5    1 0xffffffff82000000     a000 $3.ko ($p)"
      printf "\tContains modules:\n\t\t Id Name\n\t\t 12 %s\n" "$3" ;;
esac' "$SB/root/sbin"
  fake kldload 'n=$(basename "$1" .ko); printf "%s\n" "$1" >"$SB/loaded/$n"' "$SB/root/sbin"
  fake kldunload 'rm -f "$SB/loaded/$1"' "$SB/root/sbin"
}
# set_boot_id N: sixteen raw bytes, the last one N (1 to 255).
set_boot_id() {
  _o=$(printf '%03o' "$1")
  # shellcheck disable=SC1003 # a trailing backslash is wanted: the octal digits follow
  _f='\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\'
  # shellcheck disable=SC2059 # the escapes are the point
  printf "$_f$_o" >"$SB/bootid.raw"
}
set_os() { printf '%s\n' "$1" >"$SB/os"; }
set_arch() { printf '%s\n' "$1" >"$SB/arch"; }
set_fbsd() { printf '%s\n' "$1" >"$SB/fbsd"; cp "$SB/fbsd" "$SB/fbsd_k"; }
set_fbsd_k() { printf '%s\n' "$1" >"$SB/fbsd_k"; }

# ---- ownership fakes -----------------------------------------------------------------------------------------------
# stat.map holds "path<TAB>uid<TAB>user<TAB>group<TAB>mode" lines; the last line for a path wins. A path that exists and is
# not in the map is root:wheel 755. install, chown and chmod update the map instead of changing real owners.
# A fake that fails on its Nth call among all counting fakes, when $SB/failat holds N (for testing a failure at every step).
# What the Nth call does is in $SB/failmode: nothing (fail), "kill" (SIGKILL the calling script, before the command does
# anything), or HUP, INT or TERM (signal the script, and the command still runs).
COUNTSNIP='if [ -f "$SB/failat" ]; then c=$(cat "$SB/cnt" 2>/dev/null || echo 0); c=$((c + 1)); echo "$c" >"$SB/cnt"
  if [ "$c" = "$(cat "$SB/failat")" ]; then
    m=$(cat "$SB/failmode" 2>/dev/null || true)
    case $m in
      kill) kill -9 "$PPID"; exit 137 ;;
      HUP | INT | TERM) kill -"$m" "$PPID" ;;
      *) [ ! -f "$SB/sticky" ] || : >"$SB/failing"; exit 1 ;;
    esac
  fi
fi'
owner_fakes() {
  : >"$SB/stat.map"
  fake stat 'p=$3
l=$(grep -F -- "$p	" "$SB/stat.map" | tail -n 1)
if [ -z "$l" ]; then [ -e "$p" ] || exit 1; uid=0; user=root; group=wheel; mode=755; else
  uid=$(echo "$l" | cut -f2); user=$(echo "$l" | cut -f3); group=$(echo "$l" | cut -f4); mode=$(echo "$l" | cut -f5); fi
case "$2" in "%u %Lp") echo "$uid $mode" ;; "%Su %Lp") echo "$user $mode" ;; "%Su %Sg %Lp") echo "$user $group $mode" ;; *) exit 1 ;; esac'
  fake install "$COUNTSNIP"'
[ -n "${SB_INSTALL_HOOK:-}" ] && . "$SB_INSTALL_HOOK"
d=0; owner=root; group=wheel; mode=755; n=$#
while [ "$n" -gt 0 ]; do a=$1; shift; n=$((n - 1))
  case "$a" in -d) d=1 ;; -S) ;; -o) owner=$1; shift; n=$((n - 1)) ;; -g) group=$1; shift; n=$((n - 1)) ;; -m) mode=$1; shift; n=$((n - 1)) ;; *) set -- "$@" "$a" ;; esac
done
uid=0; [ "$owner" = root ] || uid=1001
mode=$(echo "$mode" | sed "s/^0*//")
if [ "$d" = 1 ]; then mkdir -p "$1"; dst=$1; else cp "$1" "$2"; dst=$2; fi
printf "%s\t%s\t%s\t%s\t%s\n" "$dst" "$uid" "$owner" "$group" "$mode" >>"$SB/stat.map"'
  fake chown "$COUNTSNIP"'
[ ! -f "$SB/failing" ] || exit 1
[ ! -f "$SB/chownnoop" ] || exit 0
o=${1%%:*}; g=wheel; case "$1" in *:*) g=${1#*:} ;; esac
p=$2; l=$(grep -F -- "$p	" "$SB/stat.map" | tail -n 1); m=755; [ -z "$l" ] || { m=$(echo "$l" | cut -f5); [ "$g" != wheel ] || g=$(echo "$l" | cut -f4); }
uid=0; [ "$o" = root ] || uid=1001
printf "%s\t%s\t%s\t%s\t%s\n" "$p" "$uid" "$o" "$g" "$m" >>"$SB/stat.map"'
  fake chmod "$COUNTSNIP"'
[ ! -f "$SB/failing" ] || exit 1
m=$(echo "$1" | sed "s/^0*//"); p=$2; l=$(grep -F -- "$p	" "$SB/stat.map" | tail -n 1)
if [ -z "$l" ]; then l="$p	0	root	wheel	755"; fi
printf "%s\t%s\t%s\t%s\t%s\n" "$p" "$(echo "$l" | cut -f2)" "$(echo "$l" | cut -f3)" "$(echo "$l" | cut -f4)" "$m" >>"$SB/stat.map"'
}
# map_set PATH UID USER GROUP MODE
map_set() { printf '%s\t%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" "$5" >>"$SB/stat.map"; }

# ---- a machine ready for dhyve-host-setup.sh and its undo ----------------------------------------------------------------
setup_box() {
  freebsd_box
  owner_fakes
  printf '0\n' >"$SB/uid"
  mkdir -p "$SB/bo/bin" "$SB/bo/lib"
  printf 'bhyve-bytes\n' >"$SB/bo/bin/bhyve"
  printf 'bhyvectl-bytes\n' >"$SB/bo/bin/bhyvectl"
  printf 'module-bytes\n' >"$SB/bo/bin/vmm.ko"
  printf 'lib-bytes\n' >"$SB/bo/lib/libvmmapi.so.7"
  printf 'uvmem-bytes\n' >"$SB/bo/lib/libuvmem.so.1"
  {
    printf 'compiler test\n'
    printf 'sha256 %s bhyve\nsha256 %s bhyvectl\nsha256 %s libvmmapi.so.7\nsha256 %s libuvmem.so.1\nsha256 %s vmm.ko\n' \
      "$(sha "$SB/bo/bin/bhyve")" "$(sha "$SB/bo/bin/bhyvectl")" "$(sha "$SB/bo/lib/libvmmapi.so.7")" "$(sha "$SB/bo/lib/libuvmem.so.1")" "$(sha "$SB/bo/bin/vmm.ko")"
  } >"$SB/bo/build.manifest"
  PFX=/opt/hs-dhyve
  # shellcheck disable=SC2034 # used by the tests that source this file
  INST=$SB/root$PFX
}
hs() { run dhyve-host-setup.sh --user alice --from "$SB/bo" "$@"; }
answers() { printf '%s\n' "$1" >"$SB/stdin"; }
mutations() { grep -E '^(install|cp|mv|chown|chmod|reboot|shutdown)' "$SB/calls.log" || true; }
# shellcheck disable=SC2034 # used by the tests that source this file
ALLYES='y
y
y
y'
