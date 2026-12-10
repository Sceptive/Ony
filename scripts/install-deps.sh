#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Checks the system prerequisites Ony builds with (build/deps.env) on this machine, and on
# Linux installs the missing packages with apt or dnf (sudo). The Rust libraries come through
# Cargo at the versions pinned in Cargo.toml, and Rust itself through rust-toolchain.toml.
#
#   scripts/install-deps.sh [--check]
#
#   --check   only report; exit 1 if anything is missing

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
# shellcheck source=../build/deps.env
. build/deps.env

check_only=0
case "${1:-}" in
    --check) check_only=1 ;;
    "") ;;
    -h|--help) sed -n '4,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
esac

say() { printf '  %-10s %s\n' "$1" "$2"; }
die() { echo "error: $*" >&2; exit 1; }

target=$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')
[ -n "$target" ] || die "rustc not found; install rustup from https://rustup.rs"
missing=0

echo "Prerequisites for $target (build/deps.env)"
say "Rust" "$(rustc --version) (rust-toolchain.toml pins $RUST_TOOLCHAIN)"

case "$target" in
    *-apple-darwin)
        if xcrun -f metal >/dev/null 2>&1; then
            say "Xcode" "$(xcodebuild -version 2>/dev/null | head -1), Metal toolchain present"
        else
            say "Xcode" "MISSING: $MACOS_NEEDS (install Xcode, then: xcodebuild -downloadComponent MetalToolchain)"
            missing=1
        fi
        if ! command -v brew >/dev/null; then
            say "Homebrew" "MISSING: needed for $MACOS_BREW_PACKAGES (https://brew.sh)"
            missing=1
        else
            absent=()
            for p in $MACOS_BREW_PACKAGES; do brew list --versions "$p" >/dev/null 2>&1 || absent+=("$p"); done
            if [ ${#absent[@]} -eq 0 ]; then
                say "Homebrew" "$MACOS_BREW_PACKAGES present"
            elif [ "$check_only" = 1 ]; then
                say "Homebrew" "MISSING: ${absent[*]}"
                missing=1
            else
                say "Homebrew" "installing: ${absent[*]}"
                brew install "${absent[@]}"
            fi
        fi
        ;;
    *-linux-*)
        if command -v apt-get >/dev/null; then
            absent=()
            for p in $LINUX_APT_PACKAGES; do dpkg -s "$p" >/dev/null 2>&1 || absent+=("$p"); done
            if [ ${#absent[@]} -eq 0 ]; then
                say "packages" "all present"
            elif [ "$check_only" = 1 ]; then
                say "packages" "MISSING: ${absent[*]}"
                missing=1
            else
                say "packages" "installing: ${absent[*]}"
                sudo apt-get update -qq
                sudo apt-get install -y -qq "${absent[@]}"
            fi
        elif command -v dnf >/dev/null; then
            absent=()
            for p in $LINUX_DNF_PACKAGES; do rpm -q "$p" >/dev/null 2>&1 || absent+=("$p"); done
            if [ ${#absent[@]} -eq 0 ]; then
                say "packages" "all present"
            elif [ "$check_only" = 1 ]; then
                say "packages" "MISSING: ${absent[*]}"
                missing=1
            else
                say "packages" "installing: ${absent[*]}"
                sudo dnf install -y -q "${absent[@]}"
            fi
        else
            say "packages" "unknown package manager; install the equivalents of: $LINUX_APT_PACKAGES"
        fi
        ;;
    *-windows-*)
        vswhere="${ProgramFiles:-C:/Program Files} (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
        if [ -f "$vswhere" ] && [ -n "$("$vswhere" -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>/dev/null)" ]; then
            say "MSVC" "found"
        else
            say "MSVC" "MISSING: Visual Studio 2022 Build Tools with \"Desktop development with C++\""
            missing=1
        fi
        # The WebView2 Runtime registers this client id, per machine or per user.
        id='{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
        if reg query "HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\$id" >/dev/null 2>&1 \
            || reg query "HKCU\\Software\\Microsoft\\EdgeUpdate\\Clients\\$id" >/dev/null 2>&1; then
            say "WebView2" "runtime found"
        else
            say "WebView2" "MISSING: the Microsoft Edge WebView2 Runtime (Evergreen)"
            missing=1
        fi
        ;;
    *) die "unsupported host $target" ;;
esac

if [ "$missing" = 1 ]; then
    echo "Missing prerequisites; see above."
    exit 1
fi
