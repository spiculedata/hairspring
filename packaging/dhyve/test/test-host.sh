# shellcheck shell=sh
# shellcheck disable=SC2016,SC1091,SC2034
# Part of test-dhyve.sh: sourced by it, shares its helpers and counters.
# ==== platform refusals, for every script that touches the machine ===================================================
platform_case() { # label os arch version text [dmesg]
  t_begin "platform: $1"
  freebsd_box
  set_os "$2"
  set_arch "$3"
  set_fbsd "$4"
  [ -z "${6:-}" ] || printf '%s\n' "$6" >"$SB/root/var/run/dmesg.boot"
  mkdir -p "$SB/o"
  for s in dhyve-build.sh dhyve-host-check.sh dhyve-host-setup.sh dhyve-host-remove.sh dhyve-write-env.sh dhyve-module.sh; do
    case $s in
      dhyve-build.sh) run "$s" "$SB/o" "$SB/o2" ;;
      dhyve-host-setup.sh) run "$s" --dry-run --user alice --from "$SB/o" ;;
      dhyve-host-remove.sh) run "$s" --dry-run ;;
      dhyve-write-env.sh) run "$s" --prefix /p --state /s --kernel /k --initrd /i --out "$SB/e" ;;
      dhyve-module.sh) run "$s" load --user alice ;;
      *) run "$s" ;;
    esac
    assert_rc 4
    assert_err_has "$5"
  done
  assert_log_lacks "kldload"
  t_end
}
platform_case "Linux" Linux x86_64 15.2-RELEASE "runs Linux"
platform_case "macOS" Darwin arm64 15.2-RELEASE "runs Darwin"
platform_case "FreeBSD on arm64" FreeBSD arm64 15.2-RELEASE "not x86-64"
platform_case "FreeBSD 14.3" FreeBSD amd64 14.3-RELEASE-p2 "14.3-RELEASE-p2"
platform_case "FreeBSD 15.1" FreeBSD amd64 15.1-RELEASE "15.1-RELEASE"
platform_case "FreeBSD 15.0 (the earlier release)" FreeBSD amd64 15.0-RELEASE "15.0-RELEASE"
platform_case "FreeBSD 15.2-STABLE" FreeBSD amd64 15.2-STABLE "15.2-STABLE"
platform_case "AMD says not tried, not unsupported" FreeBSD amd64 15.2-RELEASE "not been tried on AMD" '  Origin="AuthenticAMD"  Id=0x800f12'
platform_case "an unknown CPU vendor" FreeBSD amd64 15.2-RELEASE "could not be read as Intel" '  Origin="HygonGenuine"  Id=0x1'

t_begin "platform: AMD wording avoids 'unsupported'"
freebsd_box
printf '  Origin="AuthenticAMD"\n' >"$SB/root/var/run/dmesg.boot"
run dhyve-host-check.sh
assert_rc 4
assert_err_lacks "unsupported"
assert_err_has "not been tried on AMD"
t_end

t_begin "platform: an Intel 15.2-RELEASE machine without a patch level is accepted"
freebsd_box
set_fbsd 15.2-RELEASE
run dhyve-host-check.sh
assert_out_has "PASS  platform"
t_end

t_begin "platform: the running kernel (freebsd-version -r) decides, and a differing installed kernel is reported"
freebsd_box
set_fbsd 14.3-RELEASE
set_fbsd_k 15.2-RELEASE
run dhyve-host-check.sh
assert_rc 4
assert_err_has "14.3-RELEASE"
set_fbsd 15.2-RELEASE-p1
set_fbsd_k 15.2-RELEASE-p2
run dhyve-host-check.sh
assert_rc 0
assert_err_has "installed kernel (15.2-RELEASE-p2) differs from the running one (15.2-RELEASE-p1)"
assert_log_has "freebsd-version -r"
t_end

t_begin "environment: DHYVE_ROOT is refused unless the sandbox marker is there, so it cannot redirect root on a real machine"
freebsd_box
RC=0
env -i PATH="$SB/bin:$TMP/real" HOME="$SB/home" TMPDIR="$SB/tmp" DHYVE_ROOT="$SB/nomark" LC_ALL=C \
  "$TEST_SH" "$PKG/dhyve-host-check.sh" >"$SB/out" 2>"$SB/err" </dev/null || RC=$?
assert_rc 1
assert_err_has "DHYVE_ROOT is for the tests only"
t_end

# ==== 3. host-check ==================================================================================================
hc() { run dhyve-host-check.sh "$@"; }

