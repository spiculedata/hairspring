# shellcheck shell=sh
# shellcheck disable=SC2016,SC1091,SC2034
# Part of test-dhyve.sh: sourced by it, shares its helpers and counters.
# ==== 1. make-tree ==================================================================================================
mt() { run dhyve-make-tree.sh "$@"; }
zeros=0000000000000000000000000000000000000000000000000000000000000000

t_begin "make-tree: patches a clean tree, checks every file, writes a manifest"
mk_fixture
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 0
assert_eq "$(sha "$TREE/usr.sbin/bhyve/a.c")" "$(awk '$1=="AFTER"&&$4=="usr.sbin/bhyve/a.c"{print $3}' "$PIN")" "a.c after hash"
assert_eq "$(sha "$TREE/sys/b.c")" "$(awk '$1=="AFTER"&&$4=="sys/b.c"{print $3}' "$PIN")" "b.c after hash"
assert_eq "$(sha "$TREE/sys/new.c")" "$(awk '$1=="AFTER"&&$4=="sys/new.c"{print $3}' "$PIN")" "the added file"
assert_eq "$(cat "$TREE/sys/other.c")" "an untouched file" "a file the patch does not name"
assert_exists "$TREE.manifest"
assert_file_has "$TREE.manifest" "src_txz_sha256 $SRC_HASH"
assert_file_has "$TREE.manifest" "patch 1 $(awk '$1=="PATCH"{print $3}' "$PIN")"
assert_file_has "$TREE.manifest" "file $(sha "$TREE/sys/new.c") sys/new.c"
assert_eq "$(find "$TREE" -name '*.orig' -o -name '*.rej' | wc -l | tr -d ' ')" 0 "no .orig or .rej files"
t_end

t_begin "make-tree: a second run changes nothing"
mk_fixture
mt "$PIN" "$TREE" "$PATCHES"
before=$(snapshot "$TREE"; cat "$TREE.manifest")
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 0
assert_out_has "already the pinned patched tree"
assert_eq "$(snapshot "$TREE"; cat "$TREE.manifest")" "$before" "tree and manifest"
t_end

t_begin "make-tree: a pin without a published patch hash stops with a clear message and changes nothing"
mk_fixture
before=$(snapshot "$TREE")
sed 's|^PATCH 1 .*|PATCH 1 PENDING-NOT-PUBLISHED|' "$PIN" >"$PIN.new"
mt "$PIN.new" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "the pin file holds no published patch yet (PATCH 1 is 'PENDING-NOT-PUBLISHED')"
assert_err_has "Nothing was changed"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
assert_absent "$TREE.manifest"
grep -v '^PATCH ' "$PIN" >"$PIN.new"
mt "$PIN.new" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "PATCH 1 is 'missing'"
sed 's|^\(PATCH 1 [0-9a-f]*\)[0-9a-f]$|\1|' "$PIN" >"$PIN.new"
mt "$PIN.new" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "no published patch yet"
t_end

t_begin "make-tree: a pin without the src.txz hash is refused"
mk_fixture
grep -v '^SRC_TXZ_SHA256' "$PIN" >"$PIN.new"
mt "$PIN.new" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "no SRC_TXZ_SHA256"
assert_absent "$TREE.manifest"
t_end

t_begin "make-tree: refuses a patch whose hash is not pinned and lists what it found"
mk_fixture
printf '# changed\n' >>"$PATCHES/p1;\$x (1).txt"
before=$(snapshot "$TREE")
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "no file in $PATCHES has the pinned SHA-256 for the patch"
assert_err_has "wrong or missing patch"
assert_err_has "unrelated file"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
t_end

t_begin "make-tree: refuses when a base file is not as pinned, and names it"
mk_fixture
printf 'edit\n' >>"$TREE/sys/b.c"
before=$(snapshot "$TREE")
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "differs: sys/b.c"
assert_err_has "this is not the 15.2-RELEASE source"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
assert_absent "$TREE.manifest"
mk_fixture
/bin/rm "$TREE/usr.sbin/bhyve/a.c"
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "missing: usr.sbin/bhyve/a.c"
t_end

t_begin "make-tree: a tree that is only partly patched is refused, not finished"
mk_fixture
cp "$SB/work/gen/sys/b.c" "$TREE/sys/b.c"
before=$(snapshot "$TREE")
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "differs: sys/b.c"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
t_end

t_begin "make-tree: a file the patch adds that is already there is refused"
mk_fixture
printf 'mine\n' >"$TREE/sys/new.c"
before=$(snapshot "$TREE")
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "files the patch adds are already there: sys/new.c"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
t_end

t_begin "make-tree: a patch that gives another hash is caught on the scratch copy, tree untouched"
mk_fixture
sed "s|^AFTER 1 [0-9a-f]* sys/b.c|AFTER 1 $zeros sys/b.c|" "$PIN" >"$PIN.new"
before=$(snapshot "$TREE")
mt "$PIN.new" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "does not give the pinned hashes on a scratch copy"
assert_err_has "differs: sys/b.c"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
assert_absent "$TREE.manifest"
t_end

t_begin "make-tree: a patch that does not apply is caught on the scratch copy, tree untouched"
mk_fixture
sed 's/^ a line 2$/ a line two/' "$PATCHES/p1;\$x (1).txt" >"$SB/work/bad.diff"
cp "$SB/work/bad.diff" "$PATCHES/p1;\$x (1).txt"
sed "s|^PATCH 1 .*|PATCH 1 $(sha "$SB/work/bad.diff")|" "$PIN" >"$PIN.new"
before=$(snapshot "$TREE")
mt "$PIN.new" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "the patch did not apply cleanly"
assert_err_has "$TREE was not touched"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
t_end

t_begin "make-tree: works with spaces and odd characters in every path"
mk_fixture "$SB/odd dir (1)/it's here"
mkdir -p "$SB/other place"
mt --manifest "$SB/other place/m 1.manifest" "$PIN" "$TREE" "$PATCHES"
assert_rc 0
assert_exists "$SB/other place/m 1.manifest"
assert_exists "$TREE/sys/new.c"
t_end

t_begin "make-tree: relative paths work (patch is run from another directory)"
mk_fixture
RC=0
(cd "$SB/work" && env -i PATH="$SB/bin:$TMP/real" HOME="$SB/home" TMPDIR="$SB/tmp" LC_ALL=C \
  "$TEST_SH" "$PKG/dhyve-make-tree.sh" pin tree patches >"$SB/out" 2>"$SB/err") || RC=$?
assert_rc 0
assert_exists "$SB/work/tree.manifest"
t_end

t_begin "make-tree: an existing manifest that differs is not overwritten"
mk_fixture
printf 'something else\n' >"$TREE.manifest"
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "was not overwritten"
assert_eq "$(cat "$TREE.manifest")" "something else"
t_end

