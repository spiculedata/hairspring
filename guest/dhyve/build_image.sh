#!/bin/bash
# Build the guest base image for running a user's own program: the base initrd followed by one appended cpio archive
# holding the generic init and hs-launch. The kernel unpacks the two concatenated archives in order, and the later
# "init" replaces the earlier one. Offline, no root, no Linux binary is run. Nothing is committed: outputs go to --out.
#
#   build_image.sh --base BASE.cpio --cc x86_64-linux-musl-gcc --out DIR
#                  [--cpio-tool cpio_newc.py] [--base-sha SHA256] [--tool-sha SHA256] [--features 1a|1b|both]
#                  [--launch-off LIST] [--branch-points] [--test-programs] [--compose MODULES]
#
# --base       the base initrd (busybox, hsctl3, an old init). Read only.
# --cpio-tool  the deterministic newc writer (python3), used as: cpio_newc.py write ROOT OUT --policy canonical.
#              Defaults to tools/cpio_newc.py next to this script.
# --cc         the cross compiler (static musl, x86-64). Its --version line goes in the manifest.
# --base-sha, --tool-sha   when given, the build stops before assembling anything if an input does not match.
# --features   both (default): the random stream, the start phase and seeded preemption. 1a: the random stream and start
#              phase only. 1b: seeded preemption only. The image says which it has on a console line
#              (HS_IMAGE features=...), and a run prints the notice that matches.
# --launch-off LIST   TEST ONLY: build the launcher with the named seeded mechanisms switched off (rng, phase, preempt, all;
#              comma separated), for a control run. The kernel command line is fixed on the target machine, so a
#              control image has to carry this itself. It is written in MANIFEST.txt as `launch-off:`, and the image says
#              so on the console (HS_IMAGE ... off=LIST), so a run prints a TEST IMAGE line and records it in its bundle.
# --branch-points   EXPERIMENTAL: the launcher (with --compose the supervisor too) looks at its seed again while the program runs and takes a new one, which targets
#              with `branch_points = true` need. Without it the launcher is byte for byte the one of the guest kit.
# --test-programs   also build hs-case, lost-update and hs-ready-case into DIR/bin/test (for test targets; never in the image).
# --compose MODULES   also build the image for Compose targets (experimental): DIR/initrd-compose.cpio, which is DIR/initrd.cpio
#              followed by DIR/compose.cpio. That archive holds the supervisor, hs-supervise, a link that puts it in the place of
#              hs-launch, and the six kernel modules it loads, taken from the folder MODULES (llc, stp, bridge, veth, overlay and
#              sch_netem, each NAME.ko.zst as in Ubuntu's package linux-modules-6.17.0-42-generic) and checked against the
#              pinned SHA-256 below. DIR/initrd.cpio is the same, byte for byte, with and without this option.
# Writes DIR/bin/hs-launch, DIR/root/, DIR/extra.cpio, DIR/initrd.cpio, DIR/MANIFEST.txt (sha-256 of every input and
# output). Two builds with the same inputs, compiler and options give byte-equal files, whatever the output path.
set -euo pipefail

BASE="" TOOL="" CC="" OUT="" BASE_SHA="" TOOL_SHA="" FEATURES=both TESTPROGS=0 LAUNCH_OFF="" BRANCH=0 MODULES=""
while [ $# -gt 0 ]; do
	case "$1" in
	--base) BASE=$2; shift 2 ;;
	--cpio-tool) TOOL=$2; shift 2 ;;
	--cc) CC=$2; shift 2 ;;
	--out) OUT=$2; shift 2 ;;
	--base-sha) BASE_SHA=$2; shift 2 ;;
	--tool-sha) TOOL_SHA=$2; shift 2 ;;
	--features) FEATURES=$2; shift 2 ;;
	--launch-off) LAUNCH_OFF=$2; shift 2 ;;
	--branch-points) BRANCH=1; shift ;;
	--test-programs) TESTPROGS=1; shift ;;
	--compose) MODULES=$2; shift 2 ;;
	*) echo "unknown argument: $1" >&2; exit 2 ;;
	esac
done
HERE=$(cd "$(dirname "$0")" && pwd)
[ -n "$TOOL" ] || TOOL="$HERE/tools/cpio_newc.py"
for v in BASE TOOL CC OUT; do [ -n "${!v}" ] || { echo "missing --$(echo "$v" | tr 'A-Z' 'a-z')" >&2; exit 2; }; done
case "$FEATURES" in both) DEFS=(-DHS_RNG_PHASE=1 -DHS_PREEMPT=1) ;; 1a) DEFS=(-DHS_RNG_PHASE=1 -DHS_PREEMPT=0) ;;
1b) DEFS=(-DHS_RNG_PHASE=0 -DHS_PREEMPT=1) ;; *) echo "bad --features" >&2; exit 2 ;; esac