t_begin "host-check: a good machine passes and nothing is changed"
freebsd_box
mkdir "$SB/state"
before=$(snapshot "$SB/root")
hc --state "$SB/state"
assert_rc 0
assert_out_has "PASS  vt-x"
assert_out_has "PASS  x2apic"
assert_out_has "PASS  hwpmc"
assert_out_has "PASS  vmm"
assert_out_has "No item failed"
assert_eq "$(snapshot "$SB/root")" "$before" "the root is untouched"
assert_log_lacks "kldload"
assert_no_forbidden
t_end

t_begin "host-check: --memory is for the free space check, in whole MiB from 256 to 3072"
freebsd_box
mkdir "$SB/state"
hc --memory 2048
assert_rc 2
assert_err_has "give --state DIR too"
hc --state "$SB/state" --memory 99
assert_rc 2
assert_err_has "from 256 to 3072"
hc --state "$SB/state" --memory 3136
assert_rc 2
hc --state "$SB/state" --memory 12x
assert_rc 2
hc --state "$SB/state" --memory 512
assert_rc 0
assert_out_has "PASS  state"
t_end

t_begin "host-check: --memory asks for twice the memory, the logs and the image"
freebsd_box
mkdir "$SB/state"
# 3072 MiB: 2 x 3072 + 272 + 1504 + 4 = 7924 MiB = 8114176 KiB. One KiB short fails; the sum passes.
printf '8114175\n' >"$SB/df.kib"
hc --state "$SB/state" --memory 3072
assert_rc 1
assert_out_has "8114176 are needed"
printf '8114176\n' >"$SB/df.kib"
hc --state "$SB/state" --memory 3072
assert_rc 0
assert_out_has "PASS  state"
printf '99999999\n' >"$SB/df.kib"
t_end

t_begin "host-check: hw.splitlock_force must be 0 and must be readable"
freebsd_box
hc
assert_rc 0
assert_out_has "PASS  splitlock"
sysctl_set hw.splitlock_force 1
hc
assert_rc 1
assert_out_has "FAIL  splitlock"
assert_out_has "sysctl hw.splitlock_force=0"
rm -f "$SB/sysctl/hw.splitlock_force"
hc
assert_rc 1
assert_out_has "FAIL  splitlock"
assert_out_has "cannot be read"
assert_no_forbidden
t_end

t_begin "host-check: reports each failure and exits 1"
freebsd_box
sysctl_set hw.apic.x2apic_mode 0
sysctl_set hw.ncpu 2
: >"$SB/loaded/vmm"
: >"$SB/loaded/hwpmc"
rm "$SB/root/usr/bin/cpuset"
printf '  Origin="GenuineIntel"\n  VT-x: PAT,HLT,MTF,PAUSE\n' >"$SB/root/var/run/dmesg.boot"
printf 'vmm_load="YES"\n' >"$SB/root/boot/loader.conf"
printf '100\n' >"$SB/df.kib"
mkdir "$SB/state"
hc --state "$SB/state"
assert_rc 1
assert_out_has "FAIL  vt-x"
assert_out_has "FAIL  x2apic"
assert_out_has "FAIL  cpus"
assert_out_has "FAIL  vmm"
assert_out_has "FAIL  hwpmc"
assert_out_has "FAIL  loader.conf"
assert_out_has "FAIL  program        /usr/bin/cpuset is missing"
assert_out_has "FAIL  state"
assert_no_forbidden
t_end

t_begin "host-check: sudo is not needed any more"
freebsd_box
rm "$SB/root/usr/local/bin/sudo"
hc
assert_rc 0
assert_out_lacks "sudo"
t_end

t_begin "host-check: --loaded wants the module present and shows who owns /dev/vmmctl"
freebsd_box
hc --loaded
assert_rc 1
assert_out_has "no vmm module is loaded"
: >"$SB/loaded/vmm"
mkdir -p "$SB/root/dev"
: >"$SB/root/dev/vmmctl"
hc --loaded
assert_rc 0
assert_out_has "NOTE  vmmctl"
t_end

# ==== 4. host-setup ==================================================================================================


t_begin "host-setup: --dry-run prints every change and changes nothing"
setup_box
before=$(snapshot "$SB/root")
hs --dry-run
assert_rc 0
assert_out_has "Changes needed:"
assert_out_lacks "hw.apic.x2apic_mode"
assert_out_has "copy the build output to root-owned files under /opt/hs-dhyve"
assert_out_has "create the state directory /var/db/hs-dhyve, owned by alice, mode 0700"
assert_out_lacks "sudoers"
assert_out_has "dry run: nothing was changed"
assert_eq "$(snapshot "$SB/root")" "$before" "the root is untouched"
assert_eq "$(mutations)" "" "no change call"
t_end

