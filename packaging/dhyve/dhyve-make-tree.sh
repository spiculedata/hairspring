#!/bin/sh
# Step 1. Turns an unpacked FreeBSD release source tree into the patched source tree the build uses.
#
#   dhyve-make-tree.sh [--manifest FILE] [--src-txz FILE] PIN TREE [PATCHDIR]
#
# PIN       the pin file (dhyve.pin): the src.txz hash, the patch hash and the hash of every file before and after.
# TREE      the release source, unpacked: fetch src.txz from the FreeBSD release site, check its SHA-256 against the
#           src.txz line of the release MANIFEST (the same value the pin file records as SRC_TXZ_SHA256), then
#           "mkdir src && tar -xf src.txz -C src"; TREE is src/usr/src. A tester needs only fetch and tar for this, and the
#           release MANIFEST is the published hash; a git checkout would need the release tag and a long clone.
# --src-txz the src.txz archive itself; its SHA-256 is checked against the pin. Without it the script says that it did not
#           check the archive. TREE is never compared with the archive.
# PATCHDIR  a directory holding the patch file. It is found by its SHA-256, so its name does not matter. The default is the
#           patches directory beside this script.
#
# Checks, in order: that the pin holds a published patch hash, that the patch file has that hash, that the paths the patch
# names are exactly the paths the pin lists (no rename, no copy, no mode but 0644, no absolute path, no ..), that no symbolic
# link is on the way to any of them, that every file the
# patch modifies has its pinned release hash and every file it adds is absent. Then the patch is applied to a scratch copy of
# those files first and every pinned hash is checked; only then is it applied to TREE, with the same check. No merge: the
# patch either applies as it is (no fuzz, patch -F 0, and no backup files, -V none) or nothing changes. If TREE is already in the final state the script
# says so and changes nothing. It writes TREE.manifest (or the file given with --manifest), which has no dates.
#
# Runs on any system with patch and a SHA-256 tool, so it can be tested away from FreeBSD.
DH_NAME=dhyve-make-tree
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"

manifest='' srctxz=''
while [ $# -gt 0 ]; do
  case $1 in
    --manifest)
      [ $# -ge 2 ] || dh_usage "--manifest needs a file name"
      manifest=$2
      shift 2
      ;;
    --src-txz)
      [ $# -ge 2 ] || dh_usage "--src-txz needs a file name"
      srctxz=$2
      shift 2
      ;;
    --) shift; break ;;
    -*) dh_usage "unknown option $1" ;;
    *) break ;;
  esac
