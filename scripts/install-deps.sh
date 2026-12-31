#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Checks the system prerequisites Ony builds with (build/deps.env) on this machine, and on
# Linux installs the missing packages with apt, dnf, pacman or zypper (sudo). The Rust
# libraries come through Cargo at the versions pinned in Cargo.toml, and Rust itself through
# rust-toolchain.toml. What a built Ony needs at run time (a Vulkan driver, a desktop portal)
# is reported, not installed: which package that is depends on the card and the desktop.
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
    -h|--help) sed -n '4,12p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
esac

say() { printf '  %-10s %s\n' "$1" "$2"; }
die() { echo "error: $*" >&2; exit 1; }

# Installing needs root. Already root -- a container, a CI image with no sudo in it --
# there is nothing to ask for, and sudo may not even be installed.
sudo=sudo
if [ "$(id -u)" = 0 ]; then
    sudo=
fi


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
        # The package manager of this machine: how to ask whether a package is installed,
        # how to install, and the two lists from build/deps.env.
        if command -v apt-get >/dev/null; then
            installed() { dpkg -s "$1" >/dev/null 2>&1; }
            # A name apt does not know ends the whole install with "Unable to locate
            # package", which says nothing about which list the name came from. Ask the
            # index first, so a package that a release calls something else is reported as
            # that rather than as a failed install.
            install_them() {
                # An index that could not be fetched leaves every name looking unknown
                # below, which is a different fault and worth saying so. Error-Mode=any
                # makes apt fail on a fetch it only warns about (apt 2.0 and newer; older
                # apt ignores the option and the check below still catches a bad name).
                $sudo apt-get update -qq -o APT::Update::Error-Mode=any \
                    || die "apt could not read its package lists: no network, or a mirror that is not answering. Nothing was installed."
                unknown=()
                for p in "$@"; do apt-cache show "$p" >/dev/null 2>&1 || unknown+=("$p"); done
                if [ ${#unknown[@]} -gt 0 ]; then
                    release=$(. /etc/os-release 2>/dev/null && echo "${PRETTY_NAME:-}")
                    die "apt does not know: ${unknown[*]}. The names in build/deps.env are Debian's and Ubuntu's; ${release:-this release} may call them something else."
                fi
                $sudo apt-get install -y -qq "$@"
            }
            needed=$LINUX_APT_PACKAGES later=$LINUX_APT_LATER_PACKAGES
            # FreeRDP 3 built from source counts as there: releases older than Ubuntu 24.04 and
            # Debian 13 have no package of it (packaging/linux/release.Dockerfile builds it).
            if pkg-config --exists freerdp3 freerdp-client3 winpr3 2>/dev/null; then
                say "FreeRDP" "$(pkg-config --modversion freerdp3), not from apt ($(cd "$(pkg-config --variable=libdir freerdp3)" && pwd -P))"
                needed=$(printf '%s\n' $needed | grep -vx 'freerdp3-dev\|libwinpr3-dev' | tr '\n' ' ')
            fi
        elif command -v dnf >/dev/null; then
            installed() { rpm -q "$1" >/dev/null 2>&1; }
            install_them() { $sudo dnf install -y -q "$@"; }
            needed=$LINUX_DNF_PACKAGES later=$LINUX_DNF_LATER_PACKAGES
        elif command -v pacman >/dev/null; then
            installed() { pacman -Qq "$1" >/dev/null 2>&1; }
            install_them() { $sudo pacman -S --needed --noconfirm "$@"; }
            needed=$LINUX_PACMAN_PACKAGES later=$LINUX_PACMAN_LATER_PACKAGES
        elif command -v zypper >/dev/null; then
            installed() { rpm -q "$1" >/dev/null 2>&1; }
            install_them() { $sudo zypper --non-interactive install "$@"; }
            needed=$LINUX_ZYPPER_PACKAGES later=$LINUX_ZYPPER_LATER_PACKAGES
        else
            # Not fatal: the packages may well be there under names this script cannot check.
            needed="" later=""
            say "packages" "unknown package manager; install the equivalents of: $LINUX_APT_PACKAGES"
        fi

        if [ -n "$needed" ]; then
            absent=()
            for p in $needed; do installed "$p" || absent+=("$p"); done
            if [ ${#absent[@]} -eq 0 ]; then
                say "packages" "all present"
            elif [ "$check_only" = 1 ]; then
                say "packages" "MISSING: ${absent[*]}"
                missing=1
            else
                say "packages" "installing: ${absent[*]}"
                install_them "${absent[@]}"
            fi
            # The web view's packages: nothing links them yet, so only reported.
            absent=()
            for p in $later; do installed "$p" || absent+=("$p"); done
            if [ ${#absent[@]} -gt 0 ]; then
                say "web view" "not installed, and not needed until the HTTP/HTTPS tab is built: ${absent[*]}"
            fi
        fi

        # What the built program needs, which no package list can name for every machine.
        if ls /usr/share/vulkan/icd.d/*.json >/dev/null 2>&1; then
            say "Vulkan" "driver installed ($(basename "$(ls /usr/share/vulkan/icd.d/*.json | head -1)"))"
        else
            say "Vulkan" "no driver (ICD) found: GPUI draws through Vulkan, so install the one for this card (mesa-vulkan-drivers, vulkan-radeon, vulkan-intel) or the software one (vulkan-swrast)"
        fi
        if [ -f /usr/share/dbus-1/services/org.freedesktop.portal.Desktop.service ]; then
            say "portal" "xdg-desktop-portal installed"
        else
            say "portal" "no XDG desktop portal found: Ony's Open and Save dialogs are the portal's, so install xdg-desktop-portal and the backend for this desktop (-gtk, -gnome, -kde, -hyprland)"
        fi
        ;;
    *-windows-*)
        vswhere="${ProgramFiles:-C:/Program Files} (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
        if [ -f "$vswhere" ] && [ -n "$("$vswhere" -latest -products "*" -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>/dev/null)" ]; then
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
        # vcpkg builds FreeRDP, OpenSSL and zlib from vcpkg.json; scripts/build.sh installs
        # them before each build, which is quick once they are there.
        vcpkg="${VCPKG_ROOT:+$VCPKG_ROOT/vcpkg.exe}"
        [ -n "$vcpkg" ] && [ -x "$vcpkg" ] || vcpkg=$(command -v vcpkg 2>/dev/null || true)
        if [ -z "$vcpkg" ]; then
            say "vcpkg" "MISSING: clone github.com/microsoft/vcpkg, run its bootstrap-vcpkg.bat, set VCPKG_ROOT"
            missing=1
        elif [ "$check_only" = 1 ]; then
            if [ -f "vcpkg_installed/$WINDOWS_VCPKG_TRIPLET/lib/freerdp3.lib" ]; then
                say "vcpkg" "$vcpkg; FreeRDP installed ($WINDOWS_VCPKG_TRIPLET)"
            else
                say "vcpkg" "$vcpkg; FreeRDP not installed yet (scripts/build.sh does it)"
            fi
        else
            say "vcpkg" "$vcpkg: installing vcpkg.json ($WINDOWS_VCPKG_TRIPLET)"
            "$vcpkg" install --triplet "$WINDOWS_VCPKG_TRIPLET" --x-install-root=vcpkg_installed --no-print-usage
        fi
        ;;
    *) die "unsupported host $target" ;;
esac

if [ "$missing" = 1 ]; then
    echo "Missing prerequisites; see above."
    exit 1
fi