t_begin "host-setup: accepts the build record the README has root write from the pin"
setup_box
# The pin of this box's build, then the README's own awk line turns it into the record root writes.
awk '$1 == "sha256" { print "BUILT", $2, $3 }' "$SB/bo/build.manifest" >"$SB/pin"
line=$(grep -F "awk '\$1 == \"BUILT\" { print \"sha256\"" "$PKG/README.md")
[ -n "$line" ] || fail_now "the README has no line that writes the build record from the pin"
line=$(printf '%s' "$line" | sed "s|hairspring/packaging/dhyve/dhyve.pin|$SB/pin|; s|build/build.manifest|$SB/record|")
(eval "$line")
assert_eq "$(grep -c '^sha256 ' "$SB/record")" 5 "five lines"
cp "$SB/record" "$SB/bo/build.manifest"
hs --dry-run
assert_rc 0
assert_out_has "Changes needed:"
t_end

t_begin "host-setup: needs root unless --dry-run"
setup_box
printf '1000\n' >"$SB/uid"
hs
assert_rc 1
assert_err_has "run this as root"
t_end

t_begin "host-setup: asks before each change; 'no', an empty answer and end of input all mean no"
setup_box
before=$(snapshot "$SB/root")
answers "n"
hs
assert_rc 0
assert_out_has "skipped: install"
assert_eq "$(snapshot "$SB/root")" "$before" "the root is untouched after 'n'"
answers ""
hs
assert_out_has "skipped: install"
assert_eq "$(snapshot "$SB/root")" "$before" "the root is untouched after an empty answer"
: >"$SB/stdin"
hs
assert_eq "$(snapshot "$SB/root")" "$before" "the root is untouched at end of input"
t_end

t_begin "host-setup: a full run makes every change, never touches loader.conf or reboots; a second run changes nothing"
setup_box
printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
answers "$ALLYES"
hs
assert_rc 0
assert_eq "$(cat "$SB/root/boot/loader.conf")" 'autoboot_delay="3"' "loader.conf is as it was"
assert_out_lacks "hw.apic.x2apic_mode"
for rel in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7; do
  assert_eq "$(sha "$INST/$rel")" "$(awk -v r="$(basename "$rel")" '$3 == r { print $2 }' "$SB/bo/build.manifest")" "installed $rel"
done
assert_file_has "$INST/install.manifest" "sha256 $(sha "$SB/bo/bin/vmm.ko") bin/vmm.ko"
assert_exists "$SB/root/var/db/hs-dhyve"
assert_log_has "install -d -o alice -m 0700 $SB/root/var/db/hs-dhyve"
assert_log_has "install -S -o root -g wheel -m 0444"
assert_out_has "Next: dhyve-host-check.sh"
assert_no_forbidden
assert_log_lacks "sudoers"
assert_log_lacks "visudo"
after_first=$(snapshot "$SB/root")
: >"$SB/calls.log"
answers ""
hs
assert_rc 0
assert_out_has "nothing to change"
assert_eq "$(snapshot "$SB/root")" "$after_first" "the second run changed nothing"
assert_eq "$(mutations)" "" "the second run made no change call"
t_end

t_begin "host-setup: install.manifest names only the directories this run created; a prefix that was already there is never named"
setup_box
mkdir -p "$SB/root/mnt"
printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
answers "$ALLYES"
hs --prefix /mnt
assert_rc 0
M=$SB/root/mnt/install.manifest
assert_file_lacks "$M" "dir ."
assert_file_has "$M" "dir bin"
assert_file_has "$M" "dir lib"
assert_file_has "$M" "dir img"
setup_box
printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
mkdir -p "$INST/bin"
answers "$ALLYES"
hs
assert_rc 0
assert_file_lacks "$INST/install.manifest" "dir ."
assert_file_lacks "$INST/install.manifest" "dir bin"
assert_file_has "$INST/install.manifest" "dir lib"
assert_file_has "$INST/install.manifest" "dir img"
t_end

t_begin "host-setup: a run that finishes an earlier, cut-short install keeps the directories the earlier run recorded"
setup_box
printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
answers "$ALLYES"
hs
assert_rc 0
/bin/rm -f "$INST/bin/vmm.ko"
/bin/rmdir "$INST/img"
answers "$ALLYES"
hs
assert_rc 0
assert_exists "$INST/bin/vmm.ko"
for d in . bin lib img; do assert_file_has "$INST/install.manifest" "dir $d"; done
assert_eq "$(grep -c '^dir ' "$INST/install.manifest")" 4 "each directory once"
t_end

t_begin "host-setup: installs from a root-only copy of the build output, not from the directory the user can write to"
setup_box
printf 'x\n' >"$SB/hook.sh"
answers "$ALLYES"
hs
assert_rc 0
assert_eq "$(grep -c "^install -S -o root -g wheel -m 0[0-9]* $SB/bo/" "$SB/calls.log")" 0 "no install reads from the build output directory"
assert_eq "$(grep -c "^install -S -o root -g wheel -m 0[0-9]* $SB/tmp/[^ ]*/stage/" "$SB/calls.log")" 5 "five installs read from the private copy"
t_end

