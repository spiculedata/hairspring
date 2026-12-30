# shellcheck shell=sh
# shellcheck disable=SC2016
# Part "readme" of test-dhyve.sh: the root's check of the built files, as the README gives it, is run from the README itself
# (the lines between the root-check markers), so the page and the test cannot drift apart. Sourced.

README=$PKG/README.md
FILES="bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1"

# The block the README shows, without its fence lines.
readme_block() {
  awk '/<!-- root-check:begin -->/ { on = 1; next } /<!-- root-check:end -->/ { on = 0 } on && !/^```/ { print }' "$README"
}

# readme_case NAME: a sandbox with a source tree (pin), a "built" folder and a sha256 that works like FreeBSD's `sha256 -q`.
readme_case() {
  t_begin "$1"
  W=$SB/root-folder
  mkdir -p "$W/hairspring/packaging/dhyve" "$SB/user-build/bin" "$SB/user-build/lib"
  : >"$W/hairspring/packaging/dhyve/dhyve.pin"
  for f in $FILES; do
    printf 'content of %s\n' "$f" >"$SB/user-build/$f"
    h=$(shasum -a 256 "$SB/user-build/$f" | cut -d' ' -f1)
    printf 'BUILT %s %s\n' "$h" "${f##*/}" >>"$W/hairspring/packaging/dhyve/dhyve.pin"
  done
  printf 'record\n' >"$SB/user-build/build.manifest"
  cat >"$SB/bin/sha256" <<'SHIM'
#!/bin/sh
[ "$1" = -q ] && shift
[ -r "$1" ] || { echo "sha256: $1: No such file or directory" >&2; exit 1; }
shasum -a 256 "$1" | cut -d' ' -f1
SHIM
  chmod +x "$SB/bin/sha256"
  readme_block | sed "s|/home/NAME/hs/build|$SB/user-build|g; s|^tar -xzf hairspring-src.tar.gz\$|true|" >"$SB/block.sh"
}

readme_run() {
  RS=0
  (cd "$W" && PATH="$SB/bin:$TMP/real" "$TEST_SH" "$SB/block.sh") >"$SB/out" 2>&1 || RS=$?
}

# The same, but a block that does not end in ten seconds is stopped and marked.
readme_run_limited() {
  (cd "$W" && PATH="$SB/bin:$TMP/real" "$TEST_SH" "$SB/block.sh") >"$SB/out" 2>&1 &
  _pid=$!
  _n=0
  while kill -0 "$_pid" 2>/dev/null && [ "$_n" -lt 100 ]; do sleep 0.1; _n=$((_n + 1)); done
  if kill -0 "$_pid" 2>/dev/null; then : >"$SB/hung"; kill -KILL "$_pid" 2>/dev/null; fi
  wait "$_pid" 2>/dev/null
}

expect_line() { grep -qx "$1" "$SB/out" || fail_now "missing line: $1" "$(cat "$SB/out")"; }
expect_status() { [ "$RS" = "$1" ] || fail_now "the block ended with status $RS, not $1" "$(cat "$SB/out")"; }
expect_no_same_for() { ! grep -q "^SAME $1\$" "$SB/out" || fail_now "SAME for $1" "$(cat "$SB/out")"; }

readme_case "readme: the block is found and says what the page says"
[ -s "$SB/block.sh" ] || fail_now "no root-check block in the README"
grep -q 'All five lines must say `SAME`' "$README" || fail_now "the README no longer says all five must be SAME"
t_end

readme_case "readme: five good files say SAME and nothing else"
readme_run
for f in $FILES; do expect_line "SAME $f"; done
expect_line "CHECK PASSED"; expect_status 0
! grep -q 'DIFFERENT\|COPY FAILED\|CHECK FAILED' "$SB/out" || fail_now "unexpected failure line" "$(cat "$SB/out")"
[ "$(grep -c '^sha256 ' "$W/build/build.manifest")" = 5 ] || fail_now "build.manifest is not the five pin lines" "$(cat "$W/build/build.manifest")"
t_end