sha() { if command -v shasum >/dev/null; then shasum -a 256 "$1" | cut -d' ' -f1; else sha256sum "$1" | cut -d' ' -f1; fi; }
[ -f "$BASE" ] || { echo "MISSING base $BASE" >&2; exit 2; }
[ -f "$TOOL" ] || { echo "MISSING cpio tool $TOOL" >&2; exit 2; }
command -v "$CC" >/dev/null || { echo "MISSING compiler $CC" >&2; exit 2; }
[ -z "$BASE_SHA" ] || [ "$(sha "$BASE")" = "$BASE_SHA" ] || { echo "PIN MISMATCH base" >&2; exit 2; }
. "$HERE/compose.sh"
if [ -n "$MODULES" ]; then
	[ "$FEATURES" = both ] || { echo "--compose needs --features both" >&2; exit 2; }
	while read -r m want; do
		[ -f "$MODULES/$m.ko.zst" ] || { echo "MISSING module $MODULES/$m.ko.zst" >&2; exit 2; }
		[ "$(sha "$MODULES/$m.ko.zst")" = "$want" ] || { echo "PIN MISMATCH module $m" >&2; exit 2; }
	done <<< "$MODULE_PINS"
fi
[ -z "$TOOL_SHA" ] || [ "$(sha "$TOOL")" = "$TOOL_SHA" ] || { echo "PIN MISMATCH cpio tool" >&2; exit 2; }

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
export SOURCE_DATE_EPOCH=1767225600 TZ=UTC LC_ALL=C
umask 022
rm -rf "$OUT/bin" "$OUT/root" "$OUT/extra.cpio" "$OUT/initrd.cpio" "$OUT/MANIFEST.txt" "$OUT/root-compose" "$OUT/compose.cpio" "$OUT/initrd-compose.cpio"
mkdir -p "$OUT/bin" "$OUT/root"

CFLAGS=(-std=c11 -O2 -Wall -Wextra -Werror -static -fno-ident "-ffile-prefix-map=$HERE=/src" -D_GNU_SOURCE)
LDFLAGS=(-Wl,--build-id=none -s)
case "$LAUNCH_OFF" in
*[!a-z,]*) echo "bad --launch-off (rng, phase, preempt, all; comma separated)" >&2; exit 2 ;;
esac
if [ -n "$LAUNCH_OFF" ]; then DEFS+=("-DHS_BUILD_OFF=\"$LAUNCH_OFF\""); fi
SRC=(hs_launch.c hs_rng.c hs_frame.c hs_args.c hs_root.c hs_tree.c hs_ready.c hs_fields.c hs_console.c hs_pump.c hs_oom.c hs_ready_run.c hs_autogroup.c hsctl3_core.c hsctl3_real.c)
[ "$FEATURES" = 1a ] || SRC+=(hs_preempt.c)
if [ "$BRANCH" = 1 ]; then DEFS+=(-DHS_BRANCH_POINTS=1); SRC+=(hs_branch.c hs_seedfile.c hs_ask.c hs_ask_run.c); fi
SRCPATHS=(); for s in "${SRC[@]}"; do SRCPATHS+=("$HERE/src/$s"); done
"$CC" "${CFLAGS[@]}" "${DEFS[@]}" -o "$OUT/bin/hs-launch" "${SRCPATHS[@]}" "${LDFLAGS[@]}"
if [ "$TESTPROGS" = 1 ]; then
	mkdir -p "$OUT/bin/test"
	"$CC" "${CFLAGS[@]}" -pthread -o "$OUT/bin/test/hs-case" "$HERE/programs/hs_case.c" "${LDFLAGS[@]}"
	"$CC" "${CFLAGS[@]}" -pthread -o "$OUT/bin/test/lost-update" "$HERE/programs/lost_update.c" "${LDFLAGS[@]}"
	"$CC" "${CFLAGS[@]}" -pthread -o "$OUT/bin/test/hs-ready-case" "$HERE/programs/hs_ready_case.c" "${LDFLAGS[@]}"
fi

