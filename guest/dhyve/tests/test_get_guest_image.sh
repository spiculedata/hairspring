#!/bin/sh
# Tests for get_guest_image.sh with small stand-in archives. No network: fetch(1) is replaced by a script on PATH.
# Usage: sh tests/test_get_guest_image.sh   (from guest/dhyve; needs ar, tar, awk, shasum or sha256, mktemp)
# shellcheck disable=SC2015,SC2086,SC2012,SC2010,SC2181
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
ORIG=${GFI_SCRIPT:-$HERE/get_guest_image.sh}
SCRIPT=""
T=$(mktemp -d "${TMPDIR:-/tmp}/gfi.XXXXXX")
trap 'rm -rf "$T"' EXIT
pass=0 fail=0
ok() { pass=$((pass + 1)); printf 'ok   %s\n' "$1"; }
bad() { fail=$((fail + 1)); printf 'FAIL %s\n' "$1"; }
sha() { if command -v sha256 > /dev/null 2>&1; then sha256 -q "$1"; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
size() { wc -c < "$1" | tr -d ' '; }
# expect NAME WANTED_EXIT -- command...
expect() {
	name=$1 want=$2; shift 3
	"$@" > "$T/out" 2>&1 < /dev/null
	got=$?
	if [ "$got" = "$want" ]; then ok "$name (exit $got)"; else bad "$name (exit $got, wanted $want)"; sed 's/^/     /' "$T/out"; fi
}
has() { if grep -q "$2" "$T/out"; then ok "$1"; else bad "$1 (no '$2' in output)"; fi; }

# Stand-in kit and inner files.
mkdir "$T/kit" "$T/dl" "$T/bin"
for f in hsctl3 hs-launch base-init init; do printf 'stand-in %s\n' "$f" > "$T/kit/$f"; done
printf 'Our programs: stand-in notice.\n' > "$T/kit/NOTICE"
printf 'stand-in kernel bytes\n' > "$T/vmlinuz"
printf 'stand-in busybox bytes\n' > "$T/busybox"

# mkdeb OUT DATAFILE-NAME: the data archive is made by the caller in $T/data.tar.gz.
mkdeb() {
	(cd "$T/w" && printf '2.0\n' > debian-binary && printf 'ctl\n' > control && tar -czf control.tar.gz control \
		&& rm -f "$1" && ar rcS "$1" debian-binary control.tar.gz data.tar.gz)
}
newdata() { # newdata NAME FILE: data.tar.gz holding FILE as NAME
	rm -rf "$T/w" && mkdir -p "$T/w/root/$(dirname "$1")" && cp "$2" "$T/w/root/$1"
	(cd "$T/w/root" && tar -czf ../data.tar.gz "$1")
}
newdata boot/vmlinuz-6.17.0-42-generic "$T/vmlinuz"; mkdeb "$T/dl/linux-image-6.17.0-42-generic_6.17.0-42.42+1_amd64.deb"
newdata usr/bin/busybox "$T/busybox"; mkdeb "$T/dl/busybox-static_1.36.1-6ubuntu3.1_amd64.deb"
K=$T/dl/linux-image-6.17.0-42-generic_6.17.0-42.42+1_amd64.deb
B=$T/dl/busybox-static_1.36.1-6ubuntu3.1_amd64.deb

# The script has no option to change its pins. Tests run a changed COPY of it, with the pinned lines replaced.
usepins() { # usepins FILE of VAR=value lines
	SCRIPT=$T/gfi_copy.sh
	sed "s|^PATH=/usr/bin.*|PATH=$T/bin:/usr/bin:/bin:/opt/homebrew/bin|" "$ORIG" > "$SCRIPT"
	while IFS='=' read -r k v; do
		[ -n "$k" ] || continue
		awk -v k="$k" -v v="$v" 'BEGIN { FS = OFS = "=" } $1 == k { print k "=" v; next } { print }' "$SCRIPT" > "$SCRIPT.n" && mv "$SCRIPT.n" "$SCRIPT"
	done < "$1"
}
# Pins for the stand-ins; the image pins are learned from a first run that is expected to fail.
writepins() {
	cat > "$T/pins" << P
KERNEL_DEB_BYTES=$(size "$K")
KERNEL_DEB_SHA256=$(sha "$K")
BUSYBOX_DEB_BYTES=$(size "$B")
BUSYBOX_DEB_SHA256=$(sha "$B")
KERNEL_BYTES=$(size "$T/vmlinuz")
KERNEL_SHA256=$(sha "$T/vmlinuz")
BUSYBOX_BYTES=$(size "$T/busybox")
BUSYBOX_SHA256=$(sha "$T/busybox")
BASE_BYTES=${1:-1}
BASE_SHA256=${2:-x}
BOTH_BYTES=${3:-1}
BOTH_SHA256=${4:-x}
KIT_HS_LAUNCH_SHA256=$(sha "$T/kit/hs-launch")
KIT_INIT_SHA256=$(sha "$T/kit/init")
P
	usepins "$T/pins"
}
writepins
expect "image that does not match the pins is refused" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o0" --from "$T/dl"
has "refusal says the image does not match the pinned one" "does not match the pinned one"
base_sha=$(sed -n 's/.*bytes; got \([0-9a-f]\{64\}\), \([0-9]*\) bytes).*/\1 \2/p' "$T/out")
set -- $base_sha
writepins "$2" "$1"
expect "base mismatch still stops" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o0b" --from "$T/dl"
# Build the real both-pin from the same stand-ins by building once with the base pin right and reading the both result.
sh "$SCRIPT" --kit "$T/kit" --out "$T/o0c" --from "$T/dl" > "$T/out" 2>&1
both=$(sed -n 's/.*the image does not match the pinned one (want .*bytes; got \([0-9a-f]\{64\}\), \([0-9]*\) bytes).*/\1 \2/p' "$T/out")
set -- $both
base_b=$(grep -o 'BASE_BYTES=[0-9]*' "$T/pins" | cut -d= -f2); base_s=$(grep -o 'BASE_SHA256=.*' "$T/pins" | cut -d= -f2)
writepins "$base_b" "$base_s" "$2" "$1"
expect "good run" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o1" --from "$T/dl"
[ "$(sha "$T/o1/image/initrd-both.cpio")" = "$1" ] && ok "image has the pinned sha" || bad "image sha"
[ "$(sha "$T/o1/image/vmlinuz-6.17.0-42-generic")" = "$(sha "$T/vmlinuz")" ] && ok "kernel copied" || bad "kernel copy"
[ "$(ls -ld "$T/o1" | cut -c1-10)" = "drwx------" ] && ok "folder is private (0700)" || bad "folder mode"
[ ! -e "$T/o1/work" ] && ok "work folder removed" || bad "work folder left"
a=$(sha "$T/o1/image/initrd-both.cpio")
expect "second run into the same folder" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o1" --from "$T/dl"
has "second run keeps the finished image" "IMAGE-KEPT"
mv "$T/o1/image" "$T/o1/image.moved"
expect "run with the image gone" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o1" --from "$T/dl"
has "downloaded files are used again" "^kept "
[ -d "$T/o1/image.moved" ] && ok "a folder the script did not make is left alone" || bad "foreign folder touched"
[ "$(sha "$T/o1/image/initrd-both.cpio")" = "$a" ] && ok "second run gives the same bytes" || bad "second run bytes"

# A kit from an older release (another hs-launch or init) is refused at once, with words a reader can act on, before anything
# is downloaded or written.
mkdir "$T/oldkit"; cp "$T/kit"/* "$T/oldkit/"
printf 'stand-in hs-launch of an older release\n' > "$T/oldkit/hs-launch"
expect "kit with another hs-launch is refused" 3 -- sh "$SCRIPT" --kit "$T/oldkit" --out "$T/oldout" --from "$T/dl"
has "old kit: says it is not the kit this version is made for" "is not the kit this version of Hairspring is made for"
has "old kit: names the file that differs" "its hs-launch is"
has "old kit: says older releases do not work" "older release"
has "old kit: says seeds do not carry over" "seeds found with the older image do not carry over"
has "old kit: says what to do" "build_kit.sh from this source"
has "old kit: says nothing was installed" "Nothing was installed"
[ ! -e "$T/oldout/image" ] && [ ! -e "$T/oldout/dl" ] && ok "old kit: nothing was downloaded or built" || bad "old kit: something was written"
mkdir "$T/oldkit2"; cp "$T/kit"/* "$T/oldkit2/"
printf 'stand-in init of an older release\n' > "$T/oldkit2/init"
expect "kit with another init is refused" 3 -- sh "$SCRIPT" --kit "$T/oldkit2" --out "$T/oldout2" --from "$T/dl"
has "old kit: init is named too" "its init is"

# Bad hash: one byte changed, same size.
mkdir "$T/dlbad"; cp "$T/dl"/* "$T/dlbad/"
printf 'X' | dd of="$T/dlbad/$(basename "$K")" bs=1 seek=100 conv=notrunc 2> /dev/null
expect "bad hash" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o2" --from "$T/dlbad"
has "bad hash is said before opening" "it was not opened"
[ ! -e "$T/o2/work" ] && [ ! -e "$T/o2/dl/$(basename "$K")" ] && ok "bad file is not kept" || bad "bad file kept"
# Short file.
mkdir "$T/dlshort"; cp "$T/dl"/* "$T/dlshort/"
head -c 50 "$K" > "$T/dlshort/$(basename "$K")"
expect "short file" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o3" --from "$T/dlshort"
has "short file says its size" "bytes, not"
# A link in place of the file.
mkdir "$T/dllink"; cp "$T/dl"/* "$T/dllink/"; rm "$T/dllink/$(basename "$K")"; ln -s "$K" "$T/dllink/$(basename "$K")"
expect "--from file that is a link" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o4" --from "$T/dllink"

# Archives that hold the wrong thing; the .deb hash is re-pinned so the check reaches the inner file.
badarchive() { # badarchive LABEL WANTED_EXIT : uses the data.tar.gz in $T/w and re-pins
	mkdeb "$T/dlx/$(basename "$K")"
	cp "$T/dlx/$(basename "$K")" "$T/kx.deb"
	sed -e "s/^KERNEL_DEB_BYTES=.*/KERNEL_DEB_BYTES=$(size "$T/kx.deb")/" -e "s/^KERNEL_DEB_SHA256=.*/KERNEL_DEB_SHA256=$(sha "$T/kx.deb")/" "$T/pins" > "$T/pinsx"; usepins "$T/pinsx"
	rm -rf "$T/ox"
	expect "$1" "$2" -- sh "$SCRIPT" --kit "$T/kit" --out "$T/ox" --from "$T/dlx"
}
mkdir "$T/dlx"; cp "$T/dl"/* "$T/dlx/"
printf 'not the kernel\n' > "$T/other"
newdata boot/vmlinuz-6.17.0-42-generic "$T/other"; badarchive "inner file differs from the pinned one" 3
has "names the inner check" "is not the pinned one"
# Link in place of the file.
rm -rf "$T/w"; mkdir -p "$T/w/root/boot"; ln -s /etc/passwd "$T/w/root/boot/vmlinuz-6.17.0-42-generic"
(cd "$T/w/root" && tar -czf ../data.tar.gz boot/vmlinuz-6.17.0-42-generic); badarchive "symbolic link as the kernel file" 3
has "link is refused as not a plain file" "not a plain file"
# Name that leaves the folder: only a ../ form exists, so the real name is missing.
rm -rf "$T/w"; mkdir -p "$T/w/root/sub"; cp "$T/vmlinuz" "$T/w/root/vmlinuz-6.17.0-42-generic"
(cd "$T/w/root/sub" && tar -czf ../../data.tar.gz ../vmlinuz-6.17.0-42-generic 2> /dev/null || tar --no-recursion -czPf ../../data.tar.gz ../vmlinuz-6.17.0-42-generic)
badarchive "../ path is never taken" 3
has "../ path leaves the wanted name missing" "none of these is in the archive"
[ ! -e "$T/ox/vmlinuz-6.17.0-42-generic" ] && [ ! -e "$T/vmlinuz-6.17.0-42-generic" ] && ok "nothing written outside the folder" || bad "file written outside"
# Same name twice.
rm -rf "$T/w"; mkdir -p "$T/w/root/boot"; cp "$T/vmlinuz" "$T/w/root/boot/vmlinuz-6.17.0-42-generic"
(cd "$T/w/root" && tar -cf ../d.tar boot/vmlinuz-6.17.0-42-generic && cp ../d.tar ../d2.tar && tar -rf ../d2.tar boot/vmlinuz-6.17.0-42-generic && gzip -c ../d2.tar > ../data.tar.gz)
badarchive "same file twice" 3
has "duplicate is said" "more than once"
# Extra ar member (a maintainer script cannot be one, but anything unexpected is refused).
rm -rf "$T/w"; newdata boot/vmlinuz-6.17.0-42-generic "$T/vmlinuz"
(cd "$T/w" && printf '2.0\n' > debian-binary && printf 'c\n' > control && tar -czf control.tar.gz control && printf 'x\n' > extra && ar rcS "$T/dlx/$(basename "$K")" debian-binary control.tar.gz data.tar.gz extra)
cp "$T/dlx/$(basename "$K")" "$T/kx.deb"
sed -e "s/^KERNEL_DEB_BYTES=.*/KERNEL_DEB_BYTES=$(size "$T/kx.deb")/" -e "s/^KERNEL_DEB_SHA256=.*/KERNEL_DEB_SHA256=$(sha "$T/kx.deb")/" "$T/pins" > "$T/pinsx"; usepins "$T/pinsx"
rm -rf "$T/ox"
expect "unexpected .deb member" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/ox" --from "$T/dlx"
has "member is named" "unexpected member"

