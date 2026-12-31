#!/bin/sh
# Experimental. Builds the guest image for the dhyve backend on the tester's own FreeBSD machine, from two files that are
# downloaded from Ubuntu's package archive and a small kit of programs of ours. FreeBSD 15.2 base tools only: sh, fetch,
# ar, tar, awk, sort, head, wc, mktemp, find. No root, no package, no python, no compiler. Nothing is ever installed.
#
#   get_guest_image.sh --out NEWDIR [--kit KITDIR] [--yes] [--from DIR] [--compose [--compose-kit DIR]]
#
# --out DIR    a private folder (mode 0700, yours, not a link). Made here if it is not there. A folder this script made may be
#              given again: a finished, verified image is kept as it is, and files already downloaded and verified are used again.
# --kit DIR    the guest kit: hsctl3, hs-launch, base-init, init and NOTICE (programs of ours, prebuilt for Linux x86-64; made
#              by build_kit.sh). Without it the kit archive is downloaded from the GitHub release by its exact name and is
#              checked against the size and SHA-256 pinned below.
# --yes        do not ask before downloading. Without it the script shows what it will download and asks.
# --from DIR   use the .deb files already in DIR (they are not downloaded). DIR must not be inside --out. The kit
#              is still needed: give --kit DIR as well, or the kit archive is downloaded.
# --compose    also make the image for targets of kind = "compose" (experimental), beside the ordinary one, which stays the same: a
#              third package (kernel modules, 42 MB) and a second small kit with one more program of ours are downloaded for it.
# --compose-kit DIR   that kit: hs-supervise and NOTICE, made by `build_kit.sh --compose`.
#
# What it does, in order: shows the downloads (name, source, size, licence) and asks; downloads them over HTTPS with fetch(1)
# into OUT/dl (fetch follows redirects: the files come from launchpad.net and launchpadlibrarian.net, and fetch(1) has no option
# to refuse a redirect to plain HTTP, so the SHA-256 check below is what protects the content); checks size and SHA-256 of each
# .deb BEFORE opening it; reads the .deb with ar(1) and tar(1) only (maintainer scripts are never run, and one named file is read
# from each archive to standard output, never written by its own name); checks the two inner files against the pinned ones;
# writes the base and the extra cpio archives itself (the same bytes as tools/cpio_newc.py writes); builds the image beside the
# final place, checks it again and then renames it. It never deletes a file it did not make.
# Exit status: 0 done, 1 declined, 2 refused before anything was done, 3 a check failed, 4 a download failed, 5 a write failed
# (disk full, no permission) or another unexpected error.
set -eu
umask 077
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
LC_ALL=C
export LC_ALL
unset CDPATH

SOURCE_URL=https://launchpad.net/ubuntu/+archive/primary/+files
KERNEL_DEB=linux-image-6.17.0-42-generic_6.17.0-42.42+1_amd64.deb
KERNEL_DEB_BYTES=16039826
KERNEL_DEB_SHA256=f8d0827ec4b65c5ced46a02d13912346779744d29ff2b4d3ff7636bd7cdec717
BUSYBOX_DEB=busybox-static_1.36.1-6ubuntu3.1_amd64.deb
BUSYBOX_DEB_BYTES=1008874
BUSYBOX_DEB_SHA256=944b2728f53ceb3916cec2c962873c9951e612408099601751db2a0a5d81e0ed
# The inner files the tested image was built from.
KERNEL_FILE=vmlinuz-6.17.0-42-generic
KERNEL_BYTES=16746568
KERNEL_SHA256=ef9494908532987be2e4089ea53cc3ab754e2f42fd2f079a7f265a7df551e128
BUSYBOX_BYTES=2124608
BUSYBOX_SHA256=dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14
# The two images built from the public sources with the release job's kit (build_kit.sh, in the pinned Alpine container named in
# release.yml): the base (busybox, our hsctl3, base-init) and the base followed by the extra archive (init and hs-launch), which is
# the image called `both`. This script has built exactly these bytes on one FreeBSD 15.2 machine, and short test runs used them. The
# kit pins below and these two are stated once, from the same build; the release job fails if its archive does not match
# KIT_ARCHIVE_SHA256.
BASE_BYTES=2171392
BASE_SHA256=ac5d860c114e9ea952202cd0f7a4ff302be6cf9f128c9bf5e972e4234e6cea27
BOTH_BYTES=2255872
BOTH_SHA256=f76b54a09762a45e85f02e17116e9b1971b72aa203ae208618f440548ae3fd0f
KIT_FILES="hsctl3 hs-launch base-init init NOTICE"
# The two programs of the kit this script was written for (SHA-256 of hs-launch and of init). A kit given with --kit that differs
# is refused first with a message a reader can act on; without it an older kit would only fail the image pins below.
KIT_HS_LAUNCH_SHA256=5ed7e39e980f0f76f0d243e9dc5effb3d1157257ca17397955913548ec3db2c5
KIT_INIT_SHA256=3823c426235648370acf4cdf30a1c1bb567228abd760e2a9313a477b33bbc111
# The kit archive built by CI (build_kit.sh) and attached to the release. KIT_TAG names that release (scripts/check-kit-tag.sh
# checks it when a release is made). The download is refused while any of the three is empty, and --kit DIR still works.
KIT_URL=https://github.com/spiculedata/hairspring/releases/download
KIT_TAG="v0.1-RC4"
KIT_ARCHIVE=hairspring-dhyve-guest-kit.tar.gz
KIT_ARCHIVE_BYTES=82810
KIT_ARCHIVE_SHA256=047eaa16c1b1c56ca9aea09bb5232dc72aa4ee32f08d5f01532c7ff5daca2157

