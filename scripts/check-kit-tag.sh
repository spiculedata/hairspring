#!/bin/sh
# check-kit-tag.sh TAG [--warn] [SCRIPT]
# The guest image script downloads its kit from the release named by KIT_TAG. A release whose tag differs from KIT_TAG would
# ship a script that points at another release (or at none). Fails (exit 1) when KIT_TAG in SCRIPT (default:
# guest/dhyve/get_guest_image.sh) is empty or differs from TAG; with --warn it only prints the message and exits 0 (manual runs).
# Exit 2 for a usage error.
set -u
TAG=${1:-}; WARN=0; SCRIPT=
shift 2>/dev/null
for a in "$@"; do
	case $a in --warn) WARN=1 ;; *) SCRIPT=$a ;; esac
done
[ -n "$TAG" ] || { echo "usage: check-kit-tag.sh TAG [--warn] [SCRIPT]" >&2; exit 2; }
[ -n "$SCRIPT" ] || SCRIPT=$(dirname "$0")/../guest/dhyve/get_guest_image.sh
[ -f "$SCRIPT" ] || { echo "check-kit-tag: $SCRIPT not found" >&2; exit 2; }
have=$(sed -n 's/^KIT_TAG="\(.*\)"$/\1/p' "$SCRIPT" | head -n 1)
if [ "$have" = "$TAG" ]; then echo "KIT_TAG is $TAG"; exit 0; fi
if [ -z "$have" ]; then
	msg="KIT_TAG in guest/dhyve/get_guest_image.sh is empty. Set KIT_TAG=\"$TAG\" in the commit that is tagged, then tag again."
else
	msg="KIT_TAG in guest/dhyve/get_guest_image.sh is \"$have\" but the tag being released is \"$TAG\". Set KIT_TAG=\"$TAG\" in the commit that is tagged, then tag again."
fi
if [ "$WARN" = 1 ]; then echo "warning: $msg"; exit 0; fi
echo "error: $msg" >&2; exit 1