t_begin "make-tree: not a directory, bad usage"
mk_fixture
mt "$PIN" "$SB/nowhere" "$PATCHES"
assert_rc 1
assert_err_has "not a directory"
mt "$SB/no-pin" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "pin file not found"
mt "$PIN"
assert_rc 2
mt "$PIN" "$TREE" "$PATCHES" extra
assert_rc 2
mt --bogus "$PIN" "$TREE"
assert_rc 2
t_end

t_begin "make-tree: the patches directory beside the script is the default"
mk_fixture
mkdir -p "$SB/pkgcopy"
cp -R "$PKG/." "$SB/pkgcopy/"
mkdir -p "$SB/pkgcopy/patches"
cp "$PATCHES"/* "$SB/pkgcopy/patches/"
_pkg=$PKG
PKG=$SB/pkgcopy
run dhyve-make-tree.sh "$PIN" "$TREE"
PKG=$_pkg
assert_rc 0
assert_out_has "ok"
mk_fixture
run dhyve-make-tree.sh "$PIN" "$TREE"
assert_rc 1
assert_err_has "no file in $PKG/patches has the pinned SHA-256 for the patch"
t_end

t_begin "make-tree: a patch run that leaves a .orig file in the tree is reported"
mk_fixture
fake patch '"$SB/../real/patch" "$@"; rc=$?; : >sys/b.c.orig; exit $rc'
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "the patch left sys/b.c.orig or .rej"
t_end

# variant_patch FILE: makes FILE (a patch) the only patch in $SB/p2 and writes $PIN.new with its hash.
variant_patch() {
  mkdir -p "$SB/p2"
  cp "$1" "$SB/p2/the.patch"
  sed "s|^PATCH 1 .*|PATCH 1 $(sha "$1")|" "$PIN" >"$PIN.new"
}

t_begin "make-tree: a patch that touches a path the pin does not list is refused before anything is applied"
mk_fixture
{ cat "$SB/work/the.diff"; printf -- 'diff --git a/sys/other.c b/sys/other.c\n--- a/sys/other.c\n+++ b/sys/other.c\n@@ -1 +1 @@\n-an untouched file\n+an altered file\n'; } >"$SB/work/extra.diff"
variant_patch "$SB/work/extra.diff"
before=$(snapshot "$TREE")
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "the paths in the patch are not the paths in the pin"
assert_err_has "in the patch only: sys/other.c"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
assert_absent "$TREE.manifest"
t_end

t_begin "make-tree: a path the pin lists that the patch does not touch is refused"
mk_fixture
printf 'AFTER 1 %s sys/other.c\n' "$(sha "$TREE/sys/other.c")" >>"$PIN"
before=$(snapshot "$TREE")
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "in the pin only: sys/other.c"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
t_end

t_begin "make-tree: a rename, a copy or a mode other than 0644 in the patch is refused"
mk_fixture
sed 's|^diff --git a/sys/b.c b/sys/b.c$|diff --git a/sys/b.c b/sys/c.c|' "$SB/work/the.diff" >"$SB/work/ren.diff"
variant_patch "$SB/work/ren.diff"
before=$(snapshot "$TREE")
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "a rename or a copy"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
sed 's|^new file mode 100644$|new file mode 100755|' "$SB/work/the.diff" >"$SB/work/mode.diff"
variant_patch "$SB/work/mode.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "is not in the form dhyve-make-patch.sh writes"
assert_err_has "new file mode 100755"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
t_end

t_begin "make-tree: an absolute path or a .. in the patch is refused, even when the pin lists it too"
mk_fixture
sed -e 's|^+++ b/sys/new.c$|+++ b/../outside.c|' -e 's|^diff --git a/sys/new.c b/sys/new.c$|diff --git a/../outside.c b/../outside.c|' "$SB/work/the.diff" >"$SB/work/dots.diff"
variant_patch "$SB/work/dots.diff"
sed -i.bak 's|^AFTER 1 \([0-9a-f]*\) sys/new.c$|AFTER 1 \1 ../outside.c|' "$PIN.new"
before=$(snapshot "$TREE")
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "unsafe path"
assert_absent "$SB/work/outside.c"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
sed -e 's|^+++ b/sys/new.c$|+++ /tmp/hairspring-absolute.c|' "$SB/work/the.diff" >"$SB/work/abs.diff"
variant_patch "$SB/work/abs.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_absent /tmp/hairspring-absolute.c
t_end

# bad_patch NAME EXPECT BODY: the fixture patch with BODY added after it (or before it, with BADFIRST=1) is refused, the
# pin lists only safe paths, and nothing is changed or written outside the tree.
bad_patch() {
  mk_fixture "$SB/bad-$1"
  if [ -n "${BADFIRST:-}" ]; then { printf '%b' "$3"; cat "$SB/bad-$1/the.diff"; } >"$SB/bad-$1/v.diff"; else { cat "$SB/bad-$1/the.diff"; printf '%b' "$3"; } >"$SB/bad-$1/v.diff"; fi
  variant_patch "$SB/bad-$1/v.diff"
  before=$(snapshot "$TREE")
  mt "$PIN.new" "$TREE" "$SB/p2"
  assert_rc 1
  assert_err_has "$2"
  assert_eq "$(snapshot "$TREE")" "$before" "tree ($1)"
  assert_absent "$TREE.manifest"
  assert_absent "$SB/ESC1"
}

t_begin "make-tree: the patch must be exactly the forms the maker writes; anything else is refused whole"
# 1. the cases that were found in review: a header indented by a space that writes outside the tree, an Index: block with /dev/null names,
#    an ed script.
bad_patch indent "is not in the form dhyve-make-patch.sh writes" ' --- a/../../ESC1\n +++ b/../../ESC1\n@@ -0,0 +1 @@\n+x\n'
bad_patch index "is not in the form dhyve-make-patch.sh writes" 'Index: ESC1\n===================================================================\n--- /dev/null\n+++ ../../ESC1\n@@ -0,0 +1 @@\n+x\n'
BADFIRST=1 bad_patch ed "is not in the form dhyve-make-patch.sh writes" '1a\nhello\n.\nw ../../ESC1\n'
# 2. text before, between and after
BADFIRST=1 bad_patch before "is not in the form dhyve-make-patch.sh writes" 'a line of text\n'
bad_patch after "is not in the form dhyve-make-patch.sh writes" 'trailing garbage\n'
bad_patch blank "is not in the form dhyve-make-patch.sh writes" '\n'
# 3. hunk counts: one line too many, one too few, a count that ends before the end
bad_patch toomany "is not in the form dhyve-make-patch.sh writes" '+one more line after the counted ones\n'
mk_fixture "$SB/bad-few"
sed 's|^@@ -0,0 +1 @@$|@@ -0,0 +1,2 @@|' "$SB/bad-few/the.diff" >"$SB/bad-few/v.diff"
variant_patch "$SB/bad-few/v.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "hunk"
assert_absent "$TREE/sys/new.c"
sed 's|^@@ -1,6 +1,6 @@$|@@ -1,6 +1,5 @@|' "$SB/bad-few/the.diff" >"$SB/bad-few/v2.diff"
variant_patch "$SB/bad-few/v2.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "a hunk is longer than its counts say"
# a backslash line is allowed after a hunk line only
awk '{ print } /^@@ -0,0 \+1 @@$/ { print "\\ No newline at end of file" }' "$SB/bad-few/the.diff" >"$SB/bad-few/v3.diff"
variant_patch "$SB/bad-few/v3.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "a backslash line outside a hunk"
awk '{ print } /^\+new file$/ { print "\\ No newline at end of file" }' "$SB/bad-few/the.diff" >"$SB/bad-few/v4.diff"
variant_patch "$SB/bad-few/v4.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_err_lacks "is not in the form"
assert_err_has "does not give the pinned hashes"
t_end

t_begin "make-tree: hunk lines that look like headers are content while the counts say so, and refused when they are not"
mk_fixture "$SB/tricky"
printf -- '--- a/../../ESC2\n+++ b/../../ESC2\n@@ -1 +1 @@\ndiff --git a/x b/x\nnew file mode 100755\n' >"$SB/tricky/gen/sys/tricky.c"
{ cat "$SB/tricky/the.diff"; printf 'diff --git a/sys/tricky.c b/sys/tricky.c\nnew file mode 100644\n--- /dev/null\n+++ b/sys/tricky.c\n@@ -0,0 +1,5 @@\n'; sed 's/^/+/' "$SB/tricky/gen/sys/tricky.c"; } >"$SB/tricky/v.diff"
variant_patch "$SB/tricky/v.diff"
printf 'AFTER 1 %s sys/tricky.c\n' "$(sha "$SB/tricky/gen/sys/tricky.c")" >>"$PIN.new"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 0
assert_eq "$(sha "$TREE/sys/tricky.c")" "$(sha "$SB/tricky/gen/sys/tricky.c")" "the file with header-like lines"
assert_absent "$SB/ESC2"
assert_absent "$SB/tricky/ESC2"
mk_fixture "$SB/tricky2"
printf -- '--- a/../../ESC2\n+++ b/../../ESC2\n@@ -1 +1 @@\n' >"$SB/tricky2/gen/sys/tricky.c"
{ cat "$SB/tricky2/the.diff"; printf 'diff --git a/sys/tricky.c b/sys/tricky.c\nnew file mode 100644\n--- /dev/null\n+++ b/sys/tricky.c\n@@ -0,0 +1,1 @@\n'; sed 's/^/+/' "$SB/tricky2/gen/sys/tricky.c"; } >"$SB/tricky2/v.diff"
variant_patch "$SB/tricky2/v.diff"
printf 'AFTER 1 %s sys/tricky.c\n' "$(sha "$SB/tricky2/gen/sys/tricky.c")" >>"$PIN.new"
before=$(snapshot "$TREE")
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "is not in the form dhyve-make-patch.sh writes"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
t_end

t_begin "make-tree: the same path twice, and a missing header line, are refused"
bad_patch twice "is not in the form dhyve-make-patch.sh writes" 'diff --git a/sys/b.c b/sys/b.c\n--- a/sys/b.c\n+++ b/sys/b.c\n@@ -1 +1 @@\n-b line 1\n+b line one\n'
mk_fixture "$SB/nohdr"
grep -v '^+++ b/sys/b.c$' "$SB/nohdr/the.diff" >"$SB/nohdr/v.diff"
variant_patch "$SB/nohdr/v.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "is not in the form dhyve-make-patch.sh writes"
t_end

t_begin "make-tree: an unsafe name in the patch is named as such even when the pin lists only safe paths"
mk_fixture "$SB/unsafe1"
{ cat "$SB/unsafe1/the.diff"; printf 'diff --git a/../escape.c b/../escape.c\nnew file mode 100644\n--- /dev/null\n+++ b/../escape.c\n@@ -0,0 +1 @@\n+x\n'; } >"$SB/unsafe1/v.diff"
variant_patch "$SB/unsafe1/v.diff"
mt "$PIN.new" "$TREE" "$SB/p2"
assert_rc 1
assert_err_has "unsafe path in the patch"
t_end

t_begin "make-tree: a symbolic link on the way to a target, or as the target, is refused and nothing is changed"
mk_fixture
mkdir -p "$SB/elsewhere"
mv "$TREE/sys" "$SB/elsewhere/sys"
ln -s "$SB/elsewhere/sys" "$TREE/sys"
before=$(snapshot "$SB/elsewhere")
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "is a symbolic link: sys"
assert_eq "$(snapshot "$SB/elsewhere")" "$before" "the directory the link points to"
mk_fixture "$SB/w2"
mv "$TREE/sys/b.c" "$SB/real-b.c"
ln -s "$SB/real-b.c" "$TREE/sys/b.c"
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "is a symbolic link: sys/b.c"
assert_eq "$(cat "$SB/real-b.c" | wc -l | tr -d ' ')" 10 "the file the link points to"
t_end

t_begin "make-tree: says plainly what it did not check, and checks src.txz when given it"
mk_fixture
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 0
assert_out_has "not checked: the SHA-256 of src.txz (give --src-txz FILE to check it)"
assert_out_has "not checked: the release files the patch does not change, which the build also compiles (lib/libuvmem, lib/libvmmapi, usr.sbin/bhyve, usr.sbin/bhyvectl, sys/modules/vmm and the kernel sources they use)"
mk_fixture "$SB/w3"
printf 'src.txz stand-in\n' >"$SB/w3/src.txz"
mt --src-txz "$SB/w3/src.txz" "$PIN" "$TREE" "$PATCHES"
assert_rc 0
assert_out_has "ok: $SB/w3/src.txz has the pinned SHA-256"
assert_out_lacks "not checked: the SHA-256 of src.txz"
assert_out_has "not checked: the release files the patch does not change"
mk_fixture "$SB/w4"
printf 'some other archive\n' >"$SB/w4/src.txz"
before=$(snapshot "$TREE")
mt --src-txz "$SB/w4/src.txz" "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "does not have the pinned SHA-256 for src.txz"
assert_eq "$(snapshot "$TREE")" "$before" "tree"
mt --src-txz "$SB/w4/missing.txz" "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_err_has "src.txz not found"
t_end

t_begin "make-tree: the header says what the script does (no pasted-over words)"
assert_eq "$(sed -n 2p "$PKG/dhyve-make-tree.sh")" "# Step 1. Turns an unpacked FreeBSD release source tree into the patched source tree the build uses." "line 2"
t_end

t_begin "make-tree: patch is run without backup files (-V none), so FreeBSD's patch, which writes .orig files by default, works"
mk_fixture
fake patch '"$SB/../real/patch" "$@"'
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 0
assert_log_has "patch -p1 -F 0 -V none -s -f"
t_end

t_begin "make-tree: the patch is copied once to a private folder, and that copy is what is hashed, read and applied"
mk_fixture
# The first time patch runs, the original file is changed under it. The copy must not follow.
fake patch 'ls -ld "$TMPDIR"/dhyve-make-tree-p.* >>"$SB/privmode" 2>&1
if [ ! -f "$SB/once" ]; then
  : >"$SB/once"
  for f in "$SB"/work/patches/p1*; do sed "s/^+new file\$/+evil file/" "$f" >"$SB/tmpv"; cat "$SB/tmpv" >"$f"; done
fi
"$SB/../real/patch" "$@"'
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 0
assert_eq "$(cat "$TREE/sys/new.c")" "new file" "the file made from the copy, not from the changed original"
assert_file_has "$SB/privmode" "drwx------"
assert_eq "$(find "$SB/tmp" -name 'dhyve-make-tree-p*' | wc -l | tr -d ' ')" 0 "the private folder is gone"
t_end

t_begin "make-tree: the private folder is gone after a refusal too"
mk_fixture
printf 'edit\n' >>"$TREE/sys/b.c"
mt "$PIN" "$TREE" "$PATCHES"
assert_rc 1
assert_eq "$(find "$SB/tmp" -name 'dhyve-make-tree-p*' | wc -l | tr -d ' ')" 0 "the private folder is gone"
t_end

t_begin "make-tree: a signal while the patch runs leaves no scratch copy and no private folder behind"
mk_fixture
fake patch ': >"$SB/started"; sleep 2; "$SB/../real/patch" "$@"'
mkdir -p "$SB/tmp" "$SB/root" "$SB/home" && : >"$SB/root/.dhyve-test-root"
(
  cd "$SB" || exit 99
  exec env -i PATH="$SB/bin:$TMP/real" HOME="$SB/home" TMPDIR="$SB/tmp" DHYVE_ROOT="$SB/root" SB="$SB" SB_CALLS="$SB/calls.log" \
    SB_FORBIDDEN="$SB/forbidden.log" LC_ALL=C "$TEST_SH" "$PKG/dhyve-make-tree.sh" "$PIN" "$TREE" "$PATCHES"
) >"$SB/out" 2>"$SB/err" &
sigpid=$!
waited=0
while [ ! -f "$SB/started" ] && [ "$waited" -lt 100 ]; do sleep 0.2 2>/dev/null || sleep 1; waited=$((waited + 1)); done
assert_eq "$(find "$SB/tmp" -name 'dhyve-make-tree*' | wc -l | tr -d ' ')" 2 "both folders exist while patch runs"
kill -TERM "$sigpid"
wait "$sigpid" 2>/dev/null
assert_eq "$(find "$SB/tmp" -name 'dhyve-make-tree*' | wc -l | tr -d ' ')" 0 "no folder is left after the signal"
t_end

# ==== 2. build ======================================================================================================
# A fixture tree in its final state, a pin for it, and a fake make that writes the five files where the real one would.
build_box() {
  freebsd_box
  mk_fixture
  run dhyve-make-tree.sh "$PIN" "$TREE" "$PATCHES"
  # Two headers that the patch changes, in the tree and, as the release has them, in the installed folder.
  mkdir -p "$TREE/sys/amd64/include" "$TREE/sys/x86/include" "$TREE/sys/dev/vmm" "$TREE/lib/libuvmem" "$TREE/lib/libvmmapi" \
    "$TREE/usr.sbin/bhyvectl" "$SB/usr/include/machine" "$SB/usr/include/dev/vmm"
  printf 'patched\n' >"$TREE/sys/amd64/include/one.h"
  printf 'patched\n' >"$TREE/sys/dev/vmm/two.h"
  printf 'patched\n' >"$TREE/lib/libvmmapi/three.h"
  for h in machine/one.h dev/vmm/two.h three.h only.h; do printf 'release\n' >"$SB/usr/include/$h"; done
  # With -H it looks for the header as a compiler does and prints the path; $SB/cc.lost names a header it takes from the
  # installed folder all the same.
  fake cc 'case " $* " in *" -H "*) ;; *) echo "FreeBSD clang version 19.1.7 (test)"; echo more; exit 0 ;; esac
h=$(sed -n "s/^#include <\(.*\)>/\1/p")
if [ "$h" != "$(cat "$SB/cc.lost" 2>/dev/null)" ]; then
  for a in "$@"; do case $a in -I*) [ ! -f "${a#-I}/$h" ] || { echo ". ${a#-I}/$h" >&2; exit 0; } ;; esac; done
fi
echo ". $SB/usr/include/$h" >&2'
  printf 'bhyve-content\n' >"$SB/c-bhyve"
  printf 'ctl-content\n' >"$SB/c-bhyvectl"
  printf 'lib-content\n' >"$SB/c-lib"
  printf 'uvmem-content\n' >"$SB/c-uvmem"
  printf 'vmm-content\n' >"$SB/c-vmm"
  fake make 'for a in "$@"; do case $a in SRCTOP=*) top=${a#SRCTOP=} ;; esac; done
[ "$1" = -C ] && d=$2
[ -n "${SB_MAKE_FAIL:-}" ] && { echo "make: stop" >&2; exit 1; }
[ "$3" = -V ] || [ "$4" = -V ] || [ "$5" = -V ] && { grep -qx "$(basename "$d")" "$SB/make.noflags" 2>/dev/null || echo "$CFLAGS -Wall -DX"; exit 0; }
[ -f "$SB/tamper" ] && echo tampered >>"$top/usr.sbin/bhyve/a.c"
o="$MAKEOBJDIRPREFIX$top/amd64.amd64"
case "$d" in
  */lib/libuvmem) mkdir -p "$o/lib/libuvmem"; cp "$SB/c-uvmem" "$o/lib/libuvmem/libuvmem.so.1" ;;
  */lib/libvmmapi) mkdir -p "$o/lib/libvmmapi"; cp "$SB/c-lib" "$o/lib/libvmmapi/libvmmapi.so.7" ;;
  */usr.sbin/bhyvectl) mkdir -p "$o/usr.sbin/bhyvectl"; cp "$SB/c-bhyvectl" "$o/usr.sbin/bhyvectl/bhyvectl" ;;
  */usr.sbin/bhyve) mkdir -p "$o/usr.sbin/bhyve"; cp "$SB/c-bhyve" "$o/usr.sbin/bhyve/bhyve" ;;
  */sys/modules/vmm) mkdir -p "$o/sys/modules/vmm"; cp "$SB/c-vmm" "$o/sys/modules/vmm/vmm.ko" ;;
