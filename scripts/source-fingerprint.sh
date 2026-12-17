#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Prints one SHA-256 that stands for everything the binaries in dist/ are built from: the
# contents of the files below (committed or not, ignored files left out), the compiler and
# the target. scripts/build.sh writes it into dist/<target>/BUILDINFO, and the package
# scripts compare it with the source as it is now, so they never bundle a binary built from
# other code: when the two differ they build first.
#
#   scripts/source-fingerprint.sh
#
# The inputs are what Cargo builds from. build.rs files read resources/ (the strings and the
# icons) and, on Windows, Ony.ico; nothing else outside crates/ goes into a binary. A file added
# to that list later belongs in `inputs` too.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

inputs=(crates resources Cargo.toml Cargo.lock rust-toolchain.toml packaging/windows/Ony.ico)

list_files() {
    if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
        # Committed, changed and new files alike; a deleted one is not there to hash.
        git ls-files -z --cached --others --exclude-standard -- "${inputs[@]}"
    else
        # A source tree without git, from an archive: everything under the inputs.
        find "${inputs[@]}" -type f -print0 2>/dev/null
    fi
}

sha() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi
}

{
    rustc -vV
    list_files | sort -z | while IFS= read -r -d '' file; do
        [ -f "$file" ] || continue
        # The path as well as the content, so a rename is a change too.
        printf '%s %s\n' "$(sha <"$file" | cut -d' ' -f1)" "$file"
    done
} | sha | cut -d' ' -f1