readme_case "readme: a changed file says DIFFERENT"
printf 'changed\n' >>"$SB/user-build/bin/vmm.ko"
readme_run
expect_line "DIFFERENT bin/vmm.ko"; expect_no_same_for bin/vmm.ko; expect_line "SAME bin/bhyve"
expect_status 1; ! grep -qx "CHECK PASSED" "$SB/out" || fail_now "CHECK PASSED after a difference"
grep -q "^CHECK FAILED" "$SB/out" || fail_now "no CHECK FAILED line" "$(cat "$SB/out")"
t_end

readme_case "readme: a missing BUILT line is never SAME"
grep -v ' bhyvectl$' "$W/hairspring/packaging/dhyve/dhyve.pin" >"$SB/pin.new" && mv "$SB/pin.new" "$W/hairspring/packaging/dhyve/dhyve.pin"
readme_run
expect_line "DIFFERENT bin/bhyvectl"; expect_no_same_for bin/bhyvectl
t_end

readme_case "readme: an empty pin gives no SAME at all, even for empty files"
: >"$W/hairspring/packaging/dhyve/dhyve.pin"
for f in $FILES; do : >"$SB/user-build/$f"; done
readme_run
! grep -q '^SAME' "$SB/out" || fail_now "SAME with no BUILT line" "$(cat "$SB/out")"
t_end

readme_case "readme: a file that cannot be copied, and a link to nothing, are not SAME"
rm "$SB/user-build/lib/libvmmapi.so.7"; ln -s /no/such/file "$SB/user-build/lib/libvmmapi.so.7"
rm "$SB/user-build/bin/bhyve"
readme_run
expect_status 1
expect_line "COPY FAILED lib/libvmmapi.so.7"; expect_line "DIFFERENT lib/libvmmapi.so.7"; expect_no_same_for lib/libvmmapi.so.7
expect_line "COPY FAILED bin/bhyve"; expect_line "DIFFERENT bin/bhyve"
t_end

readme_case "readme: no BUILT line and no file (empty equals empty) is not SAME"
: >"$W/hairspring/packaging/dhyve/dhyve.pin"
rm "$SB/user-build/bin/bhyve"
readme_run
expect_line "DIFFERENT bin/bhyve"; expect_no_same_for bin/bhyve
t_end

readme_case "readme: a build.manifest that is a link to a secret file is never read, and the record is the pin's"
printf 'TOPSECRET\n' >"$SB/secret"
rm "$SB/user-build/build.manifest"; ln -s "$SB/secret" "$SB/user-build/build.manifest"
readme_run
for f in $FILES; do expect_line "SAME $f"; done
! grep -rq TOPSECRET "$W" || fail_now "the secret reached root's folder"
want=$(awk '$3 == "vmm.ko" { print $2 }' "$W/hairspring/packaging/dhyve/dhyve.pin")
grep -qx "sha256 $want vmm.ko" "$W/build/build.manifest" || fail_now "vmm.ko line is not the pin's" "$(cat "$W/build/build.manifest")"
t_end

readme_case "readme: vmm.ko that is a FIFO does not hang root, and is not SAME"
rm "$SB/user-build/bin/vmm.ko"; mkfifo "$SB/user-build/bin/vmm.ko"
readme_run_limited
[ -f "$SB/hung" ] && fail_now "the block hung on a FIFO"
expect_line "COPY FAILED bin/vmm.ko"; expect_no_same_for bin/vmm.ko; expect_line "SAME bin/bhyve"
t_end

readme_case "readme: a file swapped for a good one right after it was copied is still DIFFERENT"
printf 'bad\n' >"$SB/user-build/bin/bhyve"
cat >"$SB/bin/cp" <<FAKECP
#!/bin/sh
$TMP/real/cp "\$1" "\$2" || exit \$?
case "\$1" in */bin/bhyve) printf 'content of bin/bhyve\n' >"\$1" ;; esac
FAKECP
chmod +x "$SB/bin/cp"
readme_run
expect_line "DIFFERENT bin/bhyve"; expect_no_same_for bin/bhyve
t_end