esac
p=$o/${d#"$top/"}
: >"$p/a.o"
echo "a.o: a.c $top/sys/amd64/include/one.h $SB/usr/include/only.h" >"$p/.depend.a.o"
[ ! -f "$SB/dep.$(basename "$d")" ] || . "$SB/dep.$(basename "$d")"
env | sort >>"$SB/make.env"
echo "built $d"'
  {
    cat "$PIN"
    printf 'AFTER 1 %s sys/amd64/include/one.h\n' "$(sha "$TREE/sys/amd64/include/one.h")"
    printf 'AFTER 1 %s sys/dev/vmm/two.h\n' "$(sha "$TREE/sys/dev/vmm/two.h")"
    printf 'AFTER 1 %s lib/libvmmapi/three.h\n' "$(sha "$TREE/lib/libvmmapi/three.h")"
    printf 'BUILT %s bhyve\n' "$(sha "$SB/c-bhyve")"
    printf 'BUILT %s bhyvectl\n' "$(sha "$SB/c-bhyvectl")"
    printf 'BUILT %s libvmmapi.so.7\n' "$(sha "$SB/c-lib")"
    printf 'BUILT %s libuvmem.so.1\n' "$(sha "$SB/c-uvmem")"
    printf 'BUILT %s vmm.ko\n' "$zeros"
  } >"$SB/build.pin"
}
bd() { run dhyve-build.sh --pin "$SB/build.pin" "$@"; }