t_begin "host-setup: a build output swapped after the prompts is not what gets installed"
setup_box
cat >"$SB/hook.sh" <<EOT
printf 'swapped\n' >"$SB/bo/bin/bhyve"
EOT
answers "$ALLYES"
SB_INSTALL_HOOK=$SB/hook.sh hs
assert_rc 0
assert_eq "$(cat "$INST/bin/bhyve")" "bhyve-bytes" "the installed file is the one that was hashed"
assert_file_has "$INST/install.manifest" "$(printf 'bhyve-bytes\n' | shasum -a 256 | cut -d' ' -f1) bin/bhyve"
t_end

t_begin "host-setup: a copy that is not what was recorded is refused (the hash is of the copy, not the source)"
setup_box
fake cp 'case "$*" in */stage/*) for last; do :; done; printf "garbage\n" >"$last"; exit 0 ;; esac; exec "$SB/../real/cp" "$@"'
hs --dry-run
assert_rc 1
assert_err_has "is not what the build recorded"
t_end

t_begin "host-setup: a link in the build output is refused"
setup_box
mv "$SB/bo/bin/bhyvectl" "$SB/bhyvectl.real"
ln -s "$SB/bhyvectl.real" "$SB/bo/bin/bhyvectl"
hs --dry-run
assert_rc 1
assert_err_has "missing build output"
t_end

t_begin "host-setup: a signal at a prompt leaves loader.conf whole and exits 130, with the scratch directory gone"
setup_box
printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
cp "$SB/root/boot/loader.conf" "$SB/loader.before"
mkfifo "$SB/fifo"
: >"$SB/root/.dhyve-test-root"
( env SB="$SB" TMP="$TMP" sh -c 'echo $$ >"$SB/pid"; exec env -i PATH="$SB/bin:$TMP/real" HOME="$SB/home" TMPDIR="$SB/tmp" DHYVE_ROOT="$SB/root" SB="$SB" \
    SB_CALLS="$SB/calls.log" SB_FORBIDDEN="$SB/forbidden.log" LC_ALL=C "$0" "$1" --user alice --from "$SB/bo"' "$TEST_SH" "$PKG/dhyve-host-setup.sh" \
    <"$SB/fifo" >"$SB/out" 2>"$SB/err"; echo $? >"$SB/rc.out" ) &
exec 7>"$SB/fifo"
n=0
while ! grep -q "Apply step" "$SB/out" 2>/dev/null && [ $n -lt 100 ]; do sleep 0.1; n=$((n + 1)); done
kill -TERM "$(cat "$SB/pid")" 2>/dev/null
n=0
while [ ! -f "$SB/rc.out" ] && [ $n -lt 50 ]; do sleep 0.1; n=$((n + 1)); done
[ -f "$SB/rc.out" ] || kill -KILL "$(cat "$SB/pid")" 2>/dev/null
wait
exec 7>&-
RC=$(cat "$SB/rc.out" 2>/dev/null || echo none)
assert_rc 130
assert_eq "$(cat "$SB/root/boot/loader.conf")" "$(cat "$SB/loader.before")" "loader.conf"
# shellcheck disable=SC2010
assert_eq "$(ls "$SB/tmp" | grep -c 'dhyve-host-setup')" 0 "scratch directory removed"
t_end

t_begin "host-setup: refuses install paths that a user could swap (parent, prefix, group-writable, link, manifest owner)"
setup_box
mkdir -p "$SB/root/opt"
map_set "$SB/root/opt" 1001 alice wheel 777
hs --dry-run
assert_rc 1
assert_err_has "/opt is not owned by root or can be written by others"
setup_box
mkdir -p "$INST/bin" "$INST/lib" "$INST/img"
map_set "$INST/lib" 0 root wheel 775
hs --dry-run
assert_rc 1
assert_err_has "exists but is a link, is not owned by root, or can be written by others"
setup_box
mkdir -p "$INST/bin" "$INST/lib" "$INST/img"
map_set "$INST/lib" 1001 alice wheel 755
hs --dry-run
assert_rc 1
assert_err_has "exists but is a link"
setup_box
mkdir -p "$SB/real-prefix/bin" "$SB/real-prefix/lib" "$SB/real-prefix/img" "$SB/root/opt"
ln -s "$SB/real-prefix" "$INST"
hs --dry-run
assert_rc 1
assert_err_has "exists but is a link"
t_end

