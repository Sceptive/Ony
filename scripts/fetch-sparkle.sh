#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Downloads Sparkle, the macOS update framework, at the version and checksum pinned here, and
# unpacks it into target/sparkle: Sparkle.framework, which package-macos.sh puts in the app, and
# bin/ with generate_keys and sign_update. Does nothing when that version is already there.
#
#   scripts/fetch-sparkle.sh        prints the folder
#
# A new Sparkle is a deps/ change: the version and its sha256 from the release page, together.

set -euo pipefail

VERSION=2.11.0
SHA256=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e

root=$(cd "$(dirname "$0")/.." && pwd)
dest="$root/target/sparkle"
if [ "$(cat "$dest/VERSION" 2>/dev/null)" = "$VERSION" ] && [ -d "$dest/Sparkle.framework" ]; then
    echo "$dest"
    exit 0
fi

# Unpacked in a folder of its own: it is a download until its checksum has been compared.
mkdir -p "$root/target"
work=$(mktemp -d "$root/target/sparkle-download.XXXXXX")
trap 'rm -rf "$work"' EXIT
archive="$work/Sparkle-$VERSION.tar.xz"
curl -fsSL --proto '=https' -o "$archive" \
    "https://github.com/sparkle-project/Sparkle/releases/download/$VERSION/Sparkle-$VERSION.tar.xz"
echo "$SHA256  $archive" | shasum -a 256 -c --quiet - || { echo "error: Sparkle $VERSION checksum mismatch" >&2; exit 1; }
mkdir "$work/x"
tar -xJf "$archive" -C "$work/x"
[ -d "$work/x/Sparkle.framework" ] && [ -x "$work/x/bin/sign_update" ] || { echo "error: unexpected Sparkle archive" >&2; exit 1; }

rm -rf "$dest"
mkdir -p "$dest"
ditto "$work/x/Sparkle.framework" "$dest/Sparkle.framework"
ditto "$work/x/bin" "$dest/bin"
echo "$VERSION" > "$dest/VERSION"
echo "$dest"