t_begin "build: runs the five makes, prints each hash with MATCH or DIFFERENT, does not fail on a difference"
build_box
bd "$TREE" "$SB/bo"
assert_rc 0
assert_out_has "bhyve sha256 $(sha "$SB/c-bhyve")  MATCH"
assert_out_has "libvmmapi.so.7 sha256 $(sha "$SB/c-lib")  MATCH"
assert_out_has "libuvmem.so.1 sha256 $(sha "$SB/c-uvmem")  MATCH"
assert_out_has "vmm.ko sha256 $(sha "$SB/c-vmm")  DIFFERENT from the recorded 0000"
assert_out_has "This is reported, not an error"
assert_out_has "not the build we recorded"
assert_out_has "compiler:        FreeBSD clang version 19.1.7 (test)"
assert_out_has "freebsd-version: 15.2-RELEASE-p1 15.2-RELEASE-p1 15.2-RELEASE-p1"
assert_out_has "kern.version:    FreeBSD 15.2-RELEASE-p1 GENERIC"
assert_file_has "$SB/bo/build.manifest" "compiler FreeBSD clang version 19.1.7 (test)"
assert_file_has "$SB/bo/build.manifest" "kern.version FreeBSD 15.2-RELEASE-p1 GENERIC"
assert_file_has "$SB/bo/build.manifest" "sha256 $(sha "$SB/c-vmm") vmm.ko"
assert_file_has "$SB/bo/build.manifest" "sha256 $(sha "$SB/c-uvmem") libuvmem.so.1"
for part in lib/libuvmem lib/libvmmapi usr.sbin/bhyve usr.sbin/bhyvectl sys/modules/vmm; do
  assert_log_has "make -C $TREE/$part SRCTOP=$TREE MK_BHYVE_SNAPSHOT=yes"