usepins "$T/pins"
# Download path with a stand-in fetch(1).
cat > "$T/bin/fetch" << 'F'
#!/bin/sh
# stand-in: fetch -q -S SIZE -o OUT URL
out=$5; url=$6; name=${url##*/}
case $FAKE_MODE in
good) cp "$FAKE_DIR/$name" "$out" ;;
sleep) echo $$ > "$FAKE_DIR/fetch.pid"; exec sleep 30 ;;
cut) head -c 1000 "$FAKE_DIR/$name" > "$out"; exit 1 ;;
esac
F
chmod +x "$T/bin/fetch"
FAKE_DIR=$T/dl; export FAKE_DIR
FAKE_MODE="cut"; export FAKE_MODE
expect "interrupted download" 4 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o5" --yes
has "interrupted download is reported" "did not finish"
ls "$T/o5/dl" | grep -q . && bad "partial file kept" || ok "no partial file kept"
FAKE_MODE="good"
expect "run again after the interruption" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/o5" --yes
has "the prompt text shows name, source, size and licence" "GPL-2.0"
# Prompt: decline, and accept.
printf 'n\n' > "$T/no"; printf 'y\n' > "$T/yes"
sh "$SCRIPT" --kit "$T/kit" --out "$T/o6" < "$T/no" > "$T/out" 2>&1; [ $? = 1 ] && ok "declined at the prompt (exit 1)" || bad "decline exit"
[ ! -e "$T/o6/dl/$(basename "$K")" ] && ok "declining downloads nothing" || bad "download after decline"
sh "$SCRIPT" --kit "$T/kit" --out "$T/o7" < "$T/yes" > "$T/out" 2>&1; [ $? = 0 ] && ok "accepted at the prompt" || bad "accept"

