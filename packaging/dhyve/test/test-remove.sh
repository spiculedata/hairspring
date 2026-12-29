# shellcheck shell=sh
# shellcheck disable=SC2016,SC1091,SC2034
# Part of test-dhyve.sh: sourced by it, shares its helpers and counters. Tests of dhyve-host-remove.sh.
# ==== 8. host-remove ==================================================================================================
hr() { run dhyve-host-remove.sh "$@"; }
# A machine that dhyve-host-setup.sh has been run on, all four steps, with an ordinary loader.conf before it.
installed_box() {
  setup_box
  printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
  answers "$ALLYES"
  hs
  assert_rc 0
  cp "$SB/root/boot/loader.conf" "$SB/loader.after_setup"
  printf 'autoboot_delay="3"\n' >"$SB/loader.original"
  : >"$SB/calls.log"
  printf '1000\n' >"$SB/uid"
  printf '0\n' >"$SB/uid"
  STATE=$SB/root/var/db/hs-dhyve
}
YY='y
y
y'

t_begin "host-remove: --dry-run lists every change, needs no root and changes nothing"
installed_box
printf '1000\n' >"$SB/uid"
before=$(snapshot "$SB/root")
hr --dry-run
assert_rc 0
assert_out_has "remove from /opt/hs-dhyve the files whose SHA-256 still matches"
assert_out_has "/opt/hs-dhyve/bin/vmm.ko"
assert_out_has "dry run: nothing was changed"
assert_out_has "/var/db/hs-dhyve (the state directory; pass --remove-state"
assert_eq "$(snapshot "$SB/root")" "$before" "dry run"
assert_eq "$(mutations)" "" "no change call"
t_end

t_begin "host-remove: needs root unless --dry-run, and says so before anything else"
installed_box
printf '1000\n' >"$SB/uid"
hr
assert_rc 1
assert_err_has "run this as root"
t_end

t_begin "host-remove: a full run takes away what setup made, keeps the state directory and says so; a second run has nothing to do"
installed_box
answers "$YY"
hr
assert_rc 0
for rel in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 install.manifest; do assert_absent "$INST/$rel"; done
for d in bin lib img; do assert_absent "$INST/$d"; done
assert_absent "$INST"
assert_eq "$(cat "$SB/root/boot/loader.conf")" "$(cat "$SB/loader.after_setup")" "loader.conf is exactly as setup left it"
assert_exists "$STATE"
assert_out_has "Left in place:"
assert_out_has "/var/db/hs-dhyve (the state directory"
assert_log_lacks "reboot"
assert_no_forbidden
answers ""
hr
assert_rc 0
assert_out_has "nothing to remove"
assert_out_has "/var/db/hs-dhyve (the state directory"
t_end

t_begin "host-remove: 'no', an empty answer and end of input all mean no"
installed_box
before=$(snapshot "$SB/root")
for a in n "" "yes please" "ye"; do
  answers "$a
$a"
  hr
  assert_rc 0
  assert_out_has "skipped: files"
  assert_out_lacks "all done"
  assert_eq "$(snapshot "$SB/root")" "$before" "answer '$a'"
done
: >"$SB/stdin"
hr
assert_rc 0
assert_eq "$(snapshot "$SB/root")" "$before" "end of input"
t_end

t_begin "host-remove: --remove-state removes an empty state directory and never what is inside one"
installed_box
answers "$YY"
hr --remove-state
assert_rc 0
assert_absent "$STATE"
installed_box
printf 'run data\n' >"$STATE/keep.txt"
mkdir -p "$STATE/sub"
printf 'more\n' >"$STATE/sub/x"
answers "$YY"
hr --remove-state
assert_rc 0
assert_exists "$STATE/keep.txt"
assert_exists "$STATE/sub/x"
assert_out_has "not empty, so not removed"
assert_log_lacks "rm -r"
t_end

t_begin "host-remove: --remove-state removes the state directory only when the manifest records that setup made it"
setup_box
mkdir -p "$SB/root/var/db/hs-dhyve"
map_set "$SB/root/var/db/hs-dhyve" 1001 alice wheel 700
printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
answers "$ALLYES"
hs
assert_rc 0
assert_file_lacks "$INST/install.manifest" "state "
printf '0\n' >"$SB/uid"
answers "$YY"
hr --remove-state
assert_rc 0
assert_exists "$SB/root/var/db/hs-dhyve"
assert_out_has "does not record that setup made it"
installed_box
assert_file_has "$INST/install.manifest" "state /var/db/hs-dhyve"
answers "$YY"
hr --remove-state --state /var/db/other
assert_rc 0
assert_exists "$STATE"
t_end