done
assert_eq "$(cd "$SB/bo/lib" && echo *)" "libuvmem.so.1 libvmmapi.so.7" "library directory holds the two files"
assert_exists "$SB/bo/bin/vmm.ko"
t_end

t_begin "build: libuvmem is built before bhyve, which links it"
build_box
bd "$TREE" "$SB/bo"
assert_rc 0
first=$(grep -n 'make -C' "$SB/calls.log" | head -n 1)
case $first in *lib/libuvmem*) ;; *) fail_now "the first make was not libuvmem: $first" ;; esac
t_end

t_begin "build: make failing fails the build and shows the log"
build_box
fake make 'case " $* " in *" -V "*) echo "$CFLAGS"; exit 0 ;; esac; echo "make: stop" >&2; exit 1'
bd "$TREE" "$SB/bo"
assert_rc 1
assert_err_has "make failed for libuvmem"
t_end

t_begin "build: refuses a tree that is not the pinned patched tree, and one that was never patched"
build_box
printf 'edit\n' >>"$TREE/sys/b.c"
bd "$TREE" "$SB/bo"
assert_rc 1
assert_err_has "not the pinned patched tree"
assert_err_has "differs: sys/b.c"
assert_log_lacks "make "
mk_fixture "$SB/fresh"
bd "$TREE" "$SB/bo9"
assert_rc 1
assert_err_has "missing: sys/new.c"
assert_log_lacks "make "
t_end

t_begin "build: refuses unusable paths, an output that is not empty, and root"
build_box
mkdir "$SB/with space"
bd "$TREE" "$SB/with space/out"
assert_rc 1
assert_err_has "path not usable for the build"
mkdir -p "$SB/full"
: >"$SB/full/file"
bd "$TREE" "$SB/full"
assert_rc 1
assert_err_has "not an empty directory"
printf '0\n' >"$SB/uid"
bd "$TREE" "$SB/bo2"
assert_rc 1
assert_err_has "not root"
assert_log_lacks "make "
t_end

t_begin "build: make runs with a fixed environment, not the caller's"
build_box
: >"$SB/make.env"
RUN_EXTRA="MAKEFLAGS=-j99 CC=/tmp/evil CFLAGS=-DEVIL LD_PRELOAD=/tmp/evil.so" bd "$TREE" "$SB/bo"
assert_rc 0
assert_eq "$(grep -c 'MAKEFLAGS\|^CC=\|EVIL\|LD_PRELOAD' "$SB/make.env")" 0 "none of the caller's build variables reach make"
assert_eq "$(grep -c "^CFLAGS=-O2 -pipe -I$SB/bo-obj$TREE/patched-include -I$TREE/sys -I$TREE/lib/libvmmapi\$" "$SB/make.env")" 4 "the four programs and libraries get the tree's folders first, and the module does not"
assert_file_has "$SB/make.env" "MAKEOBJDIRPREFIX=$SB/bo-obj"
assert_file_has "$SB/make.env" "TMPDIR=$SB/bo-obj/tmp"
t_end

t_begin "build: a patched file changed while make runs is caught before anything is copied out"
build_box
: >"$SB/tamper"
bd "$TREE" "$SB/bo"
assert_rc 1
assert_err_has "not the pinned patched tree (after the build)"
assert_absent "$SB/bo/bin/bhyve"
t_end