# The loader.conf block of step 7, run from the README on a stand-in file.
loader_block() {
  awk '/<!-- loader-conf:begin -->/ { on = 1; next } /<!-- loader-conf:end -->/ { on = 0 } on && !/^```/ { print }' "$README"
}
loader_case() {
  t_begin "$1"
  mkdir -p "$SB/boot"
  loader_block | sed "s|/boot/loader.conf|$SB/boot/loader.conf|g" >"$SB/loader.sh"
  [ -s "$SB/loader.sh" ] || fail_now "no loader-conf block in the README"
}
loader_run() { (cd "$SB" && "$TEST_SH" "$SB/loader.sh") >"$SB/out" 2>&1; }
setting_alone() { grep -qx 'hw.apic.x2apic_mode="1"' "$SB/boot/loader.conf" || fail_now "the setting is not alone on its line" "$(cat "$SB/boot/loader.conf")"; }

loader_case "loader: a file without a final newline keeps its last line apart from the setting"
printf 'kern.x="1"' >"$SB/boot/loader.conf"
loader_run
setting_alone
grep -qx 'kern.x="1"' "$SB/boot/loader.conf" || fail_now "the last line was joined to the setting" "$(cat "$SB/boot/loader.conf")"
[ "$(cat "$SB/boot/loader.conf.orig")" = 'kern.x="1"' ] || fail_now "the copy is not the original"
t_end

loader_case "loader: a file with a final newline gets the setting alone on its line"
printf 'kern.x="1"\n' >"$SB/boot/loader.conf"
loader_run
setting_alone
grep -qx 'kern.x="1"' "$SB/boot/loader.conf" || fail_now "the first line changed" "$(cat "$SB/boot/loader.conf")"
t_end

loader_case "loader: no file at all is made, with the setting alone on its line"
rm -f "$SB/boot/loader.conf" "$SB/boot/loader.conf.orig"
loader_run
setting_alone
[ ! -e "$SB/boot/loader.conf.orig" ] || fail_now "a copy of a file that was not there"
t_end

loader_case "loader: an earlier copy is not replaced"
printf 'old\n' >"$SB/boot/loader.conf.orig"; printf 'kern.x="1"\n' >"$SB/boot/loader.conf"
loader_run
[ "$(cat "$SB/boot/loader.conf.orig")" = old ] || fail_now "the earlier copy was replaced"
t_end

# The step 14 block, with a stand-in `hairspring`, from a fresh HOME.
loader_case "repeat: the seed form works in sh and the range is SEED..SEED+1"
H=$SB/home; mkdir -p "$H/hs/try" "$SB/bin"
printf 'dhyve input abc\n' >"$H/hs/try/step13.txt"; : >"$H/hs/env.sh"
printf '#!/bin/sh\necho "args: $*"\necho "dhyve input abc" >&2\n' >"$SB/bin/hairspring"; chmod +x "$SB/bin/hairspring"
awk '/<!-- repeat-seed:begin -->/ { on = 1; next } /<!-- repeat-seed:end -->/ { on = 0 } on && !/^```/ { print }' "$README" >"$SB/repeat.sh"
[ -s "$SB/repeat.sh" ] || fail_now "no repeat-seed block in the README"
(cd "$SB" && HOME=$H PATH="$SB/bin:$TMP/real:$PATH" "$TEST_SH" "$SB/repeat.sh") >"$SB/out" 2>&1 || fail_now "the block failed" "$(cat "$SB/out")"
grep -q -- '--seeds 1005..1006' "$H/hs/try/step14.txt" || fail_now "the range is not SEED..SEED+1" "$(cat "$H/hs/try/step14.txt")"
[ "$(grep -c '^dhyve input abc' "$SB/out")" = 3 ] || fail_now "the run line and two bare grep lines are expected" "$(cat "$SB/out")"
! grep -q 'step13.txt:' "$SB/out" || fail_now "grep printed file names" "$(cat "$SB/out")"
t_end
