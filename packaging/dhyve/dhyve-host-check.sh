#!/bin/sh
# Step 3. Reads the machine and says what is missing for the dhyve backend. Read only: it changes nothing, loads
# nothing and starts nothing.
#
#   dhyve-host-check.sh [--state DIR] [--memory MIB] [--loaded]
#
# --state DIR  also check the free space under DIR (2 GiB, as the backend asks of a target without checkpoint_at = "ready").
# --memory MIB with --state: the guest memory a target asks for (`memory_mib`, 256 to 2048). A prepare writes the memory to a
#              file and keeps a checkpoint as big again, the logs may take 272 MiB, and the image built for the run is
#              at most about (MIB - 64) / 2 MiB (the tree limit; the archive is compressed, so it is usually much less, but files that do not
#              compress take about that) and 4 MiB of base, a little more with very many files. So the need is twice the memory plus 272 MiB plus that,
#              and never under 2 GiB.
# --loaded     expect the dhyve module to be loaded already (the check after dhyve-module.sh load).
#
# Prints one PASS, FAIL or NOTE line for each item. Exit 0 when nothing failed, 1 when something did, and 4 when this is
# not a machine these scripts have been tried on: anything but Intel x86-64 FreeBSD of the release named in dhyve-lib.sh.
# (An AMD CPU is "not tried"; it is never called supported or unsupported.)
DH_NAME=dhyve-host-check
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"

MIN_CPUS=4
MIN_FREE_KIB=2097152
LOGS_KIB=278528
state='' memory='' loaded=0
while [ $# -gt 0 ]; do
  case $1 in
    --state) [ $# -ge 2 ] || dh_usage "--state needs a directory"; state=$2; shift 2 ;;
    --memory) [ $# -ge 2 ] || dh_usage "--memory needs a number of MiB"; memory=$2; shift 2 ;;
    --loaded) loaded=1; shift ;;
    *) dh_usage "usage: dhyve-host-check.sh [--state DIR] [--memory MIB] [--loaded]" ;;
  esac
done

case $memory in
  '') ;;
  *[!0-9]* | 0*) dh_usage "--memory wants a whole number of MiB from 256 to 2048" ;;
  *) [ "$memory" -ge 256 ] && [ "$memory" -le 2048 ] || dh_usage "--memory wants a whole number of MiB from 256 to 2048"
     [ -n "$state" ] || dh_usage "--memory is for the free space check: give --state DIR too"
     need=$((memory * 2 * 1024 + LOGS_KIB + (memory - 64) * 512 + 4096))
     [ "$need" -le "$MIN_FREE_KIB" ] || MIN_FREE_KIB=$need ;;
esac

dh_platform_check

fails=0
pass() { printf 'PASS  %-14s %s\n' "$1" "$2"; }
note() { printf 'NOTE  %-14s %s\n' "$1" "$2"; }
fail() { printf 'FAIL  %-14s %s\n' "$1" "$2"; fails=$((fails + 1)); }

pass platform "FreeBSD $(freebsd-version -r), $(uname -m), Intel CPU"

# VT-x with EPT and unrestricted guest, from the boot messages.
boot=$(dh_real /var/run/dmesg.boot)
vtx=''
[ -r "$boot" ] && vtx=$(grep -m 1 'VT-x:' "$boot" 2>/dev/null || true)
if [ -z "$vtx" ]; then
  fail vt-x "no VT-x feature line in /var/run/dmesg.boot. Is VT-x switched on in the firmware? That setting is yours to change; nothing here touches it."
else
  case $vtx in
    *EPT*UG* | *UG*EPT*) pass vt-x "$(printf '%s' "$vtx" | sed 's/^[[:space:]]*//')" ;;
    *) fail vt-x "the VT-x line lacks EPT or UG (unrestricted guest): $vtx" ;;
  esac
fi

# The dhyve module needs the host local APIC in x2APIC mode. Never load it with this at 0.
x2=$(sysctl -n hw.apic.x2apic_mode 2>/dev/null || true)
if [ "$x2" = 1 ]; then
  pass x2apic "hw.apic.x2apic_mode is 1"