t_begin "host-remove: refuses while a vmm module is loaded, or while a module.state record exists"
installed_box
before=$(snapshot "$SB/root")
: >"$SB/loaded/vmm"
hr --dry-run
assert_rc 1
assert_err_has "a vmm module is loaded"
assert_err_has "Nothing was changed"
assert_eq "$(snapshot "$SB/root")" "$before" "vmm loaded"
rm -f "$SB/loaded/vmm"
printf 'phase loaded\n' >"$INST/module.state"
before=$(snapshot "$SB/root")
hr
assert_rc 1
assert_err_has "module.state exists"
assert_err_has "dhyve-module.sh unload"
assert_eq "$(snapshot "$SB/root")" "$before" "record present"
t_end

t_begin "host-remove: a file that has changed since install is left, with the manifest and the directories around it"
installed_box
printf 'something else\n' >"$INST/bin/bhyve"
answers "$YY"
hr
assert_rc 0
assert_exists "$INST/bin/bhyve"
assert_eq "$(cat "$INST/bin/bhyve")" "something else" "the changed file is untouched"
assert_absent "$INST/bin/vmm.ko"
assert_absent "$INST/bin/bhyvectl"
assert_absent "$INST/lib/libvmmapi.so.7"
assert_exists "$INST/install.manifest"
assert_exists "$INST/bin"
assert_out_has "/opt/hs-dhyve/bin/bhyve (its SHA-256 differs from install.manifest; remove it yourself with: rm /opt/hs-dhyve/bin/bhyve)"
t_end

t_begin "host-remove: a file not owned by root, a link in place of a file, and a stranger in the directory are all left"
installed_box
map_set "$INST/bin/bhyvectl" 1001 alice wheel 755
rm -f "$INST/bin/vmm.ko"
printf 'target\n' >"$SB/outside"
ln -s "$SB/outside" "$INST/bin/vmm.ko"
printf 'mine\n' >"$INST/img/guest.img"
answers "$YY"
hr
assert_rc 0
assert_exists "$INST/bin/bhyvectl"
assert_out_has "/opt/hs-dhyve/bin/bhyvectl (not owned by root"
assert_exists "$INST/bin/vmm.ko"
assert_eq "$(cat "$SB/outside")" target "the link target"
assert_out_has "/opt/hs-dhyve/bin/vmm.ko (not a plain file)"
assert_exists "$INST/img/guest.img"
assert_out_has "/opt/hs-dhyve/img is not empty and holds:"
assert_absent "$INST/bin/bhyve"
assert_absent "$INST/lib/libvmmapi.so.7"
t_end

t_begin "host-remove: a manifest that names anything else, or is not root's, or has no manifest, removes nothing it should not"
installed_box
before=$(snapshot "$SB/root")
for bad in 'sha256 abc bin/../../etc/passwd' 'sha256 abc /etc/passwd' 'sha256 abc bin/other' 'md5 abc bin/bhyve' 'sha256 abc bin/bhyve extra'; do
  printf '%s\n' "$bad" >>"$INST/install.manifest"
  before=$(snapshot "$SB/root")
  answers "$YY"
  hr
  assert_rc 1
  assert_err_has "has a line this script does not expect"
  assert_eq "$(snapshot "$SB/root")" "$before" "manifest line '$bad'"
  installed_box
done
map_set "$INST/install.manifest" 1001 alice wheel 644
before=$(snapshot "$SB/root")
hr
assert_rc 1
assert_err_has "is not trusted"
assert_eq "$(snapshot "$SB/root")" "$before" "manifest owned by another user"
installed_box
rm -f "$INST/install.manifest"
answers "$YY"
hr
assert_rc 0
assert_exists "$INST/bin/bhyve"
assert_out_has "no install.manifest, so nothing in it is known to be ours and nothing was removed"
assert_out_has "ls -la /opt/hs-dhyve"
assert_exists "$INST/bin"
assert_exists "$INST/img"
assert_exists "$INST/lib/libvmmapi.so.7"
t_end

