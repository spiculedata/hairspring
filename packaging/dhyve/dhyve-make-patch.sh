#!/bin/sh
# Maintainer tool, not part of a tester's install. Makes the one patch from the FreeBSD release these scripts are for
# (DH_RELEASE in dhyve-lib.sh) to our port of dhyve, and the pin file that goes with it, from a git repository that
# holds both states.
#
#   dhyve-make-patch.sh [--exclude FILE] [--replace-pin] --src-sha256 HEX REPO BASE_REF PORT_REF OUTDIR
#
# REPO          a git repository.
# BASE_REF      the commit that is the release source, unchanged.
# PORT_REF      the commit that is our port.
# OUTDIR        receives dhyve-port.patch and dhyve.pin. An existing file there is never overwritten with different
#               content.
# --src-sha256  the SHA-256 of src.txz as the FreeBSD release MANIFEST lists it; it goes into the pin file.
# --replace-pin  replace an existing dhyve.pin in OUTDIR. Its BUILT lines are kept and named; without the flag a different
#               existing pin is refused and its BUILT lines are counted in the message.
# --exclude     a file of paths that are not shipped (one per line; a line ending in / names a whole directory; lines
#               starting with # are comments). The default is patch-exclude.txt beside this script.
#
# The result is the same every time: files in byte order of their path, a plain unified diff with no dates and no git
# object names, so it does not depend on the machine or on the repository's history. It refuses a deleted file, a mode
# change, an executable file, a binary file and any path with characters outside letters, digits and . _ / + -.
# The pin file lists the SHA-256 of every modified file before the patch (BASE) and of every file after it (AFTER 1).
DH_NAME=dhyve-make-patch
here=$(cd "$(dirname "$0")" && pwd) || exit 1
# shellcheck source=dhyve-lib.sh
. "$here/dhyve-lib.sh"

exclude=$here/patch-exclude.txt src='' replace_pin=no
while [ $# -gt 0 ]; do
  case $1 in
    --exclude) [ $# -ge 2 ] || dh_usage "--exclude needs a file"; exclude=$2; shift 2 ;;
    --replace-pin) replace_pin=yes; shift ;;
    --src-sha256) [ $# -ge 2 ] || dh_usage "--src-sha256 needs a value"; src=$2; shift 2 ;;
    --) shift; break ;;
    -*) dh_usage "unknown option $1" ;;
    *) break ;;
  esac
done
[ $# -eq 4 ] || dh_usage "usage: dhyve-make-patch.sh [--exclude FILE] [--replace-pin] --src-sha256 HEX REPO BASE_REF PORT_REF OUTDIR"
repo=$1 base_ref=$2 port_ref=$3 outdir=$4
dh_is_sha256 "$src" || dh_usage "--src-sha256 must be 64 lower-case hex digits (the src.txz line of the release MANIFEST)"
[ -f "$exclude" ] || dh_die "exclude file not found: $exclude"
[ -d "$outdir" ] || dh_die "output directory not found: $outdir"

# No GIT_* variable of the caller may reach git (GIT_DIR, GIT_DIFF_OPTS, GIT_CONFIG_COUNT, GIT_CONFIG_PARAMETERS, GIT_EXTERNAL_DIFF
# and the rest), including ones this script does not know of: every one is unset, then the few it needs are set.
for _v in $(env | sed -n 's/^\(GIT_[A-Za-z0-9_]*\)=.*/\1/p'); do unset "$_v"; done
LC_ALL=C
export LC_ALL
GIT_CONFIG_NOSYSTEM=1
GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_NOSYSTEM GIT_CONFIG_GLOBAL
# Nothing in the repository's own settings may change the output: its .git/config, .git/info/attributes, hooks and
# templates are not read. The objects are used through a scratch repository that has only a link to them, and every
# option that a setting could change is given on the command line.
for r in "$base_ref" "$port_ref"; do
  git -C "$repo" rev-parse --verify --quiet "$r^{commit}" >/dev/null || dh_die "not a commit in $repo: $r"
done
base_ref=$(git -C "$repo" rev-parse --verify "$base_ref^{commit}") || dh_die "cannot resolve $base_ref"
port_ref=$(git -C "$repo" rev-parse --verify "$port_ref^{commit}") || dh_die "cannot resolve $port_ref"
objdir=$(git -C "$repo" rev-parse --absolute-git-dir 2>/dev/null) || dh_die "not a git repository: $repo"
objdir=$objdir/objects

work=$(mktemp -d "${TMPDIR:-/tmp}/dhyve-make-patch.XXXXXX") || dh_die "cannot make a scratch directory"
trap '/bin/rm -rf "$work"' EXIT
trap 'exit 130' HUP INT TERM
git init -q --bare --template= "$work/repo" || dh_die "cannot make a scratch repository"
printf '%s\n' "$objdir" >"$work/repo/objects/info/alternates" || dh_die "cannot link the objects"
g() { git --git-dir="$work/repo" -c core.quotepath=off -c core.autocrlf=false -c core.attributesFile=/dev/null -c diff.external= "$@"; }
for r in "$base_ref" "$port_ref"; do
  g cat-file -e "$r^{commit}" 2>/dev/null || dh_die "the scratch repository cannot read the commit $r"
done

# ---- which files ---------------------------------------------------------------------------------------------------
g diff --raw --no-abbrev --no-renames --no-ext-diff -O/dev/null "$base_ref" "$port_ref" >"$work/raw" || dh_die "git diff failed"
# One tab-separated line per changed path: STATUS OLDMODE NEWMODE PATH. A quoted path (odd characters) is kept as it is and refused below.
awk -F'\t' '{ split($1, a, " "); printf "%s\t%s\t%s\t%s\n", a[5], substr(a[1], 2), a[2], $2 }' "$work/raw" | sort -t "$(printf '\t')" -k4 >"$work/changed"
: >"$work/list"
nleft=0
while IFS="$(printf '\t')" read -r status oldmode newmode path; do
  if awk -v p="$path" '/^#/ || NF == 0 { next } { if ($0 == p || (substr($0, length($0)) == "/" && index(p, $0) == 1)) f = 1 } END { exit !f }' "$exclude"; then
    dh_say "left out: $path"
    nleft=$((nleft + 1))
    continue
  fi
  case $path in
    "" | *[!A-Za-z0-9._/+-]* | /* | */ | *//* | ./* | */./* | ../* | */../* | */..)
      dh_die "this path cannot go in the patch (use letters, digits and . _ / + - only, no dot components): $path"
      ;;
  esac
  case $status in
    A | M) ;;
    *) dh_die "$path is changed by status $status; the patch can only add or modify files" ;;
  esac
  [ "$newmode" = 100644 ] || dh_die "$path has mode $newmode; only plain 0644 files go in the patch"
  if [ "$status" = M ] && [ "$oldmode" != 100644 ]; then dh_die "$path changes mode ($oldmode to $newmode)"; fi
  printf '%s %s\n' "$status" "$path" >>"$work/list"
