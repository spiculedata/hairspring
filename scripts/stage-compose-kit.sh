#!/bin/sh
# For the release workflow: puts the Compose kit (experimental, build_kit.sh --compose) among the release's files, if one is pinned.
#   stage-compose-kit.sh ARCHIVE DIST [SCRIPT]     SCRIPT: guest/dhyve/get_guest_image.sh, which has the pins
# With empty pins nothing is attached, and that is no error: get_guest_image.sh then never asks a release for it. With pins the archive
# must be the pinned one. Half of the pins is an error.
set -eu
ARCHIVE=${1:?an archive}; DIST=${2:?a folder}; SCRIPT=${3:-$(dirname "$0")/../guest/dhyve/get_guest_image.sh}
NAME=hairspring-dhyve-compose-kit.tar.gz
sha() { if command -v sha256sum > /dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
pin() {
	[ "$(grep -c "^$1=" "$SCRIPT")" = 1 ] || { echo "$SCRIPT has no single line $1=" >&2; exit 1; }
	sed -n "s/^$1=//p" "$SCRIPT" | tr -d '"'
}
kit_sha=$(pin COMPOSE_KIT_ARCHIVE_SHA256) kit_bytes=$(pin COMPOSE_KIT_ARCHIVE_BYTES)
image_sha=$(pin COMPOSE_SHA256) image_bytes=$(pin COMPOSE_BYTES)
got_sha=$(sha "$ARCHIVE") got_bytes=$(wc -c < "$ARCHIVE" | tr -d ' ')
echo "Compose kit built: $got_sha $got_bytes bytes; pinned: ${kit_sha:-none} ${kit_bytes:-}"
if [ -z "$kit_sha$kit_bytes$image_sha$image_bytes" ]; then
	echo "No Compose kit is pinned in get_guest_image.sh, so this release does not get one."
	exit 0
fi
if [ -z "$kit_sha" ] || [ -z "$kit_bytes" ] || [ -z "$image_sha" ] || [ -z "$image_bytes" ]; then
	echo "Set all four COMPOSE_ pins in get_guest_image.sh, or none." >&2
	exit 1
fi
if [ "$got_sha" != "$kit_sha" ] || [ "$got_bytes" != "$kit_bytes" ]; then
	echo "The Compose kit is not the pinned one. When its sources have changed, change its pins with them." >&2
	exit 1
fi
cp "$ARCHIVE" "$DIST/$NAME"
printf '%s  %s\n' "$got_sha" "$NAME" > "$DIST/$NAME.sha256"
echo "$NAME is staged."