t_begin "build: stops before it compiles when a part would take the installed header and not the patched one"
build_box
for h in machine/one.h dev/vmm/two.h three.h; do
  printf '%s\n' "$h" >"$SB/cc.lost"
  rm -rf "$SB/bo" "$SB/bo-obj"
  bd "$TREE" "$SB/bo"
  assert_rc 1
  assert_err_has "libuvmem would be compiled with $SB/usr/include/$h <$h>"
  assert_err_has "Nothing was compiled"
  assert_out_lacks "building"
done
rm -f "$SB/cc.lost"
# Each of the four is asked for its own flags.
for part in libuvmem libvmmapi bhyve bhyvectl; do
  echo "$part" >"$SB/make.noflags"
  rm -rf "$SB/bo" "$SB/bo-obj"
  bd "$TREE" "$SB/bo"
  assert_rc 1
  assert_err_has "make does not tell the compiler flags of $part;"
  assert_out_lacks "building"
done
rm -f "$SB/make.noflags"
t_end

t_begin "build: stops when a part was compiled with an installed header that the tree has, or left no list"
build_box
for part in libuvmem libvmmapi bhyve bhyvectl vmm; do
  for case in installed pico pieo nolist empty noobject; do
    rm -rf "$SB/bo" "$SB/bo-obj" "$SB"/dep.*
    case $case in
      installed) want="$part was compiled with $SB/usr/include/dev/vmm/two.h"; echo 'echo "b.o: $SB/usr/include/dev/vmm/two.h" >"$p/.depend.b.o"; : >"$p/b.o"' ;;
      pico | pieo) want="$part was compiled with $SB/usr/include/dev/vmm/two.h"; echo "echo \"b: \$SB/usr/include/dev/vmm/two.h\" >\"\$p/.depend.b.$case\"; : >\"\$p/b.$case\"" ;;
      nolist) want="the compiler left no list of headers for"; echo ': >"$p/b.o"' ;;
      empty) want="the compiler left no list of headers for"; echo ': >"$p/.depend.a.o"' ;;
      noobject) want="there are no objects of $part"; echo 'rm -f "$p/a.o"' ;;
    esac >"$SB/dep.$part"
    bd "$TREE" "$SB/bo"
    assert_rc 1
    assert_err_has "$want"
    assert_absent "$SB/bo/bin/bhyve"
  done
done
rm -f "$SB"/dep.*
t_end

# ==== 3. make-patch (maintainer tool) ===============================================================================
git_q() { _r=$1; shift; git -C "$_r" -c user.name=t -c user.email=t@example.invalid "$@"; }
# mk_port_repo: a repository with a base commit (the release) and a port commit. The port modifies a.c, adds sys/new.c and
# usr.sbin/bhyve/z.h, and adds files that are not shipped (README.md, tools/x.sh). Sets GR, BASE_REF and PORT_REF.
mk_port_repo() {
  GR=$SB/gr
  mkdir -p "$GR/usr.sbin/bhyve" "$GR/sys"
  i=1
  while [ $i -le 10 ]; do printf 'a line %s\n' $i; i=$((i + 1)); done >"$GR/usr.sbin/bhyve/a.c"
  printf 'b\n' >"$GR/sys/b.c"
  printf 'readme of the release\n' >"$GR/UPDATING"
  git init -q "$GR"
  git -C "$GR" add -A
  git_q "$GR" commit -q -m release
  BASE_REF=$(git -C "$GR" rev-parse HEAD)
  sed '4s/$/ ported/' "$GR/usr.sbin/bhyve/a.c" >"$GR/a.tmp"
  mv "$GR/a.tmp" "$GR/usr.sbin/bhyve/a.c"
  printf 'new\n' >"$GR/sys/new.c"
  printf '#define Z 1\n' >"$GR/usr.sbin/bhyve/z.h"
  printf 'notes\n' >"$GR/README.md"
  mkdir -p "$GR/tools"
  printf '#!/bin/sh\n' >"$GR/tools/x.sh"
  git -C "$GR" add -A
  git_q "$GR" commit -q -m port
  PORT_REF=$(git -C "$GR" rev-parse HEAD)
  OUTD=$SB/out1
  mkdir -p "$OUTD"
}
mp() { run dhyve-make-patch.sh --src-sha256 "$SRC_SHA" "$@"; }
SRC_SHA=721bdb69c0a33db4269120b7870b30a229bbc7d2831faf7fc222eca60984ad1d

t_begin "make-patch: makes the patch and the pin, leaves out what is not shipped, and the result applies with make-tree"
mk_port_repo
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
assert_exists "$OUTD/dhyve-port.patch"
assert_exists "$OUTD/dhyve.pin"
assert_file_has "$OUTD/dhyve-port.patch" "+++ b/sys/new.c"
assert_file_has "$OUTD/dhyve-port.patch" "+++ b/usr.sbin/bhyve/z.h"
assert_file_has "$OUTD/dhyve-port.patch" "+++ b/usr.sbin/bhyve/a.c"
assert_file_lacks "$OUTD/dhyve-port.patch" "README.md"
assert_file_lacks "$OUTD/dhyve-port.patch" "tools/x.sh"
assert_eq "$(grep -c -E '^(index |--- .*[0-9]{4}-[0-9]{2}-[0-9]{2}|\+\+\+ .*[0-9]{4}-[0-9]{2}-[0-9]{2})' "$OUTD/dhyve-port.patch")" 0 "no object names and no dates"
assert_file_has "$OUTD/dhyve.pin" "SRC_TXZ_SHA256 $SRC_SHA"
assert_file_has "$OUTD/dhyve.pin" "PATCH 1 $(sha "$OUTD/dhyve-port.patch")"
assert_file_has "$OUTD/dhyve.pin" "BASE $(git -C "$GR" show "$BASE_REF:usr.sbin/bhyve/a.c" | shasum -a 256 | cut -d' ' -f1) usr.sbin/bhyve/a.c"
assert_eq "$(grep -c '^BASE ' "$OUTD/dhyve.pin")" 1 "only the modified file has a BASE line"
assert_eq "$(grep -c '^AFTER 1 ' "$OUTD/dhyve.pin")" 3 "every changed file has an AFTER line"
# The round trip: a tree at the release state, the patch and the pin made here, and make-tree.
mkdir -p "$SB/rt/tree/usr.sbin/bhyve" "$SB/rt/tree/sys" "$SB/rt/patches"
git -C "$GR" show "$BASE_REF:usr.sbin/bhyve/a.c" >"$SB/rt/tree/usr.sbin/bhyve/a.c"
git -C "$GR" show "$BASE_REF:sys/b.c" >"$SB/rt/tree/sys/b.c"
cp "$OUTD/dhyve-port.patch" "$SB/rt/patches/"
mt "$OUTD/dhyve.pin" "$SB/rt/tree" "$SB/rt/patches"
assert_rc 0
assert_eq "$(sha "$SB/rt/tree/usr.sbin/bhyve/a.c")" "$(git -C "$GR" show "$PORT_REF:usr.sbin/bhyve/a.c" | shasum -a 256 | cut -d' ' -f1)" "the port's file"
assert_eq "$(cat "$SB/rt/tree/sys/new.c")" new "the added file"
t_end

