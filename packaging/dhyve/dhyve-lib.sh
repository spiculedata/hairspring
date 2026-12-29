# shellcheck shell=sh
# Shared helpers for the dhyve install scripts. Sourced, never run. POSIX sh only.
#
# DHYVE_ROOT (empty on a real machine) is a prefix for every file and fixed program path the scripts read or write, so
# the tests can run them against a temporary root. Paths that are written into sudoers or the settings file are always
# the logical ones, without the prefix.

DHYVE_ROOT=${DHYVE_ROOT:-}

# Exit codes: 0 done, 1 a check failed or a step was refused, 2 bad command line, 3 dhyve-host-setup.sh finished its steps
# but x2APIC is not active yet (add the line, reboot, run it again), 4 this machine is not one the scripts are for,
# 130 stopped by a signal.
DH_RC_FAIL=1
DH_RC_USAGE=2
# shellcheck disable=SC2034 # used by dhyve-host-setup.sh
DH_RC_X2APIC=3
DH_RC_PLATFORM=4

dh_err() { printf '%s: %s\n' "${DH_NAME:-dhyve}" "$*" >&2; }
dh_die() { dh_err "$*"; exit "$DH_RC_FAIL"; }
dh_usage() { dh_err "$*"; exit "$DH_RC_USAGE"; }
dh_say() { printf '%s\n' "$*"; }

# DHYVE_ROOT redirects every file the scripts touch into a test sandbox. A sandbox says so with a marker file. Without
# it the variable is refused, so it cannot be used to point a root run at a directory someone else controls.
if [ -n "$DHYVE_ROOT" ]; then
  if [ ! -e "$DHYVE_ROOT/.dhyve-test-root" ]; then
    dh_err "DHYVE_ROOT is for the tests only and $DHYVE_ROOT is not a test sandbox"
    exit 1
  fi
  # Anyone who controls a directory can put a marker in it, so root never honours the variable at all.
  if [ "$(/usr/bin/id -u 2>/dev/null)" = 0 ]; then
    dh_err "DHYVE_ROOT cannot be used as root; it is for the tests only"
    exit 1
  fi
fi

# For the scripts that run as root: a fixed PATH and no inherited shell start-up files, so nothing the caller set can
# change which programs run. A test sandbox keeps its own PATH.
dh_harden() {
  [ -z "$DHYVE_ROOT" ] || return 0
  PATH=/sbin:/bin:/usr/sbin:/usr/bin:/usr/local/sbin:/usr/local/bin
  export PATH
  TMPDIR=/tmp
  export TMPDIR
  unset CDPATH ENV BASH_ENV LD_LIBRARY_PATH LD_PRELOAD
  IFS=' 	
'
  umask 022
}

# The real path of a logical path.
dh_real() { printf '%s%s\n' "$DHYVE_ROOT" "$1"; }

dh_sha256() {
  if command -v sha256 >/dev/null 2>&1; then
    sha256 -q "$1"
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

# ---- pin file ----------------------------------------------------------------------------------------------------
dh_pin_srchash() { awk '$1 == "SRC_TXZ_SHA256" { print $2; exit }' "$1"; }
dh_pin_patch() { awk -v n="$2" '$1 == "PATCH" && $2 == n { print $3; exit }' "$1"; }
dh_pin_base() { awk '$1 == "BASE" { print $2 " " $3 }' "$1"; }
dh_pin_after() { awk -v n="$2" '$1 == "AFTER" && $2 == n { print $3 " " $4 }' "$1"; }
dh_pin_built() { awk -v f="$2" '$1 == "BUILT" && $3 == f { print $2; exit }' "$1"; }
# The files the patch adds: pinned after it, with no BASE entry.
dh_pin_new() {
  dh_pin_after "$1" 1 | while read -r _sha _path; do
    dh_pin_base "$1" | awk -v p="$_path" '$2 == p { f = 1 } END { exit !f }' || printf '%s\n' "$_path"
  done
}
# 0 when the value is a SHA-256 (64 lower-case hex digits), 1 for a placeholder or anything else.
dh_is_sha256() {
  case $1 in *[!0-9a-f]*) return 1 ;; esac
  [ "${#1}" = 64 ]
}

# What the scripts do not check, said in their output so that nobody reads more into "ok" than is there.
dh_note_unchecked_archive() { [ -n "$1" ] || dh_say "not checked: the SHA-256 of src.txz (give --src-txz FILE to check it)"; }
dh_note_unchecked_sources() {
  dh_say "not checked: the release files the patch does not change, which the build also compiles (lib/libuvmem, lib/libvmmapi, usr.sbin/bhyve, usr.sbin/bhyvectl, sys/modules/vmm and the kernel sources they use). Their hashes are not pinned: unpack src.txz yourself from an archive whose hash you checked."
}