t_begin "host-setup: a manifest that is not root's, or not ours, is refused before anything is written"
setup_box
answers "$ALLYES"
hs
assert_rc 0
map_set "$INST/install.manifest" 1001 alice wheel 444
before=$(snapshot "$SB/root")
answers "$ALLYES"
hs
assert_rc 1
assert_err_has "$PFX/install.manifest exists and is not a manifest this script wrote"
assert_eq "$(snapshot "$SB/root")" "$before" "nothing changed"
setup_box
mkdir -p "$INST"
printf 'something else\n' >"$INST/install.manifest"
: >"$SB/calls.log"
before=$(snapshot "$SB/root")
answers "$ALLYES"
hs
assert_rc 1
assert_err_has "install.manifest exists and is not a manifest this script wrote"
assert_eq "$(snapshot "$SB/root")" "$before" "a foreign manifest is not overwritten"
assert_eq "$(mutations)" "" "no write call"
t_end

# A file that exists and is not ours is a refusal that names it, whichever one it is, and nothing at all is written.
foreign_case() { # LABEL REL BODY-FOR-printf [with-our-manifest(0/1)]
  t_begin "host-setup: a foreign $1 is refused by name and nothing is written"
  setup_box
  mkdir -p "$INST/bin" "$INST/lib" "$INST/img"
  printf '%s' "$3" >"$INST/$2"
  before=$(snapshot "$SB/root")
  answers "$ALLYES"
  hs
  assert_rc 1
  assert_err_has "$PFX/$2 exists and is not one this script installed"
  assert_eq "$(snapshot "$SB/root")" "$before" "nothing changed"
  assert_eq "$(mutations)" "" "no write call"
  t_end
}
foreign_case "bin/bhyve" bin/bhyve 'not ours'
foreign_case "lib/libvmmapi.so.7" lib/libvmmapi.so.7 'not ours'
foreign_case "bin/vmm.ko" bin/vmm.ko 'not ours'

t_begin "host-setup: a foreign file with the build's own bytes is not a refusal, and our own unchanged files are upgraded"
setup_box
mkdir -p "$INST/bin" "$INST/lib" "$INST/img"
cp "$SB/bo/bin/bhyve" "$INST/bin/bhyve"
answers "$ALLYES"
hs
assert_rc 0
assert_file_has "$INST/install.manifest" "$(sha "$SB/bo/bin/bhyve") bin/bhyve"
old=$(sha "$SB/bo/bin/bhyve")
printf 'bhyve-bytes-2\n' >"$SB/bo/bin/bhyve"
sed "s/$old/$(sha "$SB/bo/bin/bhyve")/" "$SB/bo/build.manifest" >"$SB/bo/build.manifest.new"
mv "$SB/bo/build.manifest.new" "$SB/bo/build.manifest"
answers "$ALLYES"
hs
assert_rc 0
assert_eq "$(sha "$INST/bin/bhyve")" "$(sha "$SB/bo/bin/bhyve")" "upgraded"
assert_file_has "$INST/install.manifest" "state /var/db/hs-dhyve"
assert_file_has "$INST/install.manifest" "$(sha "$SB/bo/bin/bhyve") bin/bhyve"
# the same file edited by someone after we installed it is not ours any more
printf 'edited\n' >"$INST/bin/bhyve"
old=$(sha "$SB/bo/bin/bhyve")
printf 'bhyve-bytes-3\n' >"$SB/bo/bin/bhyve"
sed "s/$old/$(sha "$SB/bo/bin/bhyve")/" "$SB/bo/build.manifest" >"$SB/bo/build.manifest.new"
mv "$SB/bo/build.manifest.new" "$SB/bo/build.manifest"
answers "$ALLYES"
hs
assert_rc 1
assert_err_has "$PFX/bin/bhyve exists and is not one this script installed"
t_end

t_begin "host-setup: a manifest with a directory line that is not one of ours is refused"
setup_box
answers "$ALLYES"
hs
assert_rc 0
cp "$INST/install.manifest" "$SB/manifest.keep"
for bad in 'dir ../etc' 'dir /etc' 'dir bin/x' 'state etc' 'sha256 abc bin/bhyve'; do
  /bin/rm -f "$INST/install.manifest"
  { cat "$SB/manifest.keep"; printf '%s\n' "$bad"; } >"$INST/install.manifest"
  map_set "$INST/install.manifest" 0 root wheel 444
  before=$(snapshot "$SB/root")
  answers "$ALLYES"
  hs
  assert_rc 1
  assert_err_has "is not a manifest this script wrote"
  assert_eq "$(snapshot "$SB/root")" "$before" "'$bad'"
done
t_end