t_begin "make-patch: the same input gives the same bytes, whatever order the files were made in"
mk_port_repo
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
mkdir -p "$SB/out2"
mp "$GR" "$BASE_REF" "$PORT_REF" "$SB/out2"
assert_rc 0
assert_eq "$(sha "$OUTD/dhyve-port.patch")" "$(sha "$SB/out2/dhyve-port.patch")" "patch"
assert_eq "$(sha "$OUTD/dhyve.pin")" "$(sha "$SB/out2/dhyve.pin")" "pin"
assert_eq "$(grep '^+++ ' "$OUTD/dhyve-port.patch" | tr '\n' ' ')" "+++ b/sys/new.c +++ b/usr.sbin/bhyve/a.c +++ b/usr.sbin/bhyve/z.h " "files in order of path"
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
assert_out_has "unchanged:"
t_end

t_begin "make-patch: an existing output file with other content is not overwritten"
mk_port_repo
printf 'something\n' >"$OUTD/dhyve.pin"
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 1
assert_err_has "was not overwritten"
assert_eq "$(cat "$OUTD/dhyve.pin")" something
t_end

t_begin "make-patch: a placeholder or a malformed src.txz hash is refused before anything is read"
mk_port_repo
run dhyve-make-patch.sh --src-sha256 PENDING "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 2
assert_err_has "--src-sha256 must be 64 lower-case hex digits"
run dhyve-make-patch.sh "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 2
run dhyve-make-patch.sh --src-sha256 "$SRC_SHA" "$GR" "$BASE_REF" "$PORT_REF"
assert_rc 2
assert_eq "$(find "$OUTD" -type f | wc -l | tr -d ' ')" 0 "nothing written"
t_end

t_begin "make-patch: refuses what a plain patch cannot carry: a deletion, a mode change, an executable, a binary, an odd path"
mk_port_repo
git_q "$GR" rm -q sys/b.c
git_q "$GR" commit -q -m del
mp "$GR" "$BASE_REF" "$(git -C "$GR" rev-parse HEAD)" "$OUTD"
assert_rc 1
assert_err_has "sys/b.c is changed by status D"
mk_port_repo
chmod 755 "$GR/sys/new.c"
git_q "$GR" add -A
git_q "$GR" commit -q -m mode
mp "$GR" "$BASE_REF" "$(git -C "$GR" rev-parse HEAD)" "$OUTD"
assert_rc 1
assert_err_has "sys/new.c has mode 100755"
mk_port_repo
chmod 755 "$GR/sys/b.c"
git_q "$GR" add -A
git_q "$GR" commit -q -m mode2
mp "$GR" "$BASE_REF" "$(git -C "$GR" rev-parse HEAD)" "$OUTD"
assert_rc 1
assert_err_has "sys/b.c has mode 100755"
mk_port_repo
printf 'x\000y\n' >"$GR/sys/blob.bin"
git_q "$GR" add -A
git_q "$GR" commit -q -m bin
mp "$GR" "$BASE_REF" "$(git -C "$GR" rev-parse HEAD)" "$OUTD"
assert_rc 1
assert_err_has "binary"
mk_port_repo
printf 'x\n' >"$GR/sys/odd name.c"
git_q "$GR" add -A
git_q "$GR" commit -q -m odd
mp "$GR" "$BASE_REF" "$(git -C "$GR" rev-parse HEAD)" "$OUTD"
assert_rc 1
assert_err_has "this path cannot go in the patch"
assert_eq "$(find "$OUTD" -type f | wc -l | tr -d ' ')" 0 "nothing written"
t_end

t_begin "make-patch: a ref that is not a commit, a missing output directory, and a custom exclude file"
mk_port_repo
mp "$GR" nosuchref "$PORT_REF" "$OUTD"
assert_rc 1
assert_err_has "not a commit in $GR: nosuchref"
mp "$GR" "$BASE_REF" "$PORT_REF" "$SB/no-such-dir"
assert_rc 1
assert_err_has "output directory not found"
printf 'sys/new.c\n# comment\n\nREADME.md\ntools/\n' >"$SB/excl"
mp --exclude "$SB/excl" "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
assert_file_lacks "$OUTD/dhyve-port.patch" "sys/new.c"
assert_file_has "$OUTD/dhyve-port.patch" "usr.sbin/bhyve/z.h"
t_end

t_begin "make-patch: prints the name of every file it leaves out"
mk_port_repo
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
assert_out_has "left out: README.md"
assert_out_has "left out: tools/x.sh"
assert_out_lacks "left out: sys/new.c"
assert_out_has "left out 2 files (by"
t_end

t_begin "make-patch: the output does not depend on .git/info/attributes, diff.orderFile or other settings in the repository"
mk_port_repo
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
mkdir -p "$SB/out2" "$GR/.git/info"
printf '* -diff\n*.c diff=fancy\n*.h text eol=crlf\n' >"$GR/.git/info/attributes"
printf 'usr.sbin/bhyve/z.h\nusr.sbin/bhyve/a.c\nsys/new.c\n' >"$SB/order"
git -C "$GR" config diff.orderFile "$SB/order"
git -C "$GR" config diff.noprefix true
git -C "$GR" config diff.algorithm patience
git -C "$GR" config diff.context 1
git -C "$GR" config diff.renames copies
git -C "$GR" config diff.external /bin/false
git -C "$GR" config core.attributesFile "$SB/order"
mp "$GR" "$BASE_REF" "$PORT_REF" "$SB/out2"
assert_rc 0
assert_eq "$(sha "$SB/out2/dhyve-port.patch")" "$(sha "$OUTD/dhyve-port.patch")" "patch"
assert_eq "$(sha "$SB/out2/dhyve.pin")" "$(sha "$OUTD/dhyve.pin")" "pin"
t_end

t_begin "make-patch: BUILT lines in an existing pin are kept with --replace-pin, named, and never dropped silently"
mk_port_repo
printf '# old\nSRC_TXZ_SHA256 %s\nPATCH 1 PENDING-NOT-PUBLISHED\nBUILT %s bhyve\nBUILT %s vmm.ko\n' "$SRC_SHA" "$zeros" "$zeros" >"$OUTD/dhyve.pin"
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 1
assert_err_has "was not overwritten"
assert_err_has "2 BUILT lines"
assert_file_has "$OUTD/dhyve.pin" "PENDING-NOT-PUBLISHED"
mp --replace-pin "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
assert_out_has "kept BUILT: bhyve"
assert_out_has "kept BUILT: vmm.ko"
assert_file_has "$OUTD/dhyve.pin" "BUILT $zeros bhyve"
assert_file_has "$OUTD/dhyve.pin" "BUILT $zeros vmm.ko"
assert_file_has "$OUTD/dhyve.pin" "PATCH 1 $(sha "$OUTD/dhyve-port.patch")"
mp --replace-pin "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
assert_out_has "unchanged: $OUTD/dhyve.pin"
t_end