t_begin "host-remove: refuses a prefix or a directory that someone else could swap, before changing anything"
installed_box
map_set "$SB/root/opt" 1001 alice wheel 777
hr
assert_rc 1
assert_err_has "/opt is not owned by root"
installed_box
map_set "$INST/bin" 1001 alice wheel 755
hr
assert_rc 1
assert_err_has "/opt/hs-dhyve/bin is a link, is not a directory, is not owned by root"
installed_box
map_set "$INST" 0 root wheel 775
hr
assert_rc 1
assert_err_has "/opt/hs-dhyve is not owned by root"
installed_box
mv "$INST/lib" "$SB/lib.away"
ln -s "$SB/lib.away" "$INST/lib"
hr
assert_rc 1
assert_err_has "/opt/hs-dhyve/lib is a link"
assert_exists "$SB/lib.away/libvmmapi.so.7"
installed_box
map_set "$SB/root/var" 1001 alice wheel 755
hr
assert_rc 1
assert_err_has "/var is not owned by root"
t_end

t_begin "host-remove: the state directory is looked at only under a parent that root owns, and never through a link"
installed_box
rmdir "$STATE"
ln -s "$SB/elsewhere" "$STATE"
hr --remove-state
assert_rc 1
assert_err_has "is a link or not a plain directory"
t_end

# ---- loader.conf: never written, only shown ---------------------------------------------------------------------------
PAIR_COMMENT='# added by hairspring dhyve-host-setup.sh: the dhyve module needs the host local APIC in x2APIC mode'
t_begin "host-remove: loader.conf is byte for byte, mode and time the same after a removal, and its lines are printed"
installed_box
printf '%s\n%s\n' "$PAIR_COMMENT" 'hw.apic.x2apic_mode="1"' >>"$SB/root/boot/loader.conf"
"$TMP/real/chmod" 640 "$SB/root/boot/loader.conf"
touch -t 200101010101 "$SB/root/boot/loader.conf"
touch "$SB/ref.newer"
cp "$SB/root/boot/loader.conf" "$SB/loader.before"
before_ls=$(ls -l "$SB/root/boot/loader.conf")
before_boot=$(snapshot "$SB/root/boot")
answers "$YY"
hr
assert_rc 0
assert_absent "$INST"
assert_eq "$(ls -l "$SB/root/boot/loader.conf")" "$before_ls" "mode, owner, size and time"
assert_eq "$(snapshot "$SB/root/boot")" "$before_boot" "everything under /boot"
cmp -s "$SB/loader.before" "$SB/root/boot/loader.conf" || fail_now "loader.conf changed"
assert_eq "$(find "$SB/root/boot" -newer "$SB/ref.newer" | wc -l | tr -d ' ')" 0 "nothing in /boot was touched"
assert_out_has "/boot/loader.conf sets hw.apic.x2apic_mode"
assert_out_has "$PAIR_COMMENT"
assert_out_has 'hw.apic.x2apic_mode="1"'
assert_out_has "with or without our module"
assert_out_has "stays in force until the line is removed and the machine is rebooted"
assert_out_has "If you added it for Hairspring"
assert_out_has "console or rescue access"
assert_out_lacks "harmless"
assert_log_lacks "loader.conf"
t_end

t_begin "host-remove: a loader.conf with no setting is not mentioned, and is also left alone"
installed_box
cp "$SB/root/boot/loader.conf" "$SB/loader.before"
answers "$YY"
hr
assert_rc 0
cmp -s "$SB/loader.before" "$SB/root/boot/loader.conf" || fail_now "loader.conf changed"
assert_out_lacks "hw.apic.x2apic_mode"
t_end

t_begin "host-remove: a bare setting line, with no comment of ours, is shown too and left"
installed_box
printf 'hw.apic.x2apic_mode="1"\n' >"$SB/root/boot/loader.conf"
cp "$SB/root/boot/loader.conf" "$SB/loader.before"
answers "$YY"
hr
assert_rc 0
cmp -s "$SB/loader.before" "$SB/root/boot/loader.conf" || fail_now "loader.conf changed"
assert_out_has "/boot/loader.conf sets hw.apic.x2apic_mode"
t_end

t_begin "host-remove: loader.conf.local and loader.conf.d settings are never touched, and are reported"
installed_box
printf 'hw.apic.x2apic_mode="1"\n' >"$SB/root/boot/loader.conf.local"
mkdir -p "$SB/root/boot/loader.conf.d"
printf 'hw.apic.x2apic_mode="1"\n' >"$SB/root/boot/loader.conf.d/x.conf"
answers "$YY"
hr
assert_rc 0
assert_eq "$(cat "$SB/root/boot/loader.conf.local")" 'hw.apic.x2apic_mode="1"'
assert_eq "$(cat "$SB/root/boot/loader.conf.d/x.conf")" 'hw.apic.x2apic_mode="1"'
assert_out_has "/boot/loader.conf.local sets hw.apic.x2apic_mode"
assert_out_has "/boot/loader.conf.d/x.conf sets hw.apic.x2apic_mode"
t_end