t_begin "host-setup: a file planted after the prompts, before the first write, is still refused"
setup_box
mkdir -p "$INST/bin" "$INST/lib" "$INST/img"
mkfifo "$SB/fifo"
: >"$SB/root/.dhyve-test-root"
( env SB="$SB" TMP="$TMP" sh -c 'exec env -i PATH="$SB/bin:$TMP/real" HOME="$SB/home" TMPDIR="$SB/tmp" DHYVE_ROOT="$SB/root" SB="$SB" \
    SB_CALLS="$SB/calls.log" SB_FORBIDDEN="$SB/forbidden.log" LC_ALL=C "$0" "$1" --user alice --from "$SB/bo"' "$TEST_SH" "$PKG/dhyve-host-setup.sh" \
    <"$SB/fifo" >"$SB/out" 2>"$SB/err"; echo $? >"$SB/rc.out" ) &
exec 7>"$SB/fifo"
n=0
while ! grep -q "Apply step" "$SB/out" 2>/dev/null && [ $n -lt 100 ]; do sleep 0.1; n=$((n + 1)); done
printf 'planted\n' >"$INST/bin/bhyve"
printf 'y\ny\ny\n' >&7
n=0
while [ ! -f "$SB/rc.out" ] && [ $n -lt 100 ]; do sleep 0.1; n=$((n + 1)); done
wait
exec 7>&-
RC=$(cat "$SB/rc.out" 2>/dev/null || echo none)
assert_rc 1
assert_err_has "bin/bhyve exists and is not one this script installed"
assert_eq "$(cat "$INST/bin/bhyve")" "planted" "the planted file is as it was"
assert_absent "$INST/install.manifest"
t_end

t_begin "host-setup: a link where a target should be is refused and nothing is written"
setup_box
mkdir -p "$INST/bin" "$INST/lib" "$INST/img"
ln -s "$SB/nowhere" "$INST/bin/bhyve"
before=$(snapshot "$SB/root")
answers "$ALLYES"
hs
assert_rc 1
assert_err_has "$PFX/bin/bhyve exists but is a link"
assert_eq "$(snapshot "$SB/root")" "$before" "nothing changed"
t_end

t_begin "host-setup: a signal while installing leaves a record of every directory made so far, and a rerun finishes"
setup_box
# install calls: -d prefix, manifest, -d bin, manifest, -d lib, manifest, -d img, manifest, then bhyve (the 9th)
printf '9\n' >"$SB/failat"
printf 'TERM\n' >"$SB/failmode"
answers "$ALLYES"
hs
assert_rc 130
assert_exists "$INST/install.manifest"
for d in . bin lib img; do assert_file_has "$INST/install.manifest" "dir $d"; done
rm -f "$SB/failat" "$SB/failmode"
answers "$ALLYES"
hs
assert_rc 0
assert_exists "$INST/bin/vmm.ko"
assert_eq "$(grep -c '^dir ' "$INST/install.manifest")" 4 "each directory once"
assert_file_has "$INST/install.manifest" "sha256 $(sha "$SB/bo/bin/bhyve") bin/bhyve"
t_end

t_begin "host-setup: the state directory it creates is recorded; one that was already there is not"
setup_box
answers "$ALLYES"
hs
assert_rc 0
assert_file_has "$INST/install.manifest" "state /var/db/hs-dhyve"
setup_box
mkdir -p "$SB/root/var/db/hs-dhyve"
map_set "$SB/root/var/db/hs-dhyve" 1001 alice wheel 700
answers "$ALLYES"
hs
assert_rc 0
assert_file_lacks "$INST/install.manifest" "state "
t_end

t_begin "host-setup: refuses a changed output, a different installed file, a bad name or path"
setup_box
printf 'tampered\n' >"$SB/bo/bin/bhyve"
hs --dry-run
assert_rc 1
assert_err_has "does not match its build.manifest"
setup_box
mkdir -p "$INST/bin"
printf 'other\n' >"$INST/bin/bhyve"
hs --dry-run
assert_rc 1
assert_err_has "exists and is not one this script installed"
setup_box
run dhyve-host-setup.sh --dry-run --user root --from "$SB/bo"
assert_rc 1
assert_err_has "ordinary account"
run dhyve-host-setup.sh --dry-run --user nobody-such --from "$SB/bo"
assert_rc 1
assert_err_has "no account named"
hs --dry-run --prefix "/opt/with space"
assert_rc 1
assert_err_has "--prefix must be an absolute path"
hs --dry-run --state "/var/a=b"
assert_rc 1
assert_err_has "--state must be an absolute path"
hs --dry-run --prefix "/opt/../etc"
assert_rc 1
t_end

t_begin "host-setup: an existing state directory with another owner is refused"
setup_box
mkdir -p "$SB/root/var/db/hs-dhyve"
map_set "$SB/root/var/db/hs-dhyve" 1001 bob wheel 700
hs --dry-run
assert_rc 1
assert_err_has "it must be 'alice 700'"
t_end