# For --compose only. The modules are from the same build of the kernel as KERNEL_DEB, and each one is pinned: name, bytes, SHA-256.
MODULES_DEB=linux-modules-6.17.0-42-generic_6.17.0-42.42_amd64.deb
MODULES_DEB_BYTES=42270912
MODULES_DEB_SHA256=7a04e0295f578c191f6559ef2e36b47470e5127190abdad2164f84cbca5e677d
MODULES_DIR=lib/modules/6.17.0-42-generic/kernel
MODULE_FILES="drivers/net/veth 20132 b24349e6325f4638fbec2195bfc3d459859e693da9362f9e6cb56e83f9b84c38
fs/overlayfs/overlay 99691 095ebe3fc63fe49494336fde521a3c244c88f1a86a14e86c141f765684f322a8
net/802/stp 3552 ba464f28b7f827707c25ef61dd519b4004d41410d4ff67ab7d51f16b5d92dcae
net/bridge/bridge 182331 37b73d9a2d5ed1ca8534ba753c3c089ab1da89033b17cd6b69db93859f603957
net/llc/llc 6301 24a1445066aee48aff644e17656e708ef96176361ae6f6517fa8ec830b9dec31
net/sched/sch_netem 13229 015aa5a53f2b9fa8a5b25a8b4dd03a68b9d4195920224dd812307aea9d9810a9"
# The Compose kit. No release has one yet, so its pins are empty: it is not downloaded, --compose-kit DIR has to be given, and the image
# is made from whatever hs-supervise that kit holds. When they are filled in, the program and the image are checked like the others.
COMPOSE_KIT_ARCHIVE=hairspring-dhyve-compose-kit.tar.gz
COMPOSE_KIT_ARCHIVE_BYTES=""
COMPOSE_KIT_ARCHIVE_SHA256=""
COMPOSE_BYTES=""
COMPOSE_SHA256=""