# Refusals.
sed -e 's/^KERNEL_DEB_SHA256=.*/KERNEL_DEB_SHA256=""/' "$ORIG" > "$T/blank.sh"
expect "blank hash refuses" 2 -- sh "$T/blank.sh" --kit "$T/kit" --out "$T/o8" --from "$T/dl"
has "blank hash says nothing was done" "Nothing was downloaded or changed"
[ ! -e "$T/o8" ] && ok "blank hash makes no folder" || bad "folder made"
mkdir "$T/foreign"; chmod 700 "$T/foreign"
expect "folder not made by the script" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/foreign" --from "$T/dl"
ln -s "$T/foreign" "$T/linkout"
expect "--out that is a link" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/linkout" --from "$T/dl"
cp -R "$T/kit" "$T/kitlink"; rm "$T/kitlink/init"; ln -s "$T/kitlink/hsctl3" "$T/kitlink/init"
expect "kit file that is a link" 2 -- sh "$SCRIPT" --kit "$T/kitlink" --out "$T/o9" --from "$T/dl"
expect "unknown argument" 2 -- sh "$SCRIPT" --nope
expect "--pins is not an option" 2 -- sh "$ORIG" --kit "$T/kit" --out "$T/o10" --pins "$T/pins"
grep -q -- "--pins\|PINS" "$ORIG" && bad "script still mentions pins" || ok "script has no pins option"