# ---- x2APIC: reported, never written -------------------------------------------------------------------------------
# x2_case LABEL CONF-TEXT LOCAL-TEXT LIVE(0/1) EXPECT(silent|add|reboot|badvalue) [loader.conf.d text]
x2_case() {
  t_begin "host-setup: x2apic, $1"
  setup_box
  if [ -n "${6:-}" ]; then
    mkdir -p "$SB/root/boot/loader.conf.d"
    printf '%s' "$6" >"$SB/root/boot/loader.conf.d/50-x.conf"
  fi
  printf '%s' "$2" >"$SB/root/boot/loader.conf"
  [ -z "$3" ] || printf '%s' "$3" >"$SB/root/boot/loader.conf.local"
  sysctl_set hw.apic.x2apic_mode "$4"
  "$TMP/real/chmod" 640 "$SB/root/boot/loader.conf"
  touch -t 200101010101 "$SB/root/boot/loader.conf"
  touch "$SB/ref.newer"
  cp "$SB/root/boot/loader.conf" "$SB/loader.before"
  before_ls=$(ls -l "$SB/root/boot/loader.conf")
  before_boot=$(snapshot "$SB/root/boot")
  hs --dry-run
  assert_rc 0
  case $5 in
    silent) assert_out_lacks "hw.apic.x2apic_mode" ;;
    add) assert_out_has 'hw.apic.x2apic_mode="1"'; assert_out_has "dry run: nothing was changed" ;;
  esac
  answers "$ALLYES"
  hs
  case $5 in
    silent) assert_rc 0; assert_out_lacks "hw.apic.x2apic_mode" ;;
    add)
      assert_rc 3
      assert_out_has 'hw.apic.x2apic_mode="1"'
      assert_out_has "does not edit /boot/loader.conf"
      assert_out_has "whole machine at every boot, with or without our module"
      assert_out_has "console or rescue access"
      assert_out_has "reboot and run this script again"
      ;;
    reboot)
      assert_rc 3
      assert_out_has "in the loader files but not active yet. Reboot, then run this script again"
      assert_out_lacks "console or rescue access"
      ;;
    badvalue) assert_rc 3; assert_out_has "It must be 1: change it yourself" ;;
  esac
  case $5 in silent) ;; *) assert_exists "$INST/bin/bhyve"; assert_out_has "Stopping here" ;; esac
  assert_eq "$(ls -l "$SB/root/boot/loader.conf")" "$before_ls" "mode, owner, size and time"
  assert_eq "$(snapshot "$SB/root/boot")" "$before_boot" "everything under /boot"
  cmp -s "$SB/loader.before" "$SB/root/boot/loader.conf" || fail_now "loader.conf changed"
  assert_eq "$(find "$SB/root/boot" -newer "$SB/ref.newer" | wc -l | tr -d ' ')" 0 "nothing in /boot was touched"
  assert_log_lacks "loader.conf"
  # a second run, with nothing else to do, says the same and still leaves the file alone
  answers ""
  hs
  case $5 in silent) assert_rc 0 ;; *) assert_rc 3 ;; esac
  assert_eq "$(snapshot "$SB/root/boot")" "$before_boot" "everything under /boot after the second run"
  hs --dry-run
  assert_rc 0
  assert_eq "$(snapshot "$SB/root/boot")" "$before_boot" "everything under /boot after a dry run"
  t_end
}
x2_case "active: nothing said, loader.conf untouched" 'autoboot_delay="3"
' '' 1 silent
x2_case "not active and not in any file: the line is printed, exit 3" 'autoboot_delay="3"
' '' 0 add
x2_case "no loader.conf text at all" '' '' 0 add
x2_case "in loader.conf but not active: only 'reboot'" 'hw.apic.x2apic_mode="1"
' '' 0 reboot
x2_case "in loader.conf.local only, not active" '# x
' 'hw.apic.x2apic_mode=1
' 0 reboot
x2_case "in loader.conf.d only, not active" '# x
' '' 0 reboot 'hw.apic.x2apic_mode="1"'
x2_case "a trailing comment after the value" 'hw.apic.x2apic_mode="1" # needed
' '' 0 reboot
x2_case "a commented-out line does not count" '#hw.apic.x2apic_mode="1"
' '' 0 add
x2_case "set to 0" 'hw.apic.x2apic_mode="0"
' '' 0 badvalue
x2_case "1 and then 0 later in the same file" 'hw.apic.x2apic_mode="1"
hw.apic.x2apic_mode="0"
' '' 0 badvalue
x2_case "1 in loader.conf but 0 in loader.conf.local" 'hw.apic.x2apic_mode="1"
' 'hw.apic.x2apic_mode="0"
' 0 badvalue
x2_case "0 then 1 later" 'hw.apic.x2apic_mode="0"
hw.apic.x2apic_mode="1"
' '' 0 reboot
x2_case "0 in loader.conf.d" '# x
' '' 0 badvalue 'hw.apic.x2apic_mode="0"'
x2_case "loader.conf with no final newline does not join the next file" 'hw.apic.x2apic_mode="0"' 'hw.apic.x2apic_mode="1"
' 0 reboot
x2_case "active while a file says 0: nothing said" 'hw.apic.x2apic_mode="0"
' '' 1 silent