# dh_check_files PIN KIND N ROOT: compare every file of a pinned state under ROOT. KIND is base or after (with N).
# Prints one line for each difference; returns 1 when there is any.
dh_check_files() {
  _pin=$1 _kind=$2 _n=$3 _root=$4 _bad=0
  if [ "$_kind" = base ]; then _list=$(dh_pin_base "$_pin"); else _list=$(dh_pin_after "$_pin" "$_n"); fi
  [ -n "$_list" ] || { dh_err "the pin file lists no files for $_kind $_n"; return 1; }
  while read -r _sha _path; do
    if [ ! -f "$_root/$_path" ]; then
      printf 'missing: %s\n' "$_path"
      _bad=1
      continue
    fi
    _got=$(dh_sha256 "$_root/$_path")
    if [ "$_got" != "$_sha" ]; then
      printf 'differs: %s (found %s, pinned %s)\n' "$_path" "$_got" "$_sha"
      _bad=1
    fi
  done <<EOF
$_list
EOF
  return "$_bad"
}

# ---- paths -------------------------------------------------------------------------------------------------------
# A path every later step can use: absolute, plain characters only, no dot components, no doubled or trailing slash.
# This is stricter than the backend's own rule (no whitespace, comma, equals sign or '..'), because the same text goes
# into sudoers and into a settings file.
dh_path_plain() {
  case $1 in /*) ;; *) return 1 ;; esac
  [ "$1" = / ] && return 0
  case $1 in *[!A-Za-z0-9_./-]*) return 1 ;; esac
  case $1 in */ | *//* | */./* | */. | */../* | */..) return 1 ;; esac
  return 0
}

# ---- machine -----------------------------------------------------------------------------------------------------
# The one place that names the supported FreeBSD release. Nothing else in these scripts checks or mentions it.
DH_RELEASE=15.2

# Stops with exit 4 and a plain sentence unless this is Intel x86-64 FreeBSD of the release above.
dh_platform_check() {
  _os=$(uname -s 2>/dev/null || true)
  if [ "$_os" != FreeBSD ]; then
    dh_err "this machine runs ${_os:-an unknown system}. These scripts are for FreeBSD $DH_RELEASE on Intel x86-64 only."
    exit "$DH_RC_PLATFORM"
  fi
  _arch=$(uname -m 2>/dev/null || true)
  if [ "$_arch" != amd64 ]; then
    dh_err "this machine is ${_arch:-of an unknown architecture}, not x86-64. These scripts are for Intel x86-64 only."
    exit "$DH_RC_PLATFORM"
  fi
  _ver=$(freebsd-version -r 2>/dev/null || true)
  case $_ver in
    "$DH_RELEASE"-RELEASE | "$DH_RELEASE"-RELEASE-p[0-9]*) ;;
    *)
      dh_err "the running kernel is ${_ver:-of unknown version}. These scripts are for $DH_RELEASE-RELEASE only; other releases are not tried."
      exit "$DH_RC_PLATFORM"
      ;;
  esac
  _inst=$(freebsd-version -k 2>/dev/null || true)
  if [ -n "$_inst" ] && [ "$_inst" != "$_ver" ]; then
    dh_err "warning: the installed kernel ($_inst) differs from the running one ($_ver). Reboot before you build or load anything."
  fi
  _cpu=$(dh_cpu_vendor)
  case $_cpu in
    intel) ;;
    amd)
      dh_err "this CPU is AMD. The backend has not been tried on AMD CPUs, so these scripts do not set it up."
      exit "$DH_RC_PLATFORM"
      ;;
    *)
      dh_err "the CPU vendor could not be read as Intel. These scripts are for Intel CPUs only."
      exit "$DH_RC_PLATFORM"
      ;;
  esac
}

# intel, amd or unknown: from the boot messages first, then hw.model.
dh_cpu_vendor() {
  _boot=$(dh_real /var/run/dmesg.boot)
  _text=''
  [ -r "$_boot" ] && _text=$(grep -m 1 'Origin=' "$_boot" 2>/dev/null || true)
  [ -n "$_text" ] || _text=$(sysctl -n hw.model 2>/dev/null || true)
  case $_text in
    *GenuineIntel* | *Intel*) echo intel ;;
    *AuthenticAMD* | *AMD*) echo amd ;;
    *) echo unknown ;;
  esac
}

# ---- ownership (host-setup and module) ----------------------------------------------------------------------------
# "<uid> <mode>" of a real path, through stat(1) (BSD syntax, which FreeBSD and macOS share).
dh_uid_mode() { stat -f '%u %Lp' "$1" 2>/dev/null; }

