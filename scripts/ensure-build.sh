#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Makes sure dist/<target>/ holds a release build of the code as it is now, and builds it
# with scripts/build.sh when it does not. The package scripts run this first, so a package
# is never made from binaries left over from older code.
#
#   scripts/ensure-build.sh
#
# The build in dist/ is taken as it is only when its BUILDINFO says release and carries the
# same source fingerprint (scripts/source-fingerprint.sh) as the tree has now. Anything else
# -- no build, a debug build, a build from before the fingerprint was recorded, or code
# changed since -- is built again. Cargo builds only what changed, so a build that was
# merely re-collected is quick.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

target=$(rustc -vV | sed -n 's/^host: //p')
[ -n "$target" ] || { echo "error: could not read the host target from rustc -vV" >&2; exit 1; }
dist="dist/$target"
exe=""
case "$target" in *-windows-*) exe=.exe ;; esac

field() { sed -n "s/^$1: *//p" "$dist/BUILDINFO" 2>/dev/null | head -1; }

now=$(scripts/source-fingerprint.sh)
why=""
if [ ! -x "$dist/ony$exe" ]; then
    why="there is no build in $dist"
elif [ ! -f "$dist/BUILDINFO" ]; then
    # build.sh writes BUILDINFO last, after its checks: a build without one did not finish.
    why="the build in $dist did not finish (it has no BUILDINFO)"
elif [ "$(field profile)" != release ]; then
    why="the build in $dist is a $(field profile) build"
elif [ -z "$(field source)" ]; then
    why="the build in $dist does not say what source it was built from"
elif [ "$(field source)" != "$now" ]; then
    why="the code has changed since the build in $dist ($(field built))"
fi

if [ -z "$why" ]; then
    echo "The build in $dist is of the code as it is now ($(field commit), built $(field built))."
    exit 0
fi

printf '\n==> Building first: %s\n' "$why"
scripts/build.sh

# The build recorded the fingerprint it started from; a file changed during the build makes
# a binary that matches neither, and is not packaged.
[ "$(field source)" = "$(scripts/source-fingerprint.sh)" ] \
    || { echo "error: the code changed while it was being built; run the packaging again" >&2; exit 1; }