t_begin "host-setup: loader.conf as a link, or missing, is not touched and does not stop setup"
setup_box
sysctl_set hw.apic.x2apic_mode 0
mv "$SB/root/boot/loader.conf" "$SB/real-loader.conf"
ln -s "$SB/real-loader.conf" "$SB/root/boot/loader.conf"
cp "$SB/real-loader.conf" "$SB/loader.before"
answers "$ALLYES"
hs
assert_rc 3
assert_eq "$(cat "$SB/real-loader.conf")" "$(cat "$SB/loader.before")" "the target"
assert_exists "$SB/root/boot/loader.conf"
setup_box
sysctl_set hw.apic.x2apic_mode 0
rm -f "$SB/root/boot/loader.conf"
answers "$ALLYES"
hs
assert_rc 3
assert_absent "$SB/root/boot/loader.conf"
t_end

t_begin "host-setup: an earlier drop-in is reported, and moved aside only after a yes"
setup_box
mkdir -p "$SB/root/usr/local/etc/sudoers.d"
printf '# old\n' >"$SB/root/usr/local/etc/sudoers.d/hairspring-dhyve"
hs --dry-run
assert_out_has "an earlier version wrote /usr/local/etc/sudoers.d/hairspring-dhyve"
assert_exists "$SB/root/usr/local/etc/sudoers.d/hairspring-dhyve"
answers "$(printf 'n\nn\ny')"
hs
assert_absent "$SB/root/usr/local/etc/sudoers.d/hairspring-dhyve"
assert_eq "$(cat "$SB/root/usr/local/etc/sudoers.d/hairspring-dhyve.hairspring-bak.1")" "# old"
t_end

t_begin "host-setup: the sudo package is not installed or needed"
setup_box
rm "$SB/root/usr/local/bin/sudo"
hs --dry-run
assert_out_lacks "pkg"
assert_out_lacks "sudo"
t_end

t_begin "root scripts ignore a planted PATH on a real machine (no DHYVE_ROOT): the system uname answers, not the fake"
setup_box
for s in dhyve-host-setup.sh dhyve-module.sh; do
  RC=0
  case $s in
    dhyve-host-setup.sh) set -- --dry-run --user alice --from "$SB/bo" ;;
    *) set -- load --user alice ;;
  esac
  env -i PATH="$SB/bin:$TMP/real" CDPATH=/tmp ENV=/tmp/evil.sh HOME="$SB/home" TMPDIR="$SB/tmp" SB="$SB" SB_CALLS="$SB/calls.log" \
    LC_ALL=C "$TEST_SH" "$PKG/$s" "$@" >"$SB/out" 2>"$SB/err" </dev/null || RC=$?
  assert_rc 4
  assert_err_has "These scripts are for FreeBSD"
done
t_end

t_begin "host-setup: a parent of --state that is not root's is refused (no root-run install -d under a user-owned parent)"
setup_box
mkdir -p "$SB/root/var/uhome"
map_set "$SB/root/var/uhome" 1001 alice wheel 755
hs --dry-run --state /var/uhome/hs
assert_rc 1
assert_err_has "/var/uhome is not owned by root"
answers "$ALLYES"
hs --state /var/uhome/hs
assert_rc 1
assert_log_lacks "install -d -o alice"
t_end

t_begin "host-setup: the old drop-in is not moved when its directory is not root's"
setup_box
mkdir -p "$SB/root/usr/local/etc/sudoers.d"
printf '# old\n' >"$SB/root/usr/local/etc/sudoers.d/hairspring-dhyve"
map_set "$SB/root/usr/local/etc/sudoers.d" 1001 alice wheel 755
hs --dry-run
assert_rc 1
assert_err_has "not owned by root"
t_end

t_begin "environment: DHYVE_ROOT is refused for root even with the marker"
freebsd_box
mkdir -p "$SB/pkgroot"
cp -R "$PKG/." "$SB/pkgroot/"
sed "s|/usr/bin/id|$SB/bin/id|" "$PKG/dhyve-lib.sh" >"$SB/pkgroot/dhyve-lib.sh"
printf '0\n' >"$SB/uid"
_pkg=$PKG
PKG=$SB/pkgroot
run dhyve-host-check.sh
PKG=$_pkg
assert_rc 1
assert_err_has "DHYVE_ROOT cannot be used as root"
t_end