# ---- Security cases (a reused folder, links, CDPATH, names that begin with -, locks, --from, full disk, signals) ----
FAKE_MODE="good"
rm -rf "$T/s1"; sh "$SCRIPT" --kit "$T/kit" --out "$T/s1" --from "$T/dl" > /dev/null 2>&1
chmod 777 "$T/s1"
expect "reused folder with mode 0777 is refused" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s1" --from "$T/dl"
chmod 700 "$T/s1"
rm -rf "$T/s2"; sh "$SCRIPT" --kit "$T/kit" --out "$T/s2" --from "$T/dl" > /dev/null 2>&1
rm -rf "$T/s2/image"; mv "$T/s2/dl" "$T/s2/dl.real"; ln -s "$T/s2/dl.real" "$T/s2/dl"
expect "a dl folder that is a link is refused" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s2" --from "$T/dl"
rm -rf "$T/s3"; mkdir "$T/s3"; chmod 700 "$T/s3"; : > "$T/s3/.hs-guest-image"; mkdir "$T/s3/dl"; chmod 700 "$T/s3/dl"
printf 'precious\n' > "$T/outside"
ln -s "$T/outside" "$T/s3/dl/$(basename "$B").part"; ln -s "$T/outside" "$T/s3/dl/.part"
expect "a .part link is not followed" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s3" --from "$T/dl"
[ "$(cat "$T/outside")" = precious ] && ok "the file outside was not overwritten" || bad "outside file overwritten"
mkdir "$T/cwd"
(cd "$T/cwd" && mkdir -p "$T/cdp/s4" && CDPATH="$T/cdp" sh "$SCRIPT" --kit "$T/kit" --out s4 --from "$T/dl" > "$T/out" 2>&1)
[ -f "$T/cwd/s4/image/initrd-both.cpio" ] && [ ! -e "$T/cdp/s4/image" ] && ok "CDPATH does not move the output" || bad "CDPATH changed where it built"
(cd "$T/cwd" && sh "$SCRIPT" --kit "$T/kit" --out -x --from "$T/dl" > "$T/out" 2>&1)
[ -f "$T/cwd/-x/image/initrd-both.cpio" ] && ok "--out -x builds in ./-x" || bad "--out -x went elsewhere"
rm -rf "$T/s5"; sh "$SCRIPT" --kit "$T/kit" --out "$T/s5" --from "$T/dl" > /dev/null 2>&1
rm -rf "$T/s5/image"; mkdir "$T/s5/image"; printf 'mine\n' > "$T/s5/image/notes.txt"
expect "unverified image folder with a user file" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s5" --from "$T/dl"
has "the old folder is reported as moved, not deleted" "not deleted"
[ -f "$T/s5/image/initrd-both.cpio" ] && [ "$(cat "$T"/s5/image.old.*/image/notes.txt)" = mine ] && ok "the user's file survives" || bad "user's file lost"
printf 'keep me\n' > "$T/s5/image/extra.txt"
expect "verified image with an extra file is kept" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s5" --from "$T/dl"
[ -f "$T/s5/image/extra.txt" ] && ok "extra file in a kept image is untouched" || bad "extra file removed"
rm -rf "$T/s6"; sh "$SCRIPT" --kit "$T/kit" --out "$T/s6" --from "$T/dl" > /dev/null 2>&1; rm -rf "$T/s6/image"
mkdir "$T/s6/.lock"; echo 999999 > "$T/s6/.lock/pid"
expect "stale lock is reported" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s6" --from "$T/dl"
has "stale lock says to remove it yourself" "remove .*yourself"
[ -d "$T/s6/.lock" ] && ok "stale lock is not removed for you" || bad "lock removed"
echo $$ > "$T/s6/.lock/pid"
expect "live lock is refused" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s6" --from "$T/dl"
has "live lock names the other run" "another run"
rm -rf "$T/s6/.lock"
expect "--from the output's own dl is refused" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s6" --from "$T/s6/dl"
[ -f "$T/s6/dl/$(basename "$K")" ] && ok "nothing in dl was deleted" || bad "dl file deleted"
# A full disk: stand-in cp and sort that fail must give 5, not 1.
rm -rf "$T/s7"; printf '#!/bin/sh\nexit 1\n' > "$T/bin/cp"; chmod +x "$T/bin/cp"
expect "failed copy gives 5" 5 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s7" --from "$T/dl"
rm "$T/bin/cp"
rm -rf "$T/s8"; printf '#!/bin/sh\nexit 1\n' > "$T/bin/sort"; chmod +x "$T/bin/sort"
expect "an unexpected failure gives 5, not 1" 5 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/s8" --from "$T/dl"
rm "$T/bin/sort"
# Signals: HUP during a download removes the temporary file and the lock.
rm -rf "$T/s9"; FAKE_MODE="sleep"
sh "$SCRIPT" --kit "$T/kit" --out "$T/s9" --yes > "$T/out" 2>&1 &
pid=$!
n=0; while [ ! -f "$T/dl/fetch.pid" ] && [ $n -lt 50 ]; do sleep 0.2; n=$((n + 1)); done
kill -HUP "$pid"; kill "$(cat "$T/dl/fetch.pid")" 2> /dev/null
wait "$pid"; hup=$?
[ "$hup" = 129 ] && ok "HUP ends the run (129)" || bad "HUP status $hup"
[ ! -e "$T/s9/.lock" ] && ok "HUP leaves no lock" || bad "lock left after HUP"
ls "$T/s9/dl/.part."* > /dev/null 2>&1 && bad "temporary file left after HUP" || ok "HUP leaves no temporary file"
rm -f "$T/dl/fetch.pid"; FAKE_MODE="good"
# Archives cut short: the .deb itself, and its data member.
mkdir "$T/dlcut"; cp "$T/dl"/* "$T/dlcut/"
rm -rf "$T/w"; newdata boot/vmlinuz-6.17.0-42-generic "$T/vmlinuz"; mkdeb "$T/w/k.deb"
head -c 150 "$T/w/k.deb" > "$T/dlcut/$(basename "$K")"
sed -e "s/^KERNEL_DEB_BYTES=.*/KERNEL_DEB_BYTES=$(size "$T/dlcut/$(basename "$K")")/" -e "s/^KERNEL_DEB_SHA256=.*/KERNEL_DEB_SHA256=$(sha "$T/dlcut/$(basename "$K")")/" "$T/pins" > "$T/pinsc"; usepins "$T/pinsc"
rm -rf "$T/sa"
expect "a truncated .deb" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/sa" --from "$T/dlcut"
rm -rf "$T/w"; newdata boot/vmlinuz-6.17.0-42-generic "$T/vmlinuz"; head -c 60 "$T/w/data.tar.gz" > "$T/w/d.cut"; mv "$T/w/d.cut" "$T/w/data.tar.gz"; mkdeb "$T/dlcut/$(basename "$K")"
sed -e "s/^KERNEL_DEB_BYTES=.*/KERNEL_DEB_BYTES=$(size "$T/dlcut/$(basename "$K")")/" -e "s/^KERNEL_DEB_SHA256=.*/KERNEL_DEB_SHA256=$(sha "$T/dlcut/$(basename "$K")")/" "$T/pins" > "$T/pinsc"; usepins "$T/pinsc"
rm -rf "$T/sb"
expect "a truncated data archive" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/sb" --from "$T/dlcut"
usepins "$T/pins"
rm -rf "$T/sc"; printf 'n\n' > "$T/no"
expect "the prompt says where files come from" 1 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/sc" < "$T/no"