done <"$work/changed"
[ -s "$work/list" ] || dh_die "nothing to put in the patch"

# ---- the patch ---------------------------------------------------------------------------------------------------
set --
while read -r _ path; do set -- "$@" "$path"; done <"$work/list"
g diff --no-renames --no-color --no-ext-diff --no-textconv --src-prefix=a/ --dst-prefix=b/ -U3 \
  --diff-algorithm=myers --indent-heuristic --no-relative -O/dev/null --no-abbrev \
  "$base_ref" "$port_ref" -- "$@" >"$work/patch.raw" || dh_die "git diff failed"
if grep -q -e '^Binary files ' -e '^GIT binary patch' "$work/patch.raw"; then dh_die "a changed file is binary"; fi
sed '/^index [0-9a-f]*\.\.[0-9a-f]*/d' "$work/patch.raw" >"$work/patch"
[ -s "$work/patch" ] || dh_die "the patch is empty"

# ---- the pin -----------------------------------------------------------------------------------------------------
blob_sha() { # REF PATH
  g cat-file blob "$1:$2" >"$work/blob" 2>/dev/null || dh_die "cannot read $2 at $1"
  dh_sha256 "$work/blob"
}
{
  printf '# Pin for the dhyve port to FreeBSD %s-RELEASE. Made by dhyve-make-patch.sh; do not edit by hand.\n' "$DH_RELEASE"
  printf 'SRC_TXZ_SHA256 %s\n' "$src"
  printf 'PATCH 1 %s\n' "$(dh_sha256 "$work/patch")"
  while read -r status path; do
    [ "$status" = M ] || continue
    printf 'BASE %s %s\n' "$(blob_sha "$base_ref" "$path")" "$path"
  done <"$work/list"
  while read -r _ path; do
    printf 'AFTER 1 %s %s\n' "$(blob_sha "$port_ref" "$path")" "$path"
  done <"$work/list"
} >"$work/pin"

# ---- BUILT lines ------------------------------------------------------------------------------------------------
# An existing pin may hold BUILT lines (what our builds produced). They are not made from the patch, so they are carried
# into the new pin, never dropped, and named in the output.
old_pin=$outdir/dhyve.pin
if [ -f "$old_pin" ]; then
  grep '^BUILT ' "$old_pin" >"$work/built" || : >"$work/built"
  nbuilt=$(wc -l <"$work/built" | tr -d ' ')
  cat "$work/built" >>"$work/pin"
else
  nbuilt=0
fi

# ---- write, never over different content -------------------------------------------------------------------------
put() { # SRC DEST
  if [ -e "$2" ]; then
    cmp -s "$1" "$2" || dh_die "$2 exists and differs from what this would write; it was not overwritten"
    dh_say "unchanged: $2"
  else
    cp "$1" "$2" || dh_die "cannot write $2"
    dh_say "wrote $2"
  fi
}
if [ -f "$old_pin" ] && ! cmp -s "$work/pin" "$old_pin" && [ "$replace_pin" != yes ]; then
  dh_die "$old_pin exists and differs from what this would write; it was not overwritten ($nbuilt BUILT lines in it would be kept; use --replace-pin to replace it)"
fi
if [ "$replace_pin" = yes ] && [ "$nbuilt" -gt 0 ]; then
  while read -r _ _ name; do dh_say "kept BUILT: $name"; done <"$work/built"
fi
put "$work/patch" "$outdir/dhyve-port.patch"
if [ "$replace_pin" = yes ] && [ -f "$old_pin" ] && ! cmp -s "$work/pin" "$old_pin"; then
  cp "$work/pin" "$old_pin" || dh_die "cannot write $old_pin"
  dh_say "replaced $old_pin"
else
  put "$work/pin" "$old_pin"
fi
if [ "$nleft" -gt 0 ]; then dh_say "left out $nleft files (by $exclude)"; else dh_say "left out nothing"; fi
dh_say "files: $(wc -l <"$work/list" | tr -d ' ') ($(grep -c '^A ' "$work/list") added, $(grep -c '^M ' "$work/list") modified)"
dh_say "patch sha256: $(dh_sha256 "$work/patch")"
