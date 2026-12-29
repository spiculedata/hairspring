# shellcheck shell=sh
# A synthetic source tree, one synthetic patch and a pin file for them, so the make-tree tests need none of the real
# patch. Sourced by test-dhyve.sh. Sets TREE, PATCHES and PIN inside the sandbox.
# The tree has two files the patch modifies (usr.sbin/bhyve/a.c, sys/b.c), one it leaves alone (sys/other.c) and the
# patch adds sys/new.c.

# mk_fixture [DIR]: DIR (default $SB/work) gets tree/, patches/ and pin. The pin has the same line forms as dhyve.pin.
mk_fixture() {
  base=${1:-$SB/work}
  TREE=$base/tree PATCHES=$base/patches PIN=$base/pin
  mkdir -p "$TREE/usr.sbin/bhyve" "$TREE/sys" "$PATCHES" "$base/gen/usr.sbin/bhyve" "$base/gen/sys"
  i=1
  while [ $i -le 10 ]; do printf 'a line %s\n' $i; i=$((i + 1)); done >"$TREE/usr.sbin/bhyve/a.c"
  i=1
  while [ $i -le 10 ]; do printf 'b line %s\n' $i; i=$((i + 1)); done >"$TREE/sys/b.c"
  printf 'an untouched file\n' >"$TREE/sys/other.c"
  sed '3s/$/ patched/' "$TREE/usr.sbin/bhyve/a.c" >"$base/gen/usr.sbin/bhyve/a.c"
  sed '5s/$/ patched/' "$TREE/sys/b.c" >"$base/gen/sys/b.c"
  printf 'new file\n' >"$base/gen/sys/new.c"
  # The forms dhyve-make-patch.sh writes: git headers, then a unified diff with counted hunks (made with diff).
  (
    cd "$base" || exit 1
    printf 'diff --git a/usr.sbin/bhyve/a.c b/usr.sbin/bhyve/a.c\n'
    diff -u -L a/usr.sbin/bhyve/a.c -L b/usr.sbin/bhyve/a.c tree/usr.sbin/bhyve/a.c gen/usr.sbin/bhyve/a.c
    printf 'diff --git a/sys/b.c b/sys/b.c\n'
    diff -u -L a/sys/b.c -L b/sys/b.c tree/sys/b.c gen/sys/b.c
    printf 'diff --git a/sys/new.c b/sys/new.c\nnew file mode 100644\n'
    diff -u -L /dev/null -L b/sys/new.c /dev/null gen/sys/new.c
  ) >"$base/the.diff" || true
  SRC_HASH=$(printf 'src.txz stand-in\n' | shasum -a 256 | cut -d' ' -f1)
  {
    printf 'SRC_TXZ_SHA256 %s\n' "$SRC_HASH"
    printf 'PATCH 1 %s\n' "$(sha "$base/the.diff")"
    printf 'BASE %s usr.sbin/bhyve/a.c\nBASE %s sys/b.c\n' "$(sha "$TREE/usr.sbin/bhyve/a.c")" "$(sha "$TREE/sys/b.c")"
    printf 'AFTER 1 %s usr.sbin/bhyve/a.c\n' "$(sha "$base/gen/usr.sbin/bhyve/a.c")"
    printf 'AFTER 1 %s sys/b.c\n' "$(sha "$base/gen/sys/b.c")"
    printf 'AFTER 1 %s sys/new.c\n' "$(sha "$base/gen/sys/new.c")"
  } >"$PIN"
  # An awkward name on purpose: the patch is found by its hash.
  cp "$base/the.diff" "$PATCHES/p1;\$x (1).txt"
  : >"$PATCHES/unrelated file"
}
