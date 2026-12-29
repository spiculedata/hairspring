#!/bin/sh
# Tests for the dhyve install scripts (step 1 to 4, 6 and 7), with fake commands on PATH and temporary roots.
# shellcheck disable=SC2016,SC1091,SC2034
#
#   sh packaging/dhyve/test/test-dhyve.sh              run every test
#   TEST_SH=dash sh packaging/dhyve/test/test-dhyve.sh run the scripts under another shell
#   PARTS=module sh packaging/dhyve/test/test-dhyve.sh run one part (tree, host, module, remove, readme)
#
# The scripts are POSIX sh; this runner is too. Nothing here touches the real machine or the network, and the
# patches used are synthetic ones made on the fly.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
PKG=$(cd "$HERE/.." && pwd)
TEST_SH=${TEST_SH:-/bin/sh}
TMP=$(mktemp -d "${TMPDIR:-/tmp}/dhyve-script-tests.XXXXXX")
TMP=$(cd "$TMP" && pwd -P)
trap 'rm -rf "$TMP"' EXIT HUP INT TERM
# shellcheck source=harness.sh
. "$HERE/harness.sh"
# shellcheck source=tree-fixture.sh
. "$HERE/tree-fixture.sh"
link_real_tools

# PARTS="host module" runs only some parts (tree host module remove readme); the default is all of them.
parts=${PARTS:-tree host module remove readme}
for _part in $parts; do
  case $_part in
    tree) . "$HERE/test-tree-build.sh" ;;
    host) . "$HERE/test-host.sh" ;;
    module) . "$HERE/test-env-module.sh" ;;
    remove) [ ! -f "$HERE/test-remove.sh" ] || . "$HERE/test-remove.sh" ;;
    readme) . "$HERE/test-readme.sh" ;;
    *) printf 'unknown part %s\n' "$_part" >&2; exit 2 ;;
  esac
done

# ==== summary =========================================================================================================
printf '\n%s passed, %s failed (shell: %s)\n' "$PASS" "$FAIL" "$TEST_SH"
[ "$FAIL" -eq 0 ]
