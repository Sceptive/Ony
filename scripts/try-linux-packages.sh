#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Tries the packages in dist/ (scripts/release-linux.sh) in clean containers of the distributions
# they are for: that each installs with its dependencies, that every library is found, and that
# Ony starts on a virtual screen with a software Vulkan driver and has a window 15 seconds
# later. Exits 1 if any does not. Needs Docker, and QEMU for the other architecture.
#
#   scripts/try-linux-packages.sh [x86_64|aarch64]     default: this machine's
#
# On aarch64 only Debian, Ubuntu and Fedora are tried: Arch has no image for it.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

arch=${1:-$(uname -m)}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case "$arch" in
    x86_64) platform=linux/amd64; deb="ony_${version}_amd64.deb" ;;
    aarch64) platform=linux/arm64; deb="ony_${version}_arm64.deb" ;;
    *) echo "error: no packages for $arch" >&2; exit 2 ;;
esac
rpm="ony-$version.$arch.rpm"
pkg="ony-$version-$arch.pkg.tar.zst"
appimage="Ony-$version-$arch.AppImage"

# Runs in the container, as root: $1 the kind of package, $2 its file.
inside=$(cat <<'SH'
quiet() { "$@" >/tmp/out 2>&1 || { echo "  FAILED: $*"; tail -15 /tmp/out; exit 1; }; }
export DEBIAN_FRONTEND=noninteractive
bin=/usr/bin/ony
case "$1" in
    deb)
        quiet apt-get update
        quiet apt-get install -y --no-install-recommends "$2"
        quiet apt-get install -y --no-install-recommends xvfb mesa-vulkan-drivers xdotool ;;
    dnf)
        quiet dnf install -y --setopt=install_weak_deps=False --nogpgcheck "$2"
        quiet dnf install -y xorg-x11-server-Xvfb mesa-vulkan-drivers xdotool ;;
    zypper)
        quiet zypper -n refresh
        quiet zypper -n install --allow-unsigned-rpm --no-recommends "$2"
        quiet zypper -n install xorg-x11-server-Xvfb libvulkan_lvp xdotool ;;
    pacman)
        quiet pacman -Syu --noconfirm
        quiet pacman -U --noconfirm "$2"
        quiet pacman -S --noconfirm xorg-server-xvfb vulkan-swrast xdotool ;;
    appimage)
        # What a desktop has, which the AppImage leaves to it.
        quiet apt-get update
        # ALSA is libasound2t64 from Ubuntu 24.04 and Debian 13 on, libasound2 before.
        alsa=libasound2t64; apt-cache show "$alsa" >/dev/null 2>&1 || alsa=libasound2
        quiet apt-get install -y --no-install-recommends xvfb mesa-vulkan-drivers xdotool openssh-client \
            "$alsa" libusb-1.0-0 libx11-xcb1 libfontconfig1 libfreetype6 libwayland-client0 libvulkan1 \
            libgpg-error0 libgmp10 libcom-err2 libdrm2 libharfbuzz0b libfribidi0
        cd /tmp
        # Unpacked by its own runtime; mounting it needs FUSE, which a container has not. Under
        # QEMU the mark of an AppImage in the ELF header has to go first.
        cp "$2" image && chmod +x image
        printf '\0\0\0' | dd of=image bs=1 seek=8 conv=notrunc status=none
        quiet ./image --appimage-extract
        bin=/tmp/squashfs-root/usr/bin/ony ;;
esac
command -v ssh >/dev/null || { echo "  FAILED: there is no ssh"; exit 1; }
if ldd "$(readlink -f "$bin")" | grep 'not found'; then echo "  FAILED: libraries are missing"; exit 1; fi
export DISPLAY=:9 HOME=/tmp/home ONY_TEST_PROFILE=/tmp/profile XDG_RUNTIME_DIR=/tmp/run
mkdir -p "$HOME" "$ONY_TEST_PROFILE" "$XDG_RUNTIME_DIR"
Xvfb :9 -screen 0 1280x800x24 >/dev/null 2>&1 &
sleep 2
"$bin" >/tmp/log 2>&1 &
ony=$!
window=""
for _ in $(seq "${WAIT:-15}"); do
    sleep 1
    kill -0 "$ony" 2>/dev/null || break
    window=$(xdotool search --onlyvisible --pid "$ony" 2>/dev/null | head -1)
done
if ! kill -0 "$ony" 2>/dev/null; then echo "  FAILED: Ony ended"; tail -15 /tmp/log; exit 1; fi
if ! grep -q 'ossl-modules/legacy.so' "/proc/$ony/maps"; then echo "  FAILED: OpenSSL's legacy module is not loaded"; exit 1; fi
if [ -z "$window" ]; then echo "  FAILED: no window"; tail -15 /tmp/log; exit 1; fi
echo "  ok: runs, and has a window"
SH
)

failed=0
try() {
    local image=$1 kind=$2 file=$3
    echo "$file on $image"
    [ -f "dist/$file" ] || { echo "  FAILED: there is no dist/$file"; failed=1; return; }
    docker pull --quiet --platform "$platform" "$image" >/dev/null || { echo "  FAILED: no image"; failed=1; return; }
    docker run --rm --init --platform "$platform" -v "$root/dist/$file:/try/$file:ro" \
        -e "WAIT=$([ "$arch" = "$(uname -m)" ] && echo 15 || echo 120)" \
        "$image" bash -c "$inside" try "$kind" "/try/$file" || failed=1
}

# The oldest systems first: the packages are built for Ubuntu 22.04's glibc (build/deps.env).
try ubuntu:22.04 deb "$deb"
try debian:12 deb "$deb"
try debian:13 deb "$deb"
try ubuntu:24.04 deb "$deb"
try ubuntu:26.04 deb "$deb"
try fedora:latest dnf "$rpm"
if [ "$arch" = x86_64 ]; then
    try opensuse/tumbleweed:latest zypper "$rpm"
    try archlinux:latest pacman "$pkg"
else
    [ -f "dist/$pkg" ] && echo "$pkg: not tried, there is no Arch image for $arch"
fi
# Ubuntu 22.04 is what the AppImage catalog (appimage.github.io) tests on.
try ubuntu:22.04 appimage "$appimage"
try debian:13 appimage "$appimage"
exit "$failed"