t_begin "host-remove: a loader.conf that is a link, or one that is missing, does not stop the removal"
installed_box
mv "$SB/root/boot/loader.conf" "$SB/loader.real"
ln -s "$SB/loader.real" "$SB/root/boot/loader.conf"
answers "$YY"
hr
assert_rc 0
assert_absent "$INST"
assert_eq "$(cat "$SB/loader.real")" "$(cat "$SB/loader.after_setup")" "the file behind the link"
installed_box
rm -f "$SB/root/boot/loader.conf"
answers "$YY"
hr
assert_rc 0
assert_absent "$SB/root/boot/loader.conf"
t_end

t_begin "host-remove: a signal at a prompt leaves everything whole and exits 130, with the scratch directory gone"
installed_box
before=$(snapshot "$SB/root")
mkfifo "$SB/stdin.fifo"
RC=0
{ (
  cd "$SB" || exit 99
  exec env -i PATH="$SB/bin:$TMP/real" HOME="$SB/home" TMPDIR="$SB/tmp" DHYVE_ROOT="$SB/root" SB="$SB" \
    SB_CALLS="$SB/calls.log" SB_FORBIDDEN="$SB/forbidden.log" LC_ALL=C "$TEST_SH" "$PKG/dhyve-host-remove.sh"
) <"$SB/stdin.fifo" >"$SB/out" 2>"$SB/err" & } 2>/dev/null
pid=$!
exec 3>"$SB/stdin.fifo"
n=0
while ! grep -q "Apply step" "$SB/out" 2>/dev/null && [ "$n" -lt 100 ]; do sleep 0.1; n=$((n + 1)); done
kill -TERM "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
RC=$?
exec 3>&-
assert_rc 130
assert_eq "$(snapshot "$SB/root")" "$before" "a signal at the prompt"
for f in "$SB"/tmp/dhyve-host-remove.*; do assert_absent "$f"; done
t_end

# ---- one place for the release --------------------------------------------------------------------------------------
t_begin "the supported release is named in one place only (dhyve-lib.sh), and changing it there moves every script"
hits=$(cd "$PKG" && grep -n '15\.2' dhyve-*.sh | grep -v '^dhyve-lib.sh:[0-9]*:DH_RELEASE=15\.2$' || true)
assert_eq "$hits" "" "a script outside DH_RELEASE names the release"
freebsd_box
cp -R "$PKG" "$SB/pkg152"
sed 's/^DH_RELEASE=15\.2$/DH_RELEASE=15.3/' "$PKG/dhyve-lib.sh" >"$SB/pkg152/dhyve-lib.sh"
set_fbsd 15.3-RELEASE-p1
_pkg=$PKG
PKG=$SB/pkg152
run dhyve-host-check.sh
PKG=$_pkg
assert_err_lacks "for 15.3-RELEASE only"
assert_err_lacks "the running kernel is"
set_fbsd 15.2-RELEASE-p1
PKG=$SB/pkg152
run dhyve-host-remove.sh --dry-run
PKG=$_pkg
assert_rc 4
assert_err_has "These scripts are for 15.3-RELEASE only"
assert_err_lacks "15.2-RELEASE only"
t_end

# ==== 8b. host-remove: no manifest, directories, loader.conf left alone, half-done signals ======================
t_begin "host-remove: without a manifest nothing is removed, not even an empty prefix such as /mnt"
installed_box
mkdir -p "$SB/root/mnt"
before=$(snapshot "$SB/root/mnt")
answers "$YY"
hr --prefix /mnt
assert_rc 0
assert_exists "$SB/root/mnt"
assert_out_has "no install.manifest, so nothing in it is known to be ours"
assert_out_has "ls -la /mnt"
assert_eq "$(snapshot "$SB/root/mnt")" "$before" "/mnt"
installed_box
rm -f "$INST/install.manifest"
answers "$YY"
hr
assert_exists "$INST"
assert_exists "$INST/bin/bhyve"
assert_exists "$INST/img"
t_end