done
{ [ $# -eq 2 ] || [ $# -eq 3 ]; } || dh_usage "usage: dhyve-make-tree.sh [--manifest FILE] [--src-txz FILE] PIN TREE [PATCHDIR]"
pin=$1 tree_arg=$2 patchdir_arg=${3:-$here/patches}

[ -f "$pin" ] || dh_die "pin file not found: $pin"
tree=$(cd "$tree_arg" 2>/dev/null && pwd -P) || dh_die "not a directory: $tree_arg"
[ -n "$manifest" ] || manifest="$tree.manifest"

# ---- the pin -----------------------------------------------------------------------------------------------------
want=$(dh_pin_patch "$pin" 1)
if ! dh_is_sha256 "$want"; then
  dh_die "the pin file holds no published patch yet (PATCH 1 is '${want:-missing}'). The patch has not been published, so there is nothing to apply. Nothing was changed."
fi
srchash=$(dh_pin_srchash "$pin")
dh_is_sha256 "$srchash" || dh_die "the pin file has no SRC_TXZ_SHA256. Nothing was changed."
[ -n "$(dh_pin_base "$pin")" ] && [ -n "$(dh_pin_after "$pin" 1)" ] || dh_die "the pin file lists no files. Nothing was changed."
dh_say "ok: the pin names patch $want for the src.txz with SHA-256 $srchash"
if [ -n "$srctxz" ]; then
  [ -f "$srctxz" ] || dh_die "src.txz not found: $srctxz"
  got=$(dh_sha256 "$srctxz")
  [ "$got" = "$srchash" ] || dh_die "$srctxz does not have the pinned SHA-256 for src.txz (found $got, pinned $srchash). Nothing was changed."
  dh_say "ok: $srctxz has the pinned SHA-256"
fi

# ---- the patch file ----------------------------------------------------------------------------------------------
patchdir=$(cd "$patchdir_arg" 2>/dev/null && pwd -P) || dh_die "patch directory not found: $patchdir_arg"
patchfile=''
for f in "$patchdir"/*; do
  [ -f "$f" ] && [ ! -L "$f" ] || continue
  if [ "$(dh_sha256 "$f")" = "$want" ]; then patchfile=$f; break; fi
done
if [ -z "$patchfile" ]; then
  dh_err "no file in $patchdir has the pinned SHA-256 for the patch ($want). Files found:"
  for f in "$patchdir"/*; do
    [ -f "$f" ] && printf '  %s  %s\n' "$(dh_sha256 "$f")" "$f" >&2
  done
  dh_die "wrong or missing patch; nothing was changed"
fi
# The patch is copied once into a private folder (mode 0700, made by mktemp) and the copy is what is hashed again, parsed and
# applied, so nothing that changes the original afterwards can change what is applied. The copy and the folder are removed
# by their exact names when the script ends, whatever the way.
priv=$(mktemp -d "${TMPDIR:-/tmp}/dhyve-make-tree-p.XXXXXX") || dh_die "cannot make a private folder"
chmod 700 "$priv" || dh_die "cannot make $priv private"
scratch=
cleanup_priv() {
  [ -z "$scratch" ] || /bin/rm -rf "$scratch"
  /bin/rm -f "$priv/patch"
  /bin/rmdir "$priv" 2>/dev/null
}
trap cleanup_priv EXIT
trap 'exit 130' HUP INT TERM
cp "$patchfile" "$priv/patch" || dh_die "cannot copy the patch to $priv"
[ "$(dh_sha256 "$priv/patch")" = "$want" ] || dh_die "the patch changed while it was being copied. Nothing was changed."
dh_say "ok: the patch is $patchfile"
patchfile=$priv/patch

# ---- the patch, as a strict grammar ----------------------------------------------------------------------------------
# patch(1) accepts many more forms than dhyve-make-patch.sh writes (indented headers, Index: blocks, ed scripts, renames,
# text before and after), and some of them write outside the tree. So the patch is read here first, and refused whole unless
# every line is exactly one of the forms the maker writes:
#   diff --git a/PATH b/PATH            (the same PATH twice, once per file, no PATH twice in the patch)
#   new file mode 100644               (only for a file the patch adds)
#   index HEX..HEX [100644]            (the maker removes these; they are allowed)
#   --- a/PATH   or   --- /dev/null    (the latter exactly for an added file)
#   +++ b/PATH
#   @@ -A[,B] +C[,D] @@[ text]          then exactly B old lines and D new lines, each starting with a space, + or -, and a
#                                      line starting with a backslash may follow any of them
# Nothing before, between or after. A hunk's lines are counted, never read as headers.
patch_paths() {
  awk '
    function bad(msg) { print "E line " NR ": " msg ": " substr($0, 1, 60); err = 1; exit }
    function safe(q) {
      return q != "" && q !~ /[^A-Za-z0-9._\/+-]/ && q !~ /^\// && q !~ /\/$/ && q !~ /\/\// && q !~ /(^|\/)\.\.?(\/|$)/
    }
    function count(t,   a) { split(t, a, ","); return (a[2] == "" ? 1 : a[2]) + 0 }
    BEGIN { st = 0 }
    st == 6 {                                    # inside a hunk
      c = substr($0, 1, 1)
      if (c == "\\") { if (!lasthunk) bad("a backslash line outside a hunk"); lasthunk = 0; next }
      if (ol == 0 && nl == 0) { st = 7 }
      else {
        if (c == " ") { ol--; nl-- } else if (c == "-") ol--; else if (c == "+") nl--
        else bad("a hunk is shorter than its counts say")
        if (ol < 0 || nl < 0) bad("a hunk is longer than its counts say")
        lasthunk = 1
        if (ol == 0 && nl == 0) st = 7
        next
      }
    }
    st == 7 && /^\\/ && lasthunk { lasthunk = 0; next }
    st == 7 { lasthunk = 0; if ($0 ~ /^@@ /) st = 5; else if ($0 ~ /^diff --git /) { st = 0 } else bad("not the form dhyve-make-patch.sh writes") }
    st == 5 && /^@@ / {
      line = substr($0, 4); n = index(line, " @@")
      if (n == 0) bad("a malformed hunk header")
      hd = substr(line, 1, n - 1)
      if (hd !~ /^-[0-9]+(,[0-9]+)? \+[0-9]+(,[0-9]+)?$/) bad("a malformed hunk header")
      rest = substr(line, n + 3); if (rest != "" && rest !~ /^ /) bad("a malformed hunk header")
      split(hd, hh, " "); o = substr(hh[1], 2); w = substr(hh[2], 2)
      ol = count(o); nl = count(w)
      if (isnew && (o != "0,0" || ol != 0)) bad("an added file must have the hunk -0,0")
      if (ol == 0 && nl == 0) bad("an empty hunk")
      nh++; st = 6; lasthunk = 0; next
    }
    st == 0 {
      if ($0 !~ /^diff --git a\/.+ b\/.+$/) bad("not the form dhyve-make-patch.sh writes")
      if (nh == 0 && nfiles > 0) bad("a file block without a hunk")
      rest = substr($0, 12); i = index(rest, " b/")
      pa = substr(rest, 3, i - 3); pb = substr(rest, i + 3)
      if (pa != pb) bad("a rename or a copy")
      if (!safe(pa)) { print "U " pa; err = 1; exit }
      if (pa in seen) bad("the same path twice")
      seen[pa] = 1; cur = pa; nfiles++; nh = 0; isnew = 0; st = 1; next
    }
    st == 1 && $0 == "new file mode 100644" { isnew = 1; st = 2; next }
    (st == 1 || st == 2) && /^index [0-9a-f]+\.\.[0-9a-f]+( 100644)?$/ { st = 3; next }
    (st == 1 || st == 2 || st == 3) {
      if (isnew && $0 == "--- /dev/null") { st = 4; next }
      if (!isnew && $0 == "--- a/" cur) { st = 4; next }
      bad("not the form dhyve-make-patch.sh writes")
    }
    st == 4 { if ($0 == "+++ b/" cur) { st = 5; next } else bad("not the form dhyve-make-patch.sh writes") }
    st == 5 { bad("not the form dhyve-make-patch.sh writes") }
    END {
      if (err) exit
      if (nfiles == 0) { print "E the patch holds no file"; exit }
      if (st != 7 && !(st == 6 && ol == 0 && nl == 0)) { print "E the patch ends inside a header or a hunk (a hunk is shorter than its counts say)"; exit }
      for (k in seen) print "P " k
    }
  ' "$1"
}
parsed=$(patch_paths "$patchfile") || dh_die "cannot read $patchfile"
unsafe_names=$(printf '%s\n' "$parsed" | sed -n 's/^U //p')
[ -z "$unsafe_names" ] || dh_die "unsafe path in the patch (an absolute path, .., or a character outside letters, digits and . _ / + -): $(printf '%s' "$unsafe_names" | head -n 1). Nothing was changed."
format_err=$(printf '%s\n' "$parsed" | sed -n 's/^E //p' | head -n 1)
[ -z "$format_err" ] || dh_die "the patch is not in the form dhyve-make-patch.sh writes (every line must be one of its forms, and every hunk must have the lines it counts): $format_err. Nothing was changed."
patch_set=$(printf '%s\n' "$parsed" | sed -n 's/^P //p' | LC_ALL=C sort -u)
pin_set=$(dh_pin_after "$pin" 1 | awk '{ print $2 }' | LC_ALL=C sort -u)
for p in $pin_set; do
  case $p in
    /* | .. | ../* | */.. | */../*) dh_die "unsafe path in the pin file: $p. Nothing was changed." ;;
  esac
done
if [ "$patch_set" != "$pin_set" ]; then
  dh_err "the paths in the patch are not the paths in the pin. Nothing was changed."
  { printf '%s\n' "$patch_set" | sed 's/^/P /'; printf '%s\n' "$pin_set" | sed 's/^/N /'; } |
    awk '{ k = substr($0, 3); if ($1 == "P") p[k] = 1; else n[k] = 1 }
         END { for (k in p) if (!(k in n)) print "  in the patch only: " k
               for (k in n) if (!(k in p)) print "  in the pin only: " k }' | LC_ALL=C sort >&2
  exit "$DH_RC_FAIL"
fi
# A link on the way to a target would let the patch write somewhere else. The tree itself was resolved above.
for p in $pin_set; do
  cur=$tree rel='' rest=$p
  while [ -n "$rest" ]; do
    comp=${rest%%/*}
    case $rest in */*) rest=${rest#*/} ;; *) rest='' ;; esac
    cur=$cur/$comp
    rel=${rel:+$rel/}$comp
    if [ -L "$cur" ]; then dh_die "refusing a symbolic link on the way to a file the patch changes: is a symbolic link: $rel. Nothing was changed."; fi
  done
done
dh_say "ok: the paths in the patch are the paths in the pin, and no link is on the way to them"

# ---- what state is the tree in -----------------------------------------------------------------------------------
newlist=$(dh_pin_new "$pin")
if dh_check_files "$pin" after 1 "$tree" >/dev/null 2>&1; then
  dh_say "ok: $tree is already the pinned patched tree; nothing changed"
  treestate=existing
else
  if ! diffs=$(dh_check_files "$pin" base 0 "$tree"); then
    printf '%s\n' "$diffs" | sed 's/^/  /' >&2
    dh_die "a file is not as pinned: this is not the $DH_RELEASE-RELEASE source (or it is partly patched). Nothing was changed."
  fi
  present=''
  for p in $newlist; do
    if [ -e "$tree/$p" ] || [ -L "$tree/$p" ]; then present="$present $p"; fi
  done
  [ -z "$present" ] || dh_die "files the patch adds are already there:$present. Use a fresh tree; nothing was changed."
  dh_say "ok: the files the patch changes match the pin"
  treestate=clean
fi

# ---- apply -------------------------------------------------------------------------------------------------------
# apply_in ROOT: the patch under ROOT, then the pinned hashes. Prints the problem and fails.
apply_in() {
  if ! (cd "$1" && patch -p1 -F 0 -V none -s -f <"$patchfile" >/dev/null 2>&1); then
    printf 'the patch did not apply cleanly\n'
    return 1
  fi
  if ! diffs=$(dh_check_files "$pin" after 1 "$1"); then
    printf 'after the patch:\n%s\n' "$diffs"
    return 1
  fi
  for p in $(dh_pin_after "$pin" 1 | awk '{ print $2 }'); do
    if [ -e "$1/$p.orig" ] || [ -e "$1/$p.rej" ]; then
      printf 'the patch left %s.orig or .rej\n' "$p"
      return 1
    fi
  done
  return 0
}

if [ "$treestate" = clean ]; then
  scratch=$(mktemp -d "${TMPDIR:-/tmp}/dhyve-make-tree.XXXXXX") || dh_die "cannot make a scratch directory"
  while read -r _ path; do
    mkdir -p "$scratch/$(dirname "$path")" || dh_die "cannot make a directory in $scratch"
    cp -p "$tree/$path" "$scratch/$path" || dh_die "cannot copy $path to $scratch"
  done <<EOF
$(dh_pin_base "$pin")
EOF
  if ! out=$(apply_in "$scratch"); then
    printf '%s\n' "$out" | sed 's/^/  /' >&2
    /bin/rm -rf "$scratch"
    dh_die "the patch does not give the pinned hashes on a scratch copy; $tree was not touched"
  fi
  /bin/rm -rf "$scratch"
  dh_say "ok: the patch applies to a scratch copy and gives the pinned hashes"
  if ! out=$(apply_in "$tree"); then
    printf '%s\n' "$out" | sed 's/^/  /' >&2
    dh_die "the patch failed on $tree after passing on the scratch copy. The tree may be partly changed; unpack a fresh src.txz."
  fi
  dh_say "ok: patched $tree; every file matches the pin"
fi

# ---- manifest ----------------------------------------------------------------------------------------------------
new=$(
  printf 'src_txz_sha256 %s\n' "$srchash"
  printf 'patch 1 %s\n' "$want"
  dh_pin_after "$pin" 1 | while read -r sha path; do printf 'file %s %s\n' "$sha" "$path"; done
)
if [ -e "$manifest" ]; then
  if [ "$(cat "$manifest")" = "$new" ]; then
    dh_say "ok: $manifest is already written"
  else
    dh_die "$manifest exists and differs from what this tree gives; it was not overwritten"
  fi
else
  printf '%s\n' "$new" >"$manifest" || dh_die "cannot write $manifest"
  dh_say "wrote $manifest"
fi

dh_note_unchecked_archive "$srctxz"
dh_note_unchecked_sources