else
  fail x2apic "hw.apic.x2apic_mode is '${x2:-unreadable}', it must be 1. dhyve-host-setup.sh tells you the line to add to /boot/loader.conf (it does not edit the file); a reboot applies it, and the setting changes the interrupt controller mode of the whole machine. Do not load the module before then."
fi

if sl=$(dh_splitlock_problem); then
  pass splitlock "hw.splitlock_force is 0, or does not exist on this release"
else
  fail splitlock "$sl"
fi

ncpu=$(sysctl -n hw.ncpu 2>/dev/null || true)
if [ -n "$ncpu" ] && [ "$ncpu" -ge "$MIN_CPUS" ] 2>/dev/null; then
  pass cpus "hw.ncpu is $ncpu (host cores 1 to 3 must exist)"
else
  fail cpus "hw.ncpu is '${ncpu:-unreadable}'; at least $MIN_CPUS logical CPUs are needed for host cores 1 to 3"
fi
ht=$(sysctl -n machdep.hyperthreading_allowed 2>/dev/null || true)
[ "$ht" != 1 ] || note hyperthreads "machdep.hyperthreading_allowed is 1: cores 1 to 3 may share a physical core. Our runs had it at 0; whether that matters is not known."

# Kernel modules.
kldstat=$(dh_real /sbin/kldstat)
if [ ! -x "$kldstat" ]; then
  fail kldstat "/sbin/kldstat not found"
else
  if "$kldstat" -q -n hwpmc 2>/dev/null; then
    fail hwpmc "hwpmc is loaded; the module uses a performance counter that hwpmc owns. A reboot clears it."
  else
    pass hwpmc "not loaded"
  fi
  if "$kldstat" -q -n vmm 2>/dev/null; then
    if [ "$loaded" = 1 ]; then
      pass vmm "loaded: $("$kldstat" -n vmm | tail -n 1 | sed 's/^[[:space:]]*//')"
      ctl=$(dh_real /dev/vmmctl)
      if [ -e "$ctl" ]; then
        note vmmctl "/dev/vmmctl is owned by $(stat -f '%Su:%Sg mode %Lp' "$ctl" 2>/dev/null || echo unknown). Whoever owns it can use the kernel vmm interface."
      else
        note vmmctl "/dev/vmmctl does not exist"
      fi
    else
      fail vmm "a vmm module is loaded already; dhyve-module.sh will not load another over it"
    fi
  elif [ "$loaded" = 1 ]; then
    fail vmm "no vmm module is loaded; run dhyve-module.sh load"
  else
    pass vmm "not loaded (dhyve-module.sh load puts the dhyve one in)"
  fi
fi
loader=$(dh_real /boot/loader.conf)
loader_local=$(dh_real /boot/loader.conf.local)
if cat "$loader" "$loader_local" 2>/dev/null | grep -Eq '^[[:space:]]*(vmm|hwpmc)_load[[:space:]]*=[[:space:]]*"?(YES|yes|1)'; then
  fail loader.conf "loader.conf loads vmm or hwpmc at boot; remove that line. The dhyve module is never loaded at boot."
else
  pass loader.conf "no vmm_load or hwpmc_load line"
fi

# Programs at the fixed paths the backend uses.
for prog in /usr/bin/env /usr/bin/cpuset /sbin/kldstat; do
  if [ -x "$(dh_real "$prog")" ]; then pass program "$prog"; else fail program "$prog is missing"; fi
done

if [ -n "$state" ]; then
  if [ ! -d "$state" ]; then
    fail state "$state is not a directory"
  else
    free=$(df -Pk "$state" 2>/dev/null | awk 'NR == 2 { print $4 }')
    if [ -n "$free" ] && [ "$free" -ge "$MIN_FREE_KIB" ] 2>/dev/null; then
      pass state "$free KiB free under $state"
    else
      fail state "${free:-unknown} KiB free under $state; $MIN_FREE_KIB are needed"
    fi
  fi
else
  note state "free space not checked (give --state DIR)"
fi

if [ "$fails" -gt 0 ]; then
  printf '%s item(s) failed.\n' "$fails"
  exit "$DH_RC_FAIL"
fi
printf 'No item failed. This shows the prerequisites it can read, not that the backend works.\n'
