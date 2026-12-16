#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Makes dist/Ony-<version>-<arch>.flatpak from packaging/linux/app.ony.Ony.yml, which compiles
# FreeRDP and Ony inside the Flatpak SDK, from the checkout as it is now.
#
#   scripts/package-flatpak.sh [x86_64|aarch64]     default: this machine's
#
# For the other architecture the machine has to run its programs, through QEMU
# (scripts/release-linux.sh sees to that); it then takes hours. Needs flatpak and
# flatpak-builder. The first time it downloads the runtime and SDK from Flathub, for this user.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

die() { echo "error: $*" >&2; exit 1; }

arch=${1:-$(uname -m)}
case "$arch" in x86_64|aarch64) ;; *) die "no Flatpak for $arch" ;; esac
command -v flatpak >/dev/null && command -v flatpak-builder >/dev/null \
    || die "flatpak and flatpak-builder are needed for the Flatpak"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out="dist/Ony-$version-$arch.flatpak"
manifest=packaging/linux/app.ony.Ony.yml
runtime=$(sed -n "s/^runtime-version: '\(.*\)'/\1/p" "$manifest")
rust=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
[ "$(grep -c "/rust-$rust-" "$manifest")" = 2 ] || die "$manifest does not build with Rust $rust, which rust-toolchain.toml pins"
flathub=https://flathub.org/repo/flathub.flatpakrepo
work=target/flatpak

mkdir -p dist "$work"
rm -f "$out"
flatpak remote-add --user --if-not-exists flathub "$flathub"
flatpak-builder --user --arch="$arch" --install-deps-from=flathub --force-clean \
    --state-dir="$work/state-$arch" --repo="$work/repo" "$work/build-$arch" "$manifest"
# Ony runs the sandbox's ssh, so the runtime has to have one. Looked for in its files: starting a
# sandbox to ask can fail for reasons of its own (a session without a document portal).
files="$(flatpak info --arch="$arch" --show-location "org.freedesktop.Platform//$runtime")/files"
[ -x "$files/bin/ssh" ] || die "the Flatpak runtime $runtime has no ssh: the manifest needs an OpenSSH module"
# With where its runtime comes from, so that installing the file can fetch it.
flatpak build-bundle --arch="$arch" --runtime-repo="$flathub" "$work/repo" "$out" app.ony.Ony
ls -l "$out"