install -m 0755 "$HERE/init/init.sh" "$OUT/root/init"
install -m 0755 "$OUT/bin/hs-launch" "$OUT/root/hs-launch"
chmod 0755 "$OUT/root"
python3 -B "$TOOL" write "$OUT/root" "$OUT/extra.cpio" --policy canonical >/dev/null
python3 -B "$TOOL" verify "$OUT/extra.cpio" "$OUT/root" > "$OUT/extra.verify.txt"
cat "$BASE" "$OUT/extra.cpio" > "$OUT/initrd.cpio"
BASE_BYTES=$(wc -c < "$BASE" | tr -d ' ')
cmp <(head -c "$BASE_BYTES" "$OUT/initrd.cpio") "$BASE"
cmp <(tail -c +"$((BASE_BYTES + 1))" "$OUT/initrd.cpio") "$OUT/extra.cpio"

COMPOSE_OUT=()
if [ -n "$MODULES" ]; then
	SUPPATHS=(); for s in $SUPERVISE_SOURCES; do SUPPATHS+=("$HERE/src/$s"); done
	# shellcheck disable=SC2086
	[ "$BRANCH" = 0 ] || SUPPATHS+=("$HERE/src/hs_branch.c" "$HERE/src/hs_ask.c" "$HERE/src/hs_ask_run.c")
	"$CC" "${CFLAGS[@]}" "${DEFS[@]}" $SUPERVISE_DEFS -o "$OUT/bin/hs-supervise" "${SUPPATHS[@]}" "${LDFLAGS[@]}"
	mkdir -p "$OUT/root-compose/hs-modules"
	install -m 0755 "$OUT/bin/hs-supervise" "$OUT/root-compose/hs-supervise"
	if [ "$TESTPROGS" = 1 ]; then
		"$CC" "${CFLAGS[@]}" -o "$OUT/bin/test/hs-compose-case" "$HERE/programs/hs_compose_case.c" "${LDFLAGS[@]}"
		"$CC" "${CFLAGS[@]}" -o "$OUT/bin/test/hs-leader" "$HERE/programs/hs_leader.c" "${LDFLAGS[@]}"
		COMPOSE_OUT+=(bin/test/hs-compose-case bin/test/hs-leader)
	fi
	ln -s hs-supervise "$OUT/root-compose/hs-launch"
	while read -r m _; do install -m 0644 "$MODULES/$m.ko.zst" "$OUT/root-compose/hs-modules/$m.ko.zst"; done <<< "$MODULE_PINS"
	chmod 0755 "$OUT/root-compose" "$OUT/root-compose/hs-modules"
	python3 -B "$TOOL" write "$OUT/root-compose" "$OUT/compose.cpio" --policy canonical >/dev/null
	python3 -B "$TOOL" verify "$OUT/compose.cpio" "$OUT/root-compose" > "$OUT/compose.verify.txt"
	cat "$OUT/initrd.cpio" "$OUT/compose.cpio" > "$OUT/initrd-compose.cpio"
	COMPOSE_OUT+=(bin/hs-supervise compose.cpio initrd-compose.cpio)
fi

{
	echo "# guest/dhyve image manifest (sha-256, bytes, name)"
	echo "compiler: $("$CC" --version | head -1)"
	echo "features: $FEATURES"
	echo "launch-off: ${LAUNCH_OFF:--}"
	if [ "$BRANCH" = 1 ]; then echo "branch-points: yes"; fi
	echo "cflags: ${CFLAGS[*]} ${DEFS[*]} ${LDFLAGS[*]}"
	echo "SOURCE_DATE_EPOCH: $SOURCE_DATE_EPOCH"
	for f in "$BASE" "$TOOL" "$HERE/init/init.sh" "${SRCPATHS[@]}" "$HERE"/src/*.h; do
		echo "input  $(sha "$f") $(wc -c < "$f" | tr -d ' ') ${f#"$HERE"/}"
	done
	for f in bin/hs-launch root/init extra.cpio initrd.cpio ${COMPOSE_OUT[@]+"${COMPOSE_OUT[@]}"}; do
		echo "output $(sha "$OUT/$f") $(wc -c < "$OUT/$f" | tr -d ' ') $f"
	done
	if [ "$TESTPROGS" = 1 ]; then
		for f in bin/test/hs-case bin/test/lost-update bin/test/hs-ready-case; do
			echo "output $(sha "$OUT/$f") $(wc -c < "$OUT/$f" | tr -d ' ') $f"
		done
	fi
} > "$OUT/MANIFEST.txt"
cat "$OUT/MANIFEST.txt"