# ---- The kit from a release: pinned by name, size and hash; only the ten plain files ----
sed 's/^KIT_TAG=.*/KIT_TAG=""/' "$ORIG" > "$T/notag.sh"
expect "no --kit and no release pinned" 2 -- sh "$T/notag.sh" --out "$T/k0" --from "$T/dl"
rm -rf "$T/kitsrc"; mkdir "$T/kitsrc"; cp "$T/kit"/* "$T/kitsrc/"; printf 'm\n' > "$T/kitsrc/MUSL-COPYRIGHT"; printf 'sums\n' > "$T/kitsrc/SHA256SUMS"
printf 'prog\n' > "$T/kitsrc/lost-update"; printf 'src\n' > "$T/kitsrc/lost-update.c"; printf 'cfg\n' > "$T/kitsrc/hairspring.toml"
KITFILES="MUSL-COPYRIGHT NOTICE SHA256SUMS base-init hairspring.toml hs-launch hsctl3 init lost-update lost-update.c"
KA=hairspring-dhyve-guest-kit.tar.gz
mkkit() { (cd "$T/kitsrc" && tar -czf "$T/dl/$KA" "$@"); }
kitpins() {
	cp "$T/pins" "$T/pinsk"
	printf 'KIT_TAG=v0\nKIT_ARCHIVE_BYTES=%s\nKIT_ARCHIVE_SHA256=%s\n' "$(size "$T/dl/$KA")" "$(sha "$T/dl/$KA")" >> "$T/pinsk"
	usepins "$T/pinsk"
}
mkkit $KITFILES; kitpins
FAKE_MODE="good"
expect "kit downloaded from the release by name and hash" 0 -- sh "$SCRIPT" --out "$T/k1" --yes
printf 'x\n' > "$T/kitsrc/extra"
(cd "$T/kitsrc" && tar -czf "$T/dl/$KA" $KITFILES extra); kitpins
expect "kit with an extra file is refused" 3 -- sh "$SCRIPT" --out "$T/k2" --yes
rm -f "$T/kitsrc/extra"; ln -s /etc/passwd "$T/kitsrc/MUSL-COPYRIGHT.l"; rm "$T/kitsrc/MUSL-COPYRIGHT"; ln -s /etc/passwd "$T/kitsrc/MUSL-COPYRIGHT"
(cd "$T/kitsrc" && tar -czf "$T/dl/$KA" $KITFILES); kitpins
expect "kit holding a link is refused" 3 -- sh "$SCRIPT" --out "$T/k3" --yes
printf 'garbage' > "$T/dl/$KA"; kitpins
expect "kit that is not an archive" 3 -- sh "$SCRIPT" --out "$T/k4" --yes

# The release is not there (the download fails): the message says the release may not be out yet, and what to do instead.
mkkit $KITFILES; kitpins
FAKE_MODE="cut"
expect "kit download that fails" 4 -- sh "$SCRIPT" --out "$T/k6" --yes
has "failed kit download: says the release may not be out" "may not be out yet"
has "failed kit download: names the release" "release v0 "
has "failed kit download: names --kit and build_kit.sh" "build_kit.sh"
has "failed kit download: names --kit" "give it with --kit DIR"
FAKE_MODE="good"

# --from still needs the kit: without --kit it is downloaded, and that is asked about.
mkkit $KITFILES; kitpins
rm -rf "$T/k5"
expect "--from without --kit asks before downloading the kit" 1 -- sh "$SCRIPT" --out "$T/k5" --from "$T/dl" < "$T/no"
has "the prompt names the kit" "hairspring-dhyve-guest-kit"

# ---- --compose: one more package, one more kit, one more image; the ordinary image stays as it is ----
M=$T/dl/linux-modules-6.17.0-42-generic_6.17.0-42.42_amd64.deb
MODS="drivers/net/veth fs/overlayfs/overlay net/802/stp net/bridge/bridge net/llc/llc net/sched/sch_netem"
MD=lib/modules/6.17.0-42-generic/kernel
mkmods() { # mkmods LINKED: the data archive with six stand-in modules, one of them a link when it is named
	rm -rf "$T/w"
	for m in $MODS; do
		mkdir -p "$T/w/root/$MD/$(dirname "$m")"
		if [ "$m" = "${1:-}" ]; then ln -s /etc/passwd "$T/w/root/$MD/$m.ko.zst"; else printf 'module %s\n' "$m" > "$T/w/root/$MD/$m.ko.zst"; fi
	done
	(cd "$T/w/root" && tar -cf ../data.tar ./lib)
	(cd "$T/w" && printf '2.0\n' > debian-binary && printf 'ctl\n' > control && tar -cf control.tar control && rm -f "$M" && ar rcS "$M" debian-binary control.tar data.tar)
}
composepins() { # composepins [KIT-BYTES KIT-SHA IMAGE-BYTES IMAGE-SHA]
	cp "$T/pins" "$T/pinsm"
	printf 'MODULES_DEB_BYTES=%s\nMODULES_DEB_SHA256=%s\n' "$(size "$M")" "$(sha "$M")" >> "$T/pinsm"
	[ $# = 0 ] || printf 'COMPOSE_KIT_ARCHIVE_BYTES=%s\nCOMPOSE_KIT_ARCHIVE_SHA256=%s\nCOMPOSE_BYTES=%s\nCOMPOSE_SHA256=%s\n' "$1" "$2" "$3" "$4" >> "$T/pinsm"
	usepins "$T/pinsm"
	# The table of modules has several lines, so it is replaced as a whole.
	for m in $MODS; do printf 'module %s\n' "$m" > "$T/one"; printf '%s %s %s\n' "$m" "$(size "$T/one")" "$(sha "$T/one")"; done > "$T/table"
	awk -v table="$T/table" '/^MODULE_FILES="/ { printf "MODULE_FILES=\""; n = 0; while ((getline l < table) > 0) printf "%s%s", (n++ ? "\n" : ""), l; print "\""; skip = 1 }
		skip { if (/"$/ && !/^MODULE_FILES="[^"]*$/) skip = 0; next } { print }' "$SCRIPT" > "$SCRIPT.n" && mv "$SCRIPT.n" "$SCRIPT"
}
FAKE_MODE="good"
mkmods; composepins
mkdir "$T/ckit"; printf 'stand-in hs-supervise\n' > "$T/ckit/hs-supervise"; printf 'notice\n' > "$T/ckit/NOTICE"
expect "--compose without a pinned kit is refused" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c0" --from "$T/dl" --compose
has "it says how to build the kit" "build_kit.sh --compose"
[ ! -e "$T/c0" ] && ok "and makes no folder" || bad "folder made"
expect "--compose-kit without --compose is refused" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c0" --from "$T/dl" --compose-kit "$T/ckit"
expect "a Compose kit without the program is refused" 2 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c0" --from "$T/dl" --compose --compose-kit "$T/kit"
expect "a run without --compose" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c1" --from "$T/dl"
grep -q -i compose "$T/out" && bad "it speaks of Compose" || ok "it says nothing of Compose"
[ ! -e "$T/c1/image/initrd-compose.cpio" ] && [ ! -e "$T/c1/dl/$(basename "$M")" ] && ok "and has nothing of it" || bad "Compose files without --compose"
plain=$(sha "$T/c1/image/initrd-both.cpio")
expect "--compose added to a finished image" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c1" --from "$T/dl" --compose --compose-kit "$T/ckit"
has "the ordinary image is kept" "IMAGE-KEPT"
has "the Compose image is built" "COMPOSE-IMAGE-BUILT"
has "it names the setting" "HAIRSPRING_DHYVE_COMPOSE_INITRD="
has "it says that the image has no pin" "no pin for the Compose image"
expect "--compose from nothing" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c2" --from "$T/dl" --compose --compose-kit "$T/ckit"
[ "$(sha "$T/c1/image/initrd-both.cpio")" = "$plain" ] && [ "$(sha "$T/c2/image/initrd-both.cpio")" = "$plain" ] && ok "the ordinary image has the same bytes" || bad "ordinary image changed"
cmp -s "$T/c1/image/initrd-compose.cpio" "$T/c2/image/initrd-compose.cpio" && ok "both ways give the same Compose image" || bad "Compose images differ"
expect "--compose again" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c2" --from "$T/dl" --compose --compose-kit "$T/ckit"
has "the same Compose image is kept" "COMPOSE-IMAGE-KEPT"
# The same bytes as the writer that build_image.sh uses.
mkdir -p "$T/tree/hs-modules"; cp "$T/ckit/hs-supervise" "$T/tree/"; ln -s hs-supervise "$T/tree/hs-launch"
for m in $MODS; do printf 'module %s\n' "$m" > "$T/tree/hs-modules/$(basename "$m").ko.zst"; chmod 644 "$T/tree/hs-modules/$(basename "$m").ko.zst"; done
chmod 755 "$T/tree" "$T/tree/hs-modules" "$T/tree/hs-supervise"
python3 -B "$HERE/tools/cpio_newc.py" write "$T/tree" "$T/tree.cpio" --policy canonical > /dev/null
cat "$T/c2/image/initrd-both.cpio" "$T/tree.cpio" | cmp -s - "$T/c2/image/initrd-compose.cpio" && ok "the archive is the one build_image.sh writes" || bad "archive differs from cpio_newc.py"
# Another program in the kit: the earlier image is moved aside.
printf 'another hs-supervise\n' > "$T/ckit/hs-supervise"
expect "another Compose kit" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c2" --from "$T/dl" --compose --compose-kit "$T/ckit"
has "the earlier Compose image is not deleted" "not deleted"
[ "$(sha "$T/c2/image/initrd-both.cpio")" = "$plain" ] && ok "the ordinary image is untouched" || bad "ordinary image changed"
# Asking.
expect "--compose asks before a download" 1 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c1" --compose --compose-kit "$T/ckit" < "$T/no"
has "the package, its size and licence are shown" "linux-modules-6.17.0-42"
grep -q "busybox-static" "$T/out" && bad "it asks for files it does not need" || ok "it asks only for what is missing"
# A Compose kit from a release, once one is pinned.
CA=hairspring-dhyve-compose-kit.tar.gz
printf 'm\n' > "$T/ckit/MUSL-COPYRIGHT"; printf 's\n' > "$T/ckit/SHA256SUMS"
(cd "$T/ckit" && tar -czf "$T/dl/$CA" MUSL-COPYRIGHT NOTICE SHA256SUMS hs-supervise)
composepins "$(size "$T/dl/$CA")" "$(sha "$T/dl/$CA")" "$(size "$T/c2/image/initrd-compose.cpio")" "$(sha "$T/c2/image/initrd-compose.cpio")"
expect "the Compose kit from a release" 0 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c3" --yes --compose
cmp -s "$T/c2/image/initrd-compose.cpio" "$T/c3/image/initrd-compose.cpio" && ok "it gives the pinned image" || bad "image from the release kit"
composepins "$(size "$T/dl/$CA")" "$(sha "$T/dl/$CA")" 1 x
expect "a Compose image that is not the pinned one" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c4" --yes --compose
[ -f "$T/c4/image/initrd-both.cpio" ] && [ ! -e "$T/c4/image/initrd-compose.cpio" ] && ok "it is not installed, the ordinary one is" || bad "wrong image installed"
(cd "$T/ckit" && printf 'x\n' > extra && tar -czf "$T/dl/$CA" MUSL-COPYRIGHT NOTICE SHA256SUMS extra); composepins "$(size "$T/dl/$CA")" "$(sha "$T/dl/$CA")" 1 x
expect "a Compose kit with another file" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c5" --yes --compose
# A module that is a link, and one that is not the pinned one.
mkmods net/llc/llc; composepins
expect "a module that is a link" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c6" --from "$T/dl" --compose --compose-kit "$T/ckit"
has "it is refused as not a plain file" "not a plain file"
mkmods; composepins; sed 's/^net\/802\/stp \([0-9]*\) ./net\/802\/stp \1 0/' "$SCRIPT" > "$SCRIPT.n" && mv "$SCRIPT.n" "$SCRIPT"
expect "a module that is not the pinned one" 3 -- sh "$SCRIPT" --kit "$T/kit" --out "$T/c7" --from "$T/dl" --compose --compose-kit "$T/ckit"
has "it is named" "the module stp.ko.zst"
# This script works alone, so it has the pins of the modules a second time.
# shellcheck source=/dev/null
want=$(. "$HERE/compose.sh"; printf '%s\n' "$MODULE_PINS" | sort)
have=$(awk '/^MODULE_FILES="/ { on = 1; sub(/^MODULE_FILES="/, "") } on { last = /"$/; sub(/"$/, ""); n = split($1, p, "/"); print p[n], $3; if (last) exit }' "$ORIG" | sort)
[ -n "$want" ] && [ "$want" = "$have" ] && ok "the module pins are those of compose.sh" || bad "module pins differ from compose.sh"

printf '\n%s passed, %s failed\n' "$pass" "$fail"
[ "$fail" = 0 ]