# Succeeds when the real path is not a link, is owned by root and cannot be written by its group or by others.
dh_root_owned_strict() {
  [ -e "$1" ] && [ ! -L "$1" ] || return 1
  _um=$(dh_uid_mode "$1") || return 1
  _uid=${_um%% *}
  _mode=${_um##* }
  [ "$_uid" = 0 ] || return 1
  while [ "${#_mode}" -lt 4 ]; do _mode=0$_mode; done
  _g=$(printf '%s' "$_mode" | cut -c3)
  _o=$(printf '%s' "$_mode" | cut -c4)
  [ $((_g & 2)) -eq 0 ] && [ $((_o & 2)) -eq 0 ]
}

# Every existing directory from the logical path up to / must pass dh_root_owned_strict, or a user could swap what is
# below it. Prints the first one that does not and fails.
dh_chain_root_owned() {
  _p=$1
  while :; do
    if [ -e "$(dh_real "$_p")" ] && ! dh_root_owned_strict "$(dh_real "$_p")"; then
      printf '%s\n' "$_p"
      return 1
    fi
    [ "$_p" = / ] && return 0
    _p=$(dirname "$_p")
  done
}

# ---- shared by the scripts that change the machine ------------------------------------------------------------------
dh_run() {
  printf '+ %s\n' "$*"
  "$@" || dh_die "command failed: $*"
}

# The first free numbered backup name beside a file.
dh_backup_name() {
  _n=1
  while [ -e "$1.hairspring-bak.$_n" ]; do _n=$((_n + 1)); done
  printf '%s.hairspring-bak.%s\n' "$1" "$_n"
}

# Asks a yes or no question on standard input; anything but yes, and end of input, is no.
dh_ask() {
  printf '%s [y/N] ' "$1"
  read -r _ans || { printf '\n'; return 1; }
  case $_ans in y | Y | yes | YES) return 0 ;; *) return 1 ;; esac
}

dh_file_size() { wc -c <"$1" | tr -d ' '; }

# kern.boot_id is 16 raw bytes: sysctl -n prints nothing for it, sysctl -b writes the bytes. Prints them as 32 hex digits.
# Fails, printing nothing, unless the command succeeds and gives exactly 16 bytes. (A clock step changes kern.boottime;
# this does not change until the next boot.)
dh_boot_id() {
  _f=$(mktemp "${TMPDIR:-/tmp}/dhyve-bootid.XXXXXX") || return 1
  sysctl -b kern.boot_id >"$_f" 2>/dev/null
  _rc=$?
  _len=$(wc -c <"$_f" | tr -d ' ')
  if [ "$_rc" -ne 0 ] || [ "$_len" != 16 ]; then
    rm -f "$_f"
    return 1
  fi
  _hex=$(od -An -tx1 <"$_f" | tr -d ' \n')
  rm -f "$_f"
  printf '%s\n' "$_hex"
}

# The logical path the loaded vmm module came from, from kldstat -v (the line reads "... vmm.ko (/path/to/vmm.ko)").
# Fails if no vmm module is loaded or the line cannot be read.
dh_vmm_path() {
  _kl=$(dh_real /sbin/kldstat)
  _line=$("$_kl" -v -n vmm 2>/dev/null | sed -n 's/^[[:space:]]*[0-9][0-9]*[[:space:]][[:space:]]*[0-9][0-9]*[[:space:]][[:space:]]*0x[0-9a-f]*[[:space:]][[:space:]]*[0-9a-f][0-9a-f]*[[:space:]][[:space:]]*vmm\.ko (\(.*\))$/\1/p' | head -n 1)
  [ -n "$_line" ] || return 1
  printf '%s\n' "$_line"
}

# hw.splitlock_force: with split-lock exceptions on, a guest's behaviour would depend on the processor. Prints nothing and
# returns 0 when it is fine; otherwise prints the reason (and the command that fixes it, where there is one) and returns 1.
# The OID is read; it is never set here. These scripts are for the release that has it, so a missing OID is a refusal.
dh_splitlock_problem() {
  _sl=$(sysctl -n hw.splitlock_force 2>/dev/null)
  _src=$?
  if [ "$_src" = 0 ]; then
    [ "$_sl" = 0 ] && return 0
    printf '%s\n' "hw.splitlock_force is '${_sl:-empty}', it must be 0: with split-lock exceptions on, a guest's behaviour would depend on the processor. Set it with: sysctl hw.splitlock_force=0"
    return 1
  fi
  printf '%s\n' "hw.splitlock_force cannot be read. It exists on the release these scripts are for, so something is wrong with this system. Split-lock exceptions would make a guest's behaviour depend on the processor, so it has to be checked and be 0."
  return 1
}