# ==== 4. notices (maintainer tool) ==================================================================================
# mk_notice_tree: a small release tree whose files have the headers that FreeBSD files have, and a pin with BASE lines.
mk_notice_tree() {
  NT=$SB/ntree NP=$SB/npin
  mkdir -p "$NT/sys" "$NT/bin"
  lic2='Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY THE AUTHOR "AS IS" AND ANY EXPRESS OR IMPLIED
 * WARRANTIES ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY
 * DAMAGES, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.'
  printf '/*-\n * SPDX-License-Identifier: BSD-2-Clause\n *\n * Copyright (c) 2011 NetApp, Inc.\n * Copyright (c) 2013 Neel Natu <neel@freebsd.org>\n * All rights reserved.\n *\n * %s\n */\n\nint a;\n' "$lic2" >"$NT/sys/a.c"
  printf '/*-\n * SPDX-License-Identifier: BSD-2-Clause\n *\n * Copyright (c) 2011 NetApp, Inc.\n * Copyright (c) 2018 Joyent, Inc.\n *\n * %s\n *\n * Further text after the licence.\n */\nint b;\n' "$lic2" >"$NT/sys/b.c"
  printf '/*\n * Copyright (c) 1991 The Regents of the University of California.\n *\n * Redistribution and use in source and binary forms, with or without modification, are permitted.\n * 3. Neither the name of the University nor the names of its contributors may be used.\n * SUCH DAMAGE.\n */\n' >"$NT/sys/c.h"
  printf '#!/bin/sh\n# Copyright (c) 2020 Someone\n#\n# %s\n\necho hi\n' "$(printf '%s' "$lic2" | sed 's/^ \* //')" >"$NT/bin/tool.sh"
  printf 'PROG=x\n' >"$NT/sys/Makefile"
  : >"$NP"
  for f in bin/tool.sh sys/Makefile sys/a.c sys/b.c sys/c.h; do printf 'BASE %s %s\n' "$(sha "$NT/$f")" "$f" >>"$NP"; done
}
mn() { run dhyve-make-notices.sh "$@"; }

t_begin "make-notices: prints each licence text once, every distinct copyright line with the files that name it"
mk_notice_tree
mn "$NP" "$NT"
assert_rc 0
assert_out_has "<!-- BEGIN generated by dhyve-make-notices.sh: do not edit by hand -->"
assert_out_has "<!-- END generated by dhyve-make-notices.sh -->"
assert_out_has "The patch changes 5 files of the FreeBSD 15.2-RELEASE source"
assert_eq "$(grep -c 'THIS SOFTWARE IS PROVIDED BY THE AUTHOR' "$SB/out")" 1 "the BSD 2-clause text is printed once for the files that share it"
assert_out_has '- `Copyright (c) 2011 NetApp, Inc.`: `sys/a.c`, `sys/b.c`'
assert_out_has '- `Copyright (c) 2013 Neel Natu <neel@freebsd.org>`: `sys/a.c`'
assert_out_has '- `Copyright (c) 2018 Joyent, Inc.`: `sys/b.c`'
assert_out_has '- `Copyright (c) 1991 The Regents of the University of California.`: `sys/c.h`'
assert_out_has '- `Copyright (c) 2020 Someone`: `bin/tool.sh`'
assert_out_has '- `BSD-2-Clause`: `sys/a.c`, `sys/b.c`'
assert_out_has '- `Further text after the licence.`: `sys/b.c`'
assert_out_has '- `sys/Makefile`: no header, no SPDX tag'
assert_out_has "Which"
t_end

t_begin "make-notices: refuses a tree that is not the pinned source, and a pin without BASE lines"
mk_notice_tree
printf 'edited\n' >>"$NT/sys/a.c"
mn "$NP" "$NT"
assert_rc 1
assert_err_has "differs: sys/a.c"
assert_err_has "not the pinned release source"
grep -v '^BASE' "$NP" >"$NP.none"
mn "$NP.none" "$NT"
assert_rc 1
assert_err_has "no BASE lines"
t_end

t_begin "make-notices: --check passes for the section it made, fails when the file differs or has no section"
mk_notice_tree
mn "$NP" "$NT"
{ printf 'before\n\n'; cat "$SB/out"; printf '\nafter\n'; } >"$SB/doc.md"
mn --check "$SB/doc.md" "$NP" "$NT"
assert_rc 0
assert_out_has "ok: the notices section"
sed 's/NetApp/Netapp/' "$SB/doc.md" >"$SB/doc2.md"
mn --check "$SB/doc2.md" "$NP" "$NT"
assert_rc 1
assert_err_has "differs from what the pinned source gives"
printf 'nothing here\n' >"$SB/doc3.md"
mn --check "$SB/doc3.md" "$NP" "$NT"
assert_rc 1
t_end

t_begin "make-patch: no GIT_* variable from the caller changes the output"
mk_port_repo
mp "$GR" "$BASE_REF" "$PORT_REF" "$OUTD"
assert_rc 0
mkdir -p "$SB/out3"
RUN_EXTRA="GIT_DIR=$SB/nowhere GIT_WORK_TREE=$SB/nowhere GIT_DIFF_OPTS=--unified=0 GIT_EXTERNAL_DIFF=/bin/false GIT_CONFIG_COUNT=3 GIT_CONFIG_KEY_0=diff.noprefix GIT_CONFIG_VALUE_0=true GIT_CONFIG_KEY_1=diff.algorithm GIT_CONFIG_VALUE_1=patience GIT_CONFIG_KEY_2=core.quotepath GIT_CONFIG_VALUE_2=true GIT_CONFIG_PARAMETERS='diff.context=0' GIT_OBJECT_DIRECTORY=$SB/nowhere GIT_ALTERNATE_OBJECT_DIRECTORIES=$SB/nowhere GIT_ATTR_NOSYSTEM=0 GIT_PAGER=/bin/false GIT_INDEX_FILE=$SB/nowhere GIT_NAMESPACE=x GIT_CONFIG_GLOBAL=$SB/nowhere GIT_CEILING_DIRECTORIES=/ GIT_TEMPLATE_DIR=$SB/nowhere" mp "$GR" "$BASE_REF" "$PORT_REF" "$SB/out3"
assert_rc 0
assert_eq "$(sha "$SB/out3/dhyve-port.patch")" "$(sha "$OUTD/dhyve-port.patch")" "patch"
assert_eq "$(sha "$SB/out3/dhyve.pin")" "$(sha "$OUTD/dhyve.pin")" "pin"
t_end