t_begin "host-remove: only directories the manifest names are removed; a manifest with none removes none"
installed_box
grep -v '^dir ' "$INST/install.manifest" >"$SB/manifest.nodirs"
cp "$SB/manifest.nodirs" "$INST/install.manifest"
answers "$YY"
hr
assert_rc 0
assert_absent "$INST/bin/bhyve"
assert_exists "$INST/bin"
assert_exists "$INST/img"
assert_out_has "names no directories"
installed_box
grep -v '^dir \.$' "$INST/install.manifest" >"$SB/manifest.noprefix"
cp "$SB/manifest.noprefix" "$INST/install.manifest"
answers "$YY"
hr
assert_rc 0
assert_absent "$INST/bin"
assert_absent "$INST/img"
assert_exists "$INST"
installed_box
printf 'dir ../etc\n' >>"$INST/install.manifest"
before=$(snapshot "$SB/root")
hr
assert_rc 1
assert_err_has "has a line this script does not expect"
assert_eq "$(snapshot "$SB/root")" "$before" "bad dir line"
t_end

t_begin "host-remove: an empty /mnt given as the prefix survives a removal, and so does a prefix that was there before setup"
setup_box
mkdir -p "$SB/root/mnt"
printf 'autoboot_delay="3"\n' >"$SB/root/boot/loader.conf"
answers "$ALLYES"
hs --prefix /mnt
assert_rc 0
assert_exists "$SB/root/mnt/bin/bhyve"
printf '0\n' >"$SB/uid"
answers "$YY"
hr --prefix /mnt
assert_rc 0
assert_exists "$SB/root/mnt"
assert_absent "$SB/root/mnt/bin"
assert_absent "$SB/root/mnt/install.manifest"
assert_eq "$(find "$SB/root/mnt" -mindepth 1 | wc -l | tr -d ' ')" 0 "/mnt is empty again"
t_end

t_begin "host-remove: a manifest that setup wrote names the directories it created, and not one that was already there"
installed_box
assert_file_has "$INST/install.manifest" "dir ."
assert_file_has "$INST/install.manifest" "dir bin"
assert_file_has "$INST/install.manifest" "dir lib"
assert_file_has "$INST/install.manifest" "dir img"
t_end

t_begin "host-remove: an img directory that is a link or not root's is refused; a dangling module.state link is a record"
installed_box
map_set "$INST/img" 1001 alice wheel 755
hr
assert_rc 1
assert_err_has "/opt/hs-dhyve/img is a link, is not a directory, is not owned by root"
installed_box
rmdir "$INST/img"
ln -s "$SB/elsewhere" "$INST/img"
hr
assert_rc 1
assert_err_has "/opt/hs-dhyve/img is a link"
installed_box
ln -s "$SB/nowhere" "$INST/module.state"
before=$(snapshot "$SB/root")
hr
assert_rc 1
assert_err_has "module.state exists"
assert_eq "$(snapshot "$SB/root")" "$before" "dangling record"
t_end

t_begin "host-remove: TERM in the middle of the removal says it is half done, and running it again finishes the job"
installed_box
fake rm 'case "$*" in *bin/bhyvectl*) if [ -f "$SB/termrm" ] && [ ! -f "$SB/termed" ]; then : >"$SB/termed"; kill -TERM "$PPID"; fi ;; esac; exec /bin/rm "$@"'
: >"$SB/termrm"
answers "$YY"
hr
assert_rc 130
assert_err_has "interrupted part way"
assert_err_has "Run this script again"
assert_exists "$INST/install.manifest"
rm -f "$SB/termrm"
answers "$YY"
hr
assert_rc 0
assert_absent "$INST"
assert_out_has "all done"
t_end

t_begin "host-remove: the manifest goes last; a signal after the directories leaves it, and a rerun removes it and says all is done"
installed_box
fake rmdir 'case "$*" in *bin) if [ ! -f "$SB/termed" ]; then : >"$SB/termed"; /bin/rmdir "$@"; kill -TERM "$PPID"; exit 0; fi ;; esac; exec /bin/rmdir "$@"'
answers "$YY"
hr
assert_rc 130
assert_err_has "interrupted part way"
assert_exists "$INST/install.manifest"
assert_absent "$INST/bin"
for rel in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7; do assert_absent "$INST/$rel"; done
answers "$YY"
hr
assert_rc 0
assert_absent "$INST"
assert_out_has "all done"
t_end