KIT="" OUT="" FROM="" YES=0 COMPOSE=0 COMPOSE_KIT="" HAVE=0
DECLINED=0 LOCKED=0 PARTFILE="" WORK=""
say() { printf '%s\n' "$*"; }
die() { code=$1; shift; say "$*" >&2; exit "$code"; }
usage() { awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"; }

# Whatever ends the script, remove only the temporary names this run made and its own lock. A status of 1 that was not a
# decline is an unexpected failure (set -e), reported as 5 so that 1 keeps meaning "declined".
cleanup() {
	rc=$?
	trap - EXIT
	[ -z "$PARTFILE" ] || rm -f "$PARTFILE"
	[ -z "$WORK" ] || rm -rf "$WORK"
	if [ "$LOCKED" = 1 ]; then rm -f "$OUT/.lock/pid"; rmdir "$OUT/.lock" 2> /dev/null || :; fi
	if [ "$rc" = 1 ] && [ "$DECLINED" != 1 ]; then rc=5; fi
	exit "$rc"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

# A name that begins with - must not be read as an option by any tool: relative names get ./ in front.
dotted() { case $1 in /*) printf '%s' "$1" ;; *) printf './%s' "$1" ;; esac; }

while [ $# -gt 0 ]; do
	case $1 in
	--kit) [ $# -ge 2 ] || die 2 "REFUSED --kit needs a folder"; KIT=$(dotted "$2"); shift 2 ;;
	--out) [ $# -ge 2 ] || die 2 "REFUSED --out needs a folder"; OUT=$(dotted "$2"); shift 2 ;;
	--from) [ $# -ge 2 ] || die 2 "REFUSED --from needs a folder"; FROM=$(dotted "$2"); shift 2 ;;
	--yes) YES=1; shift ;;
	--compose) COMPOSE=1; shift ;;
	--compose-kit) [ $# -ge 2 ] || die 2 "REFUSED --compose-kit needs a folder"; COMPOSE_KIT=$(dotted "$2"); shift 2 ;;
	-h | --help) usage; exit 0 ;;
	*) die 2 "REFUSED unknown argument: $1" ;;
	esac
done
[ -n "$OUT" ] || { usage >&2; exit 2; }

[ "$COMPOSE" = 1 ] || [ -z "$COMPOSE_KIT" ] || die 2 "REFUSED --compose-kit is only for --compose"
case $OUT$KIT$FROM$COMPOSE_KIT in
*'|'* | *'
'*) die 2 "REFUSED a folder name holds a | or a newline" ;;
esac
absdir() { (cd "$1" 2> /dev/null && pwd -P) || return 1; }
[ -z "$KIT" ] || KIT=$(absdir "$KIT") || die 2 "REFUSED no kit folder $KIT"
[ -z "$FROM" ] || FROM=$(absdir "$FROM") || die 2 "REFUSED no folder $FROM"
[ -z "$COMPOSE_KIT" ] || COMPOSE_KIT=$(absdir "$COMPOSE_KIT") || die 2 "REFUSED no kit folder $COMPOSE_KIT"
for t in ar tar awk sort head wc cat tr mkdir rm mv cp dirname basename mktemp find id kill cut; do
	command -v "$t" > /dev/null 2>&1 || die 2 "REFUSED the base tool $t is not here"
done
if [ -z "$FROM" ] || [ -z "$KIT" ]; then command -v fetch > /dev/null 2>&1 || die 2 "REFUSED fetch(1) is not here; get the files another way and use --from and --kit"; fi

for v in KERNEL_DEB_SHA256 BUSYBOX_DEB_SHA256 MODULES_DEB_SHA256; do
	val=""
	eval "val=\${$v}"
	case $val in
	'') die 2 "REFUSED the SHA-256 of a download ($v) is not filled in in this script. Nothing was downloaded or changed." ;;
	*[!0-9a-f]*) die 2 "REFUSED $v is not 64 lower-case hex digits" ;;
	esac
	[ ${#val} -eq 64 ] || die 2 "REFUSED $v is not 64 lower-case hex digits"
done

hash_of() {
	if command -v sha256 > /dev/null 2>&1; then sha256 -q "$1"
	elif command -v sha256sum > /dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
	else shasum -a 256 "$1" | cut -d' ' -f1; fi
}
size_of() { wc -c < "$1" | tr -d ' '; }
regular_file() { [ -f "$1" ] && [ ! -L "$1" ]; }
# private_dir PATH: a real folder (not a link), owned by this user, mode exactly 0700.
UID_NUM=$(id -u)
private_dir() {
	[ -d "$1" ] && [ ! -L "$1" ] && [ "$(find "$1" -maxdepth 0 -user "$UID_NUM" -perm 700 -print)" = "$1" ]
}
ensure_dir() {
	if [ -e "$1" ] || [ -L "$1" ]; then
		private_dir "$1" || die 2 "REFUSED $1 must be a real folder of yours with mode 0700 (not a link)"
	else
		mkdir "$1" || die 5 "FAILED $1 could not be made"
	fi
}

check_kit() {
	for f in $KIT_FILES; do
		regular_file "$KIT/$f" || die 2 "REFUSED the kit has no plain file $f ($KIT)"
	done
}
# kit_is_ours: the kit's hs-launch and init are the ones this script was written for.
kit_is_ours() {
	for f in hs-launch init; do
		case $f in hs-launch) want=$KIT_HS_LAUNCH_SHA256 ;; *) want=$KIT_INIT_SHA256 ;; esac
		got=$(hash_of "$KIT/$f")
		[ "$got" = "$want" ] || die 3 "FAILED the kit in $KIT is not the kit this version of Hairspring is made for: its $f is $got, not $want. A kit from an older release (v0.1-RC3 or earlier) does not work with this script, because the guest programs and the image changed, and seeds found with the older image do not carry over to this one. Use the kit of $KIT_TAG, or build it with build_kit.sh from this source. Nothing was installed."
	done
}
if [ -n "$KIT" ]; then check_kit; kit_is_ours; elif [ -z "$KIT_TAG" ] || [ -z "$KIT_ARCHIVE_BYTES" ] || [ -z "$KIT_ARCHIVE_SHA256" ]; then
	die 2 "REFUSED no release of the kit is pinned in this script yet; build it with build_kit.sh and pass --kit DIR. Nothing was downloaded or changed."
fi

if [ "$COMPOSE" = 1 ]; then
	if [ -n "$COMPOSE_KIT" ]; then
		for f in hs-supervise NOTICE; do regular_file "$COMPOSE_KIT/$f" || die 2 "REFUSED the Compose kit has no plain file $f ($COMPOSE_KIT)"; done
	elif [ -z "$COMPOSE_KIT_ARCHIVE_BYTES" ] || [ -z "$COMPOSE_KIT_ARCHIVE_SHA256" ]; then
		die 2 "REFUSED no release has the Compose kit yet; build it with build_kit.sh --compose and pass --compose-kit DIR. Nothing was downloaded or changed."
	fi
fi

# The output folder.
case $(basename "$OUT") in . | .. | /) die 2 "REFUSED --out must name a folder, not . or .." ;; esac
if [ -e "$OUT" ] || [ -L "$OUT" ]; then
	private_dir "$OUT" || die 2 "REFUSED $OUT must be a real folder of yours with mode 0700 (not a link)"
	OUT=$(absdir "$OUT")
	regular_file "$OUT/.hs-guest-image" || die 2 "REFUSED $OUT exists and was not made by this script"
else
	parent=$(absdir "$(dirname "$OUT")") || die 2 "REFUSED the folder for $OUT does not exist"
	OUT=$parent/$(basename "$OUT")
	mkdir "$OUT" || die 5 "FAILED $OUT could not be made"
	: > "$OUT/.hs-guest-image" || die 5 "FAILED the marker file could not be written"
fi
case $OUT in *'|'* | *'
'*) die 2 "REFUSED a folder name holds a | or a newline" ;; esac
if [ -n "$FROM" ]; then
	case $FROM in "$OUT" | "$OUT"/*) die 2 "REFUSED --from must not be the output folder or inside it" ;; esac
fi

# One run at a time. A lock left by a run that is gone is reported, never removed for you.
if mkdir "$OUT/.lock" 2> /dev/null; then
	LOCKED=1
	printf '%s\n' "$$" > "$OUT/.lock/pid" || die 5 "FAILED the lock could not be written"
else
	other=$(cat "$OUT/.lock/pid" 2> /dev/null || :)
	if [ -n "$other" ] && kill -0 "$other" 2> /dev/null; then die 2 "REFUSED another run (process $other) is using $OUT"; fi
	die 2 "REFUSED $OUT/.lock exists and process ${other:-unknown} is not running: either a run ended without cleaning up or one is starting. If no run is going, remove $OUT/.lock yourself and run again."
fi

# verify_image DIR: the kernel and the image are there as plain files with the pinned size and SHA-256. Extra files are not looked at.
verify_image() {
	[ -d "$1" ] && [ ! -L "$1" ] || return 1
	regular_file "$1/$KERNEL_FILE" && [ "$(size_of "$1/$KERNEL_FILE")" = "$KERNEL_BYTES" ] && [ "$(hash_of "$1/$KERNEL_FILE")" = "$KERNEL_SHA256" ] || return 1
	regular_file "$1/initrd-both.cpio" && [ "$(size_of "$1/initrd-both.cpio")" = "$BOTH_BYTES" ] && [ "$(hash_of "$1/initrd-both.cpio")" = "$BOTH_SHA256" ] || return 1
}
announce() {
	say "$1 $OUT/image"
	say "  HAIRSPRING_DHYVE_KERNEL=$OUT/image/$KERNEL_FILE"
	say "  HAIRSPRING_DHYVE_INITRD=$OUT/image/initrd-both.cpio"
}
if verify_image "$OUT/image"; then announce "IMAGE-KEPT (already here, size and SHA-256 as pinned; nothing was changed)"; HAVE=1; [ "$COMPOSE" = 1 ] || exit 0; fi

# What will be downloaded, and the question. ASK is set when there is anything.
ASK=0
if [ "$HAVE" = 0 ] && { [ -z "$FROM" ] || [ -z "$KIT" ]; }; then
	ASK=1
	say "Hairspring builds its guest image from files that are downloaded now. Nothing is installed; the files are kept in"
	say "$OUT/dl and read, never run."
	say ""
	if [ -z "$FROM" ]; then
		say "  1. $KERNEL_DEB"
		say "     from   $SOURCE_URL/"
		say "     size   $KERNEL_DEB_BYTES bytes    licence  GPL-2.0 (the Linux kernel)"
		say "  2. $BUSYBOX_DEB"
		say "     from   $SOURCE_URL/"
		say "     size   $BUSYBOX_DEB_BYTES bytes    licence  GPL-2.0 (BusyBox)"
		say ""
		say "The addresses redirect: the files come through launchpad.net and launchpadlibrarian.net. The redirect is followed by"
		say "fetch(1), which cannot be told to refuse plain HTTP, so every file is checked against a pinned SHA-256 before it is opened."
		say "The source code of both is Ubuntu's to offer, from the same archive (packages linux and busybox)."
		say ""
	fi
	if [ -n "$KIT" ]; then cat "$KIT/NOTICE"; else
		say "  3. $KIT_ARCHIVE (our own programs and init scripts, with musl's licence)"
		say "     from   $KIT_URL/$KIT_TAG/"
		say "     size   $KIT_ARCHIVE_BYTES bytes"
	fi
	say ""
fi
if [ "$COMPOSE" = 1 ] && { [ -z "$FROM" ] || [ -z "$COMPOSE_KIT" ]; }; then
	ASK=1
	say "For targets of kind = \"compose\" (--compose, experimental):"
	if [ -z "$FROM" ]; then
		say "  *  $MODULES_DEB"
		say "     from   $SOURCE_URL/"
		say "     size   $MODULES_DEB_BYTES bytes    licence  GPL-2.0 (the Linux kernel; six of its modules are used)"
		say "     Through the same kind of redirect, and checked in the same way. Its source is Ubuntu's to offer (package linux)."
	fi
	if [ -z "$COMPOSE_KIT" ]; then
		say "  *  $COMPOSE_KIT_ARCHIVE (one more program of ours, with musl's licence)"
		say "     from   $KIT_URL/$KIT_TAG/"
		say "     size   $COMPOSE_KIT_ARCHIVE_BYTES bytes"
	fi
	say ""
fi
if [ "$ASK" = 1 ] && [ "$YES" != 1 ]; then
	printf 'Download these files? [y/N] '
	answer=""
	read -r answer || answer=""
	case $answer in y | Y | yes | YES) ;; *) DECLINED=1; say "Declined. Nothing was downloaded."; exit 1 ;; esac
fi

ensure_dir "$OUT/dl"

# get_file NAME BYTES SHA BASEURL: a verified copy of the file at OUT/dl/NAME. The bytes arrive in a mktemp name inside OUT/dl and
# are renamed only after the size and SHA-256 are right; a file already there that does not verify is not touched.
# The download did not finish. For the kit that may be because the release named by KIT_TAG does not exist yet (a source tree can be
# ahead of its release): running again will not help then.
download_failed() {
	if [ "$1" = "$KIT_ARCHIVE" ]; then
		die 4 "FAILED the download of $1 did not finish; nothing was kept. The release $KIT_TAG may not be out yet, and then running again will not help: build the kit with build_kit.sh (in this folder) and give it with --kit DIR."
	fi
	die 4 "FAILED the download of $1 did not finish; nothing was kept. Run again."
}
get_file() {
	name=$1 want_bytes=$2 want_sha=$3 base=$4
	dest=$OUT/dl/$name
	if [ -e "$dest" ] || [ -L "$dest" ]; then
		if regular_file "$dest" && [ "$(size_of "$dest")" = "$want_bytes" ] && [ "$(hash_of "$dest")" = "$want_sha" ]; then
			say "kept   $name (already here, size and SHA-256 as pinned)"
			return 0
		fi
		die 2 "REFUSED $dest is there but is not the pinned file; move it away yourself and run again (nothing was deleted)"
	fi
	PARTFILE=$(mktemp "$OUT/dl/.part.XXXXXX") || die 5 "FAILED a temporary file could not be made in $OUT/dl"
	if [ -n "$FROM" ]; then
		regular_file "$FROM/$name" || die 3 "FAILED $FROM/$name is not a plain file"
		cp "$FROM/$name" "$PARTFILE" || die 5 "FAILED $name could not be copied (disk full?)"
	else
		say "fetch  $name"
		fetch -q -S "$want_bytes" -o "$PARTFILE" "$base/$name" || download_failed "$name"
	fi
	regular_file "$PARTFILE" || die 3 "FAILED $name is not a plain file"
	got=$(size_of "$PARTFILE")
	[ "$got" = "$want_bytes" ] || die 3 "FAILED $name is $got bytes, not $want_bytes; it was not opened"
	got=$(hash_of "$PARTFILE")
	[ "$got" = "$want_sha" ] || die 3 "FAILED $name has SHA-256 $got, not $want_sha; it was not opened"
	mv -f "$PARTFILE" "$dest" || die 5 "FAILED $name could not be put in place"
	PARTFILE=""
	say "ok     $name (size and SHA-256 as pinned)"
}

WORK=$(mktemp -d "$OUT/.work.XXXXXX") || die 5 "FAILED a work folder could not be made in $OUT"
# deb_member DEB WORKDIR: unpacks the data member of a .deb into WORKDIR (control.tar.* is never opened) and prints its name.
deb_member() {
	mkdir -p "$2"
	members=$(ar t "$1") || die 3 "FAILED $1 is not an ar archive"
	count=0 data=""
	for m in $members; do
		count=$((count + 1))
		case $m in
		debian-binary | control.tar.gz | control.tar.xz | control.tar.zst | control.tar) ;;
		data.tar.gz | data.tar.xz | data.tar.zst | data.tar) data=$m ;;
		*) die 3 "FAILED $1 has an unexpected member: $m" ;;
		esac
	done
	[ "$count" -eq 3 ] && [ -n "$data" ] || die 3 "FAILED $1 does not have exactly the three members of a .deb"
	(cd "$2" && ar x "$1" debian-binary "$data") || die 3 "FAILED $1 could not be unpacked"
	for m in debian-binary "$data"; do regular_file "$2/$m" || die 3 "FAILED $1: $m is not a plain file"; done
	[ "$(head -c 3 "$2/debian-binary")" = "2.0" ] || die 3 "FAILED $1 is not a version 2.0 .deb"
	printf '%s' "$data"
}

# take_file DATA CANDIDATES MAXBYTES OUTFILE: exactly one of the candidate names must be in the archive, once, as a plain file;
# its bytes go to OUTFILE through standard output, at most MAXBYTES + 1 of them.
take_file() {
	data=$1 cands=$2 max=$3 outfile=$4
	tar -tf "$data" > "$data.names" || die 3 "FAILED the data archive could not be read"
	found=""
	for c in $cands; do
		n=$(awk -v c="$c" '$0 == c { n++ } END { print n + 0 }' "$data.names")
		[ "$n" -le 1 ] || die 3 "FAILED $c is in the archive more than once"
		if [ "$n" -eq 1 ]; then
			[ -z "$found" ] || die 3 "FAILED the archive has more than one of: $cands"
			found=$c
		fi
	done
	[ -n "$found" ] || die 3 "FAILED none of these is in the archive: $cands"
	tar -tvf "$data" | awk -v n="$found" 'substr($0, 1, 1) == "-" && $NF == n { c++ } END { exit c == 1 ? 0 : 1 }' \
		|| die 3 "FAILED $found is not a plain file (a link, a device or a folder is refused)"
	tar -xOf "$data" "$found" | head -c $((max + 1)) > "$outfile" || die 3 "FAILED $found could not be read"
}

# newc_write SPEC OUT: SPEC has one line `name|type|octal mode|source` for each entry (d folder, f file, l link; for a link the
# source is its target). The format and the policy are those of tools/cpio_newc.py `write --policy canonical`: names sorted
# bytewise, "." first, mtime 0, uid and gid 0, inodes from 1 in output order, link count 2 for a folder and 1 for the rest,
# device numbers 0, the whole archive padded to a multiple of 512 bytes.
pad() { # pad N: N zero bytes
	i=0
	while [ "$i" -lt "$1" ]; do printf '\000'; i=$((i + 1)); done
}
header() { # header INO MODE NLINK SIZE NAME
	printf '070701%08X%08X%08X%08X%08X%08X%08X%08X%08X%08X%08X%08X%08X' "$1" "$2" 0 0 "$3" 0 "$4" 0 0 0 0 $((${#5} + 1)) 0
	printf '%s\000' "$5"
	pad $(((4 - (110 + ${#5} + 1) % 4) % 4))
}
newc_write() {
	sort -t '|' -k1,1 "$1" > "$1.sorted"
	: > "$2"
	ino=0 total=0
	while IFS='|' read -r name type mode src; do
		ino=$((ino + 1))
		case $type in
		d) size=0 nlink=2 ;;
		f) size=$(size_of "$src") nlink=1 ;;
		l) size=${#src} nlink=1 ;;
		*) die 3 "FAILED bad entry type $type" ;;
		esac
		{
			header "$ino" $((0$mode)) "$nlink" "$size" "$name"
			case $type in f) cat "$src" ;; l) printf '%s' "$src" ;; esac
			pad $(((4 - size % 4) % 4))
		} >> "$2"
		total=$((total + 110 + ${#name} + 1 + (4 - (110 + ${#name} + 1) % 4) % 4 + size + (4 - size % 4) % 4))
	done < "$1.sorted"
	{
		header 0 0 1 0 'TRAILER!!!'
		total=$((total + 110 + 10 + 1 + (4 - (110 + 10 + 1) % 4) % 4))
		pad $(((512 - total % 512) % 512))
	} >> "$2"
}

# The ordinary image: OUT/image with the kernel and initrd-both.cpio.
make_image() {
	if [ -z "$KIT" ]; then
		get_file "$KIT_ARCHIVE" "$KIT_ARCHIVE_BYTES" "$KIT_ARCHIVE_SHA256" "$KIT_URL/$KIT_TAG"
		mkdir "$WORK/kit"
		tar -tvf "$OUT/dl/$KIT_ARCHIVE" > "$WORK/kit.list" || die 3 "FAILED the kit archive could not be read"
		# Only plain files with the kit's own names; anything else is refused before anything is written.
		awk -v ok=" $KIT_FILES MUSL-COPYRIGHT SHA256SUMS lost-update lost-update.c hairspring.toml " '
			substr($0, 1, 1) != "-" { bad = 1 }
			{ n = $NF; sub(/^\.\//, "", n); if (index(ok, " " n " ") == 0) bad = 1; c++ }
			END { exit (bad || c != 10) ? 1 : 0 }' "$WORK/kit.list" || die 3 "FAILED the kit archive holds something other than the ten plain files expected"
		(cd "$WORK/kit" && tar -xf "$OUT/dl/$KIT_ARCHIVE") || die 3 "FAILED the kit archive could not be unpacked"
		KIT=$WORK/kit
		check_kit
		kit_is_ours
	fi
	get_file "$KERNEL_DEB" "$KERNEL_DEB_BYTES" "$KERNEL_DEB_SHA256" "$SOURCE_URL"
	get_file "$BUSYBOX_DEB" "$BUSYBOX_DEB_BYTES" "$BUSYBOX_DEB_SHA256" "$SOURCE_URL"

	data=$(deb_member "$OUT/dl/$KERNEL_DEB" "$WORK/kernel")
	take_file "$WORK/kernel/$data" "./boot/$KERNEL_FILE boot/$KERNEL_FILE" "$KERNEL_BYTES" "$WORK/vmlinuz"
	data=$(deb_member "$OUT/dl/$BUSYBOX_DEB" "$WORK/busybox")
	take_file "$WORK/busybox/$data" "./usr/bin/busybox ./bin/busybox usr/bin/busybox bin/busybox" "$BUSYBOX_BYTES" "$WORK/busybox.bin"
	{ [ "$(size_of "$WORK/vmlinuz")" = "$KERNEL_BYTES" ] && [ "$(hash_of "$WORK/vmlinuz")" = "$KERNEL_SHA256" ]; } \
		|| die 3 "FAILED the kernel file in the .deb is not the pinned one ($KERNEL_SHA256)"
	{ [ "$(size_of "$WORK/busybox.bin")" = "$BUSYBOX_BYTES" ] && [ "$(hash_of "$WORK/busybox.bin")" = "$BUSYBOX_SHA256" ]; } \
		|| die 3 "FAILED the busybox file in the .deb is not the pinned one ($BUSYBOX_SHA256)"
	say "ok     both files inside the archives are the pinned ones"

	cat > "$WORK/base.spec" << EOF
.|d|40755|
bin|d|40755|
bin/busybox|f|100755|$WORK/busybox.bin
bin/mount|l|120755|busybox
bin/poweroff|l|120755|busybox
bin/printf|l|120755|busybox
bin/sh|l|120755|busybox
bin/sha256sum|l|120755|busybox
dev|d|40755|
hsctl3|f|100755|$KIT/hsctl3
init|f|100755|$KIT/base-init
proc|d|40755|
sys|d|40755|
tmp|d|40755|
EOF
	cat > "$WORK/extra.spec" << EOF
.|d|40755|
hs-launch|f|100755|$KIT/hs-launch
init|f|100755|$KIT/init
EOF
	newc_write "$WORK/base.spec" "$WORK/base.cpio"
	newc_write "$WORK/extra.spec" "$WORK/extra.cpio"
	cat "$WORK/base.cpio" "$WORK/extra.cpio" > "$WORK/initrd-both.cpio"

	{ [ "$(size_of "$WORK/base.cpio")" = "$BASE_BYTES" ] && [ "$(hash_of "$WORK/base.cpio")" = "$BASE_SHA256" ]; } \
		|| die 3 "FAILED the base image does not match the pinned one (want $BASE_SHA256, $BASE_BYTES bytes; got $(hash_of "$WORK/base.cpio"), $(size_of "$WORK/base.cpio") bytes). Nothing was installed."
	{ [ "$(size_of "$WORK/initrd-both.cpio")" = "$BOTH_BYTES" ] && [ "$(hash_of "$WORK/initrd-both.cpio")" = "$BOTH_SHA256" ]; } \
		|| die 3 "FAILED the image does not match the pinned one (want $BOTH_SHA256, $BOTH_BYTES bytes; got $(hash_of "$WORK/initrd-both.cpio"), $(size_of "$WORK/initrd-both.cpio") bytes). Nothing was installed."

	# Build beside the final place, check again, then rename. A finished image that did not verify is moved aside, never deleted.
	mkdir "$WORK/image"
	cp "$WORK/vmlinuz" "$WORK/image/$KERNEL_FILE" || die 5 "FAILED the kernel could not be copied (disk full?)"
	cp "$WORK/initrd-both.cpio" "$WORK/image/initrd-both.cpio" || die 5 "FAILED the image could not be copied (disk full?)"
	{
		printf '%s  %s\n' "$KERNEL_SHA256" "$KERNEL_FILE"
		printf '%s  %s\n' "$BOTH_SHA256" initrd-both.cpio
	} > "$WORK/image/SHA256SUMS" || die 5 "FAILED SHA256SUMS could not be written"
	verify_image "$WORK/image" || die 3 "FAILED the image beside the final place does not verify; nothing was put in place"
	if [ -e "$OUT/image" ] || [ -L "$OUT/image" ]; then
		aside=$(mktemp -d "$OUT/image.old.XXXXXX") || die 5 "FAILED a folder for the old image could not be made"
		mv "$OUT/image" "$aside/" || die 5 "FAILED the old image could not be moved aside"
		say "moved  the earlier $OUT/image to $aside (not deleted)"
	fi
	mv "$WORK/image" "$OUT/image" || die 5 "FAILED the image could not be put in place"
	announce IMAGE-BUILT
}

# The image for targets of kind = "compose": the ordinary one followed by one more archive with hs-supervise and the modules. It goes
# beside the ordinary one, which is not touched.
make_compose() {
	if [ -z "$COMPOSE_KIT" ]; then
		get_file "$COMPOSE_KIT_ARCHIVE" "$COMPOSE_KIT_ARCHIVE_BYTES" "$COMPOSE_KIT_ARCHIVE_SHA256" "$KIT_URL/$KIT_TAG"
		mkdir "$WORK/ckit"
		tar -tvf "$OUT/dl/$COMPOSE_KIT_ARCHIVE" > "$WORK/ckit.list" || die 3 "FAILED the Compose kit archive could not be read"
		awk -v ok=" MUSL-COPYRIGHT NOTICE SHA256SUMS hs-supervise " '
			substr($0, 1, 1) != "-" { bad = 1 }
			{ n = $NF; sub(/^\.\//, "", n); if (index(ok, " " n " ") == 0) bad = 1; c++ }
			END { exit (bad || c != 4) ? 1 : 0 }' "$WORK/ckit.list" || die 3 "FAILED the Compose kit archive holds something other than the four plain files expected"
		(cd "$WORK/ckit" && tar -xf "$OUT/dl/$COMPOSE_KIT_ARCHIVE") || die 3 "FAILED the Compose kit archive could not be unpacked"
		COMPOSE_KIT=$WORK/ckit
	fi
	get_file "$MODULES_DEB" "$MODULES_DEB_BYTES" "$MODULES_DEB_SHA256" "$SOURCE_URL"
	mdata=$(deb_member "$OUT/dl/$MODULES_DEB" "$WORK/modules")
	cat > "$WORK/compose.spec" << EOF
.|d|40755|
hs-launch|l|120755|hs-supervise
hs-modules|d|40755|
hs-supervise|f|100755|$COMPOSE_KIT/hs-supervise
EOF
	printf '%s\n' "$MODULE_FILES" > "$WORK/modules.list"
	while read -r m mbytes msha; do
		mfile=$(basename "$m").ko.zst
		take_file "$WORK/modules/$mdata" "./$MODULES_DIR/$m.ko.zst $MODULES_DIR/$m.ko.zst ./usr/$MODULES_DIR/$m.ko.zst usr/$MODULES_DIR/$m.ko.zst" "$mbytes" "$WORK/$mfile"
		{ [ "$(size_of "$WORK/$mfile")" = "$mbytes" ] && [ "$(hash_of "$WORK/$mfile")" = "$msha" ]; } || die 3 "FAILED the module $mfile in the .deb is not the pinned one ($msha)"
		printf 'hs-modules/%s|f|100644|%s\n' "$mfile" "$WORK/$mfile" >> "$WORK/compose.spec"
	done < "$WORK/modules.list"
	say "ok     the six modules inside the archive are the pinned ones"
	newc_write "$WORK/compose.spec" "$WORK/compose.cpio"
	cat "$OUT/image/initrd-both.cpio" "$WORK/compose.cpio" > "$WORK/initrd-compose.cpio" || die 5 "FAILED the Compose image could not be written (disk full?)"
	csha=$(hash_of "$WORK/initrd-compose.cpio")
	if [ -n "$COMPOSE_SHA256" ]; then
		{ [ "$(size_of "$WORK/initrd-compose.cpio")" = "$COMPOSE_BYTES" ] && [ "$csha" = "$COMPOSE_SHA256" ]; } \
			|| die 3 "FAILED the Compose image does not match the pinned one (want $COMPOSE_SHA256, $COMPOSE_BYTES bytes; got $csha, $(size_of "$WORK/initrd-compose.cpio") bytes). It was not installed."
	else
		say "note   this version has no pin for the Compose image: it holds the hs-supervise of your kit ($(hash_of "$COMPOSE_KIT/hs-supervise"))"
	fi
	cdest=$OUT/image/initrd-compose.cpio
	if regular_file "$cdest" && [ "$(hash_of "$cdest")" = "$csha" ]; then
		say "COMPOSE-IMAGE-KEPT (already here and the same) $cdest"
	else
		if [ -e "$cdest" ] || [ -L "$cdest" ]; then
			aside=$(mktemp -d "$OUT/image.old.XXXXXX") || die 5 "FAILED a folder for the old image could not be made"
			mv "$cdest" "$aside/" || die 5 "FAILED the old Compose image could not be moved aside"
			say "moved  the earlier $cdest to $aside (not deleted)"
		fi
		mv "$WORK/initrd-compose.cpio" "$cdest" || die 5 "FAILED the Compose image could not be put in place"
		say "COMPOSE-IMAGE-BUILT $cdest"
	fi
	say "  SHA-256 $csha"
	say "  HAIRSPRING_DHYVE_COMPOSE_INITRD=$cdest"
}

[ "$HAVE" = 1 ] || make_image
[ "$COMPOSE" = 0 ] || make_compose