t_begin "host-remove: with only the manifest left, a rerun removes it (and the prefix) and says all is done"
installed_box
for rel in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1; do /bin/rm -f "$INST/$rel"; done
/bin/rmdir "$INST/bin" "$INST/lib" "$INST/img"
answers "$YY"
hr
assert_rc 0
assert_absent "$INST"
assert_out_has "all done"
t_end

# ==== a set-up that is killed (SIGKILL, no trap runs) at any point is undone by removal alone ===========================
# The fake install counts its calls and kills the script before call N does anything, so N-1 writes were made. Every write is
# recorded in install.manifest before it is made, so dhyve-host-remove.sh alone, without running set-up again, takes out
# everything that was made. The one exception is call 2: the prefix exists and its manifest does not, which the remover says.
KILLTOTAL=21
n=1
while [ "$n" -le "$KILLTOTAL" ]; do
  t_begin "host-remove: after a set-up killed before its install call $n, removal alone leaves nothing of ours"
  setup_box
  printf '%s\n' "$n" >"$SB/failat"
  printf 'kill\n' >"$SB/failmode"
  answers "$ALLYES"
  hs
  rm -f "$SB/failat" "$SB/failmode" "$SB/cnt"
  answers "$YY"
  hr --remove-state
  if [ "$n" = 2 ]; then
    assert_rc 0
    assert_out_has "no install.manifest, so nothing in it is known to be ours"
    assert_out_has "It holds:"
  else
    assert_rc 0
    assert_absent "$INST"
    assert_absent "$SB/root/var/db/hs-dhyve"
  fi
  t_end
  n=$((n + 1))
done

t_begin "host-remove: a file recorded before it was put in place, and not there yet, is skipped without a complaint"
setup_box
printf '14\n' >"$SB/failat"
printf 'kill\n' >"$SB/failmode"
answers "$ALLYES"
hs
rm -f "$SB/failat" "$SB/failmode" "$SB/cnt"
assert_file_has "$INST/install.manifest" "sha256 $(sha "$SB/bo/bin/bhyve") bin/bhyve"
answers "$YY"
hr --remove-state
assert_rc 0
assert_out_lacks "differs"
assert_absent "$INST"
t_end

t_begin "host-remove: a half-written file or any other leftover in an installed directory is named, with the command to run"
installed_box
printf 'half\n' >"$INST/bin/INS@leftover"
answers "$YY"
hr --remove-state
assert_rc 0
assert_out_has "$PFX/bin is not empty and holds: INS@leftover"
assert_out_has "rm $PFX/bin/INS@leftover"
assert_exists "$INST/install.manifest"
rm "$INST/bin/INS@leftover"
answers "$YY"
hr --remove-state
assert_rc 0
assert_absent "$INST"
t_end

t_begin "host-remove: a half-written manifest beside the real one is named, and after deleting it a rerun removes the prefix"
installed_box
printf 'half\n' >"$INST/INS@leftover"
answers "$YY"
hr --remove-state
assert_rc 0
assert_out_has "$PFX holds: INS@leftover"
assert_exists "$INST/install.manifest"
rm "$INST/INS@leftover"
answers "$YY"
hr --remove-state
assert_rc 0
assert_absent "$INST"
t_end

t_begin "host-setup: an upgrade over our own files keeps both hashes in the record until it ends, and removal still takes the file out"
setup_box
answers "$ALLYES"
hs
assert_rc 0
printf 'newer-bhyve-bytes\n' >"$SB/bo/bin/bhyve"
{
  printf 'compiler test\n'
  printf 'sha256 %s bhyve\nsha256 %s bhyvectl\nsha256 %s libvmmapi.so.7\nsha256 %s libuvmem.so.1\nsha256 %s vmm.ko\n' \
    "$(sha "$SB/bo/bin/bhyve")" "$(sha "$SB/bo/bin/bhyvectl")" "$(sha "$SB/bo/lib/libvmmapi.so.7")" "$(sha "$SB/bo/lib/libuvmem.so.1")" "$(sha "$SB/bo/bin/vmm.ko")"
} >"$SB/bo/build.manifest"
printf '5\n' >"$SB/failat"
printf 'kill\n' >"$SB/failmode"
answers "$ALLYES"
hs
rm -f "$SB/failat" "$SB/failmode" "$SB/cnt"
answers "$YY"
hr --remove-state
assert_rc 0
assert_out_lacks "differs"
assert_absent "$INST"
t_end
