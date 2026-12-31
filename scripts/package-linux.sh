#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Packages the build in dist/<target>/ for Linux, on Linux, for that machine's architecture:
#   - dist/Ony-<version>-<arch>.AppImage        any distribution, with linuxdeploy
#   - dist/ony_<version>_<arch>.deb             Debian, Ubuntu and what is made from them, with nfpm
#   - dist/ony-<version>.<arch>.rpm             Fedora, openSUSE, with nfpm
#   - dist/ony-<version>-<arch>.pkg.tar.zst     Arch, with nfpm
#   - dist/Ony-<version>-<arch>.flatpak         with flatpak-builder, when ONY_FLATPAK=1
#                                               (scripts/package-flatpak.sh)
#
# The first four hold the same files: the program with the libraries it was built with, FreeRDP
# and OpenSSL among them, as the macOS app does. The distributions do not agree on those
# (OpenSSL 3 or 4, libjpeg.so.8 or .62), so a package that took them from the system would be
# for one distribution only. What every desktop has (glibc, X11, Wayland, ALSA, the Vulkan loader)
# comes from the system, and the packages depend on it. They run where glibc is at least as new as this machine's: make a
# release on the oldest distribution it is for. With ONY_MAX_GLIBC=<version> (scripts/release-linux.sh
# sets it to build/deps.env's LINUX_RELEASE_GLIBC) the script fails if they would need a newer one.
#
# The tools, from their release pages (the versions this was written for are in build/deps.env):
#   linuxdeploy   on PATH, or LINUXDEPLOY=<path>   https://github.com/linuxdeploy/linuxdeploy
#   nfpm          on PATH, or NFPM=<path>          https://github.com/goreleaser/nfpm
# A tool that is missing is reported and its packages skipped, or, with ONY_REQUIRE_ALL=1 (for
# a release), the script fails: a release must not quietly lack a package.
# Builds first when dist/ has no release build of the code as it is now
# (scripts/ensure-build.sh).
#
# Updates come from a newer package; Ony has no updater here.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

die() { echo "error: $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }
# A packaging tool that is not there: skipped, or an error under ONY_REQUIRE_ALL=1.
missing() {
    [ "${ONY_REQUIRE_ALL:-0}" = 1 ] && die "$*"
    echo "$*: skipped"
}

[ "$(uname -s)" = Linux ] || die "package-linux.sh runs on Linux"
target=$(rustc -vV | sed -n 's/^host: //p')
arch=$(uname -m)
case "$arch" in
    x86_64) deb_arch=amd64 ;;
    aarch64) deb_arch=arm64 ;;
    *) die "no packages for $arch yet" ;;
esac
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dist="dist/$target"
appimage="dist/Ony-$version-$arch.AppImage"
deb="dist/ony_${version}_$deb_arch.deb"
rpm="dist/ony-$version.$arch.rpm"
pkg="dist/ony-$version-$arch.pkg.tar.zst"
flatpak="dist/Ony-$version-$arch.flatpak"

# Asked before the build, which takes a while.
linuxdeploy=${LINUXDEPLOY:-$(command -v linuxdeploy || command -v "linuxdeploy-$arch.AppImage" || true)}
nfpm=${NFPM:-$(command -v nfpm || true)}
[ -n "$linuxdeploy" ] || missing "linuxdeploy not found (https://github.com/linuxdeploy/linuxdeploy): the AppImage, .deb, .rpm and Arch package"
[ -n "$nfpm" ] || missing "nfpm not found (https://github.com/goreleaser/nfpm): the .deb, .rpm and Arch package"
if [ "${ONY_FLATPAK:-0}" = 1 ]; then
    command -v flatpak >/dev/null && command -v flatpak-builder >/dev/null \
        || die "flatpak and flatpak-builder are needed for the Flatpak"
fi
# The AppStream metadata is checked here, offline: linuxdeploy's own check also opens every
# link in it and stops on one it cannot reach.
if command -v appstreamcli >/dev/null; then
    appstreamcli validate --no-net packaging/linux/app.ony.Ony.metainfo.xml \
        || die "the AppStream metadata does not validate"
else
    missing "appstreamcli not installed (the appstream package): the metadata check"
fi

# Never a package of older code: builds first unless dist/ holds a release build of the
# source as it is now (see scripts/ensure-build.sh).
scripts/ensure-build.sh
rm -f "$appimage" "$deb" "$rpm" "$pkg" "$flatpak"

# The libraries of every program and library under a folder, as the loader finds them.
libraries() { find "$1" -type f \( -name ony -o -name '*.so*' \) -exec ldd {} + 2>/dev/null; }

work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT

if [ -n "$linuxdeploy" ]; then
    step "The program and its libraries"
    appdir="$work/AppDir"
    install -Dm755 "$dist/ony" "$appdir/usr/bin/ony"
    install -Dm644 packaging/linux/app.ony.Ony.metainfo.xml "$appdir/usr/share/metainfo/app.ony.Ony.appdata.xml"
    install -Dm644 packaging/linux/app.ony.Ony.mime.xml "$appdir/usr/share/mime/packages/app.ony.Ony.xml"
    install -Dm644 NOTICE "$appdir/usr/share/doc/ony/NOTICE"
    install -Dm644 LICENSE "$appdir/usr/share/doc/ony/LICENSE"
    # linuxdeploy is an AppImage itself; unpacked, it needs no FUSE here. Its own strip is too
    # old for what today's linkers write.
    export APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1 LDAI_NO_APPSTREAM=1 ARCH=$arch
    icons=()
    for icon in packaging/linux/icons/*/app.ony.Ony.png; do icons+=(--icon-file "$icon"); done
    "$linuxdeploy" --appdir "$appdir" --desktop-file packaging/linux/app.ony.Ony.desktop "${icons[@]}"

    # OpenSSL's legacy provider (MD4, for NTLM) is a module it opens by itself, so nothing
    # above saw it. It has to be the bundled OpenSSL's own; rdp_view::init looks here.
    modules=$(openssl version -m | sed -n 's/^MODULESDIR: "\(.*\)"$/\1/p')
    [ -f "$modules/legacy.so" ] || die "OpenSSL's legacy provider is not in '$modules'"
    install -Dm644 "$modules/legacy.so" "$appdir/usr/lib/ossl-modules/legacy.so"

    # The licences of what is bundled, where the package manager can say whose a library is.
    if command -v dpkg >/dev/null; then
        for lib in "$appdir"/usr/lib/*.so*; do
            owner=$(dpkg -S "*/$(basename "$lib")" 2>/dev/null | head -1 | cut -d: -f1 | cut -d, -f1 || true)
            # FreeRDP built from source (packaging/linux/release.Dockerfile) is no package's.
            if [ -z "$owner" ] && [ -f /usr/local/share/doc/freerdp/copyright ]; then
                case "$(basename "$lib")" in
                    libfreerdp*|libwinpr*|librdtk*|libuwac*)
                        install -Dm644 /usr/local/share/doc/freerdp/copyright "$appdir/usr/share/doc/ony/licenses/freerdp"
                        continue ;;
                esac
            fi
            if [ -z "$owner" ] || [ ! -f "/usr/share/doc/$owner/copyright" ]; then
                echo "note: no licence text found for $(basename "$lib")"
                continue
            fi
            install -Dm644 "/usr/share/doc/$owner/copyright" "$appdir/usr/share/doc/ony/licenses/$owner"
        done
    fi

    absent=$(libraries "$appdir/usr" | grep 'not found' | sort -u || true)
    [ -z "$absent" ] || die "libraries missing from the bundle: $absent"
    for lib in libfreerdp3.so.3 libcrypto.so.3; do
        [ -e "$appdir/usr/lib/$lib" ] || die "$lib was not bundled"
    done

    # The newest glibc anything in the bundle asks for: the oldest system the packages run on.
    glibc=$(find "$appdir/usr" -type f \( -name ony -o -name '*.so*' \) -exec objdump -T {} + 2>/dev/null \
        | grep -oE 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -1 || true)
    [ -n "$glibc" ] || die "could not read which glibc the bundle needs"
    echo "the bundle needs glibc $glibc or newer"
    if [ -n "${ONY_MAX_GLIBC:-}" ] && [ "$(printf '%s\n%s\n' "$glibc" "$ONY_MAX_GLIBC" | sort -V | tail -1)" != "$ONY_MAX_GLIBC" ]; then
        find "$appdir/usr" -type f \( -name ony -o -name '*.so*' \) -print0 | while IFS= read -r -d '' f; do
            newest=$(objdump -T "$f" 2>/dev/null | grep -oE 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -1 || true)
            [ -z "$newest" ] || [ "$(printf '%s\n%s\n' "$newest" "$ONY_MAX_GLIBC" | sort -V | tail -1)" = "$ONY_MAX_GLIBC" ] \
                || echo "  $(basename "$f") needs glibc $newest"
        done
        die "the packages would need glibc $glibc, newer than $ONY_MAX_GLIBC: build them on an older system (packaging/linux/release.Dockerfile)"
    fi

    step "AppImage"
    LDAI_OUTPUT="$root/$appimage" "$linuxdeploy" --appdir "$appdir" --output appimage
    [ -f "$appimage" ] || die "$appimage was not made"
fi

if [ -n "$linuxdeploy" ] && [ -n "$nfpm" ]; then
    # What the bundle takes from the system: every library something in it names that is not in
    # it, and the two the interface opens by itself. In the .rpm by library, because Fedora and
    # openSUSE name the packages differently; the others by package. And a font: GPUI ends the
    # program at start-up where it finds none of those it knows.
    deb_needs="\"libc6 (>= $glibc)\", openssh-client, fonts-dejavu-core"
    rpm_needs="\"libc.so.6(GLIBC_$glibc)(64bit)\", openssh-clients, \"font(dejavusansmono)\""
    arch_needs="\"glibc>=$glibc\", openssh, ttf-dejavu"
    needed=$(find "$appdir/usr" -type f \( -name ony -o -name '*.so*' \) -exec readelf -d {} + 2>/dev/null \
        | sed -n 's/.*(NEEDED).*\[\(.*\)\]$/\1/p' || true)
    while IFS= read -r lib; do
        [ ! -e "$appdir/usr/lib/$lib" ] || continue
        case "$lib" in
            ld-linux*|libc.so.6|libm.so.6|libresolv.so.2|libdl.so.2|libpthread.so.0|librt.so.1) continue ;;
            # libasound2t64 from Ubuntu 24.04 and Debian 13 on, libasound2 before.
            libasound.so.2) names="libasound2t64|libasound2 alsa-lib" ;;
            libcom_err.so.2) names="libcom-err2 e2fsprogs" ;;
            libfontconfig.so.1) names="libfontconfig1 fontconfig" ;;
            libdrm.so.2) names="libdrm2 libdrm" ;;
            libfreetype.so.6) names="libfreetype6 freetype2" ;;
            libfribidi.so.0) names="libfribidi0 fribidi" ;;
            libgcc_s.so.1) names="libgcc-s1 gcc-libs" ;;
            libgmp.so.10) names="libgmp10 gmp" ;;
            libgpg-error.so.0) names="libgpg-error0 libgpg-error" ;;
            libharfbuzz.so.0) names="libharfbuzz0b harfbuzz" ;;
            libstdc++.so.6) names="libstdc++6 gcc-libs" ;;
            libusb-1.0.so.0) names="libusb-1.0-0 libusb" ;;
            libvulkan.so.1) names="libvulkan1 vulkan-icd-loader" ;;
            libwayland-client.so.0) names="libwayland-client0 wayland" ;;
            libX11.so.6) names="libx11-6 libx11" ;;
            libX11-xcb.so.1) names="libx11-xcb1 libx11" ;;
            libxcb.so.1) names="libxcb1 libxcb" ;;
            libz.so.1) names="zlib1g zlib" ;;
            *) die "the bundle needs $lib from the system, and this script does not know its package" ;;
        esac
        deb_needs+=", $(printf '%s' "${names% *}" | sed 's/|/ | /g')"
        rpm_needs+=", \"$lib()(64bit)\""
        case ", $arch_needs," in *", ${names#* },"*) ;; *) arch_needs+=", ${names#* }" ;; esac
    done < <(printf '%s\nlibvulkan.so.1\nlibwayland-client.so.0\n' "$needed" | sort -u)
    step ".deb, .rpm and Arch package (glibc $glibc or newer)"
    echo "from the system: $deb_needs"
    cat > "$work/nfpm.yaml" <<YAML
name: ony
arch: $deb_arch
platform: linux
version: "$version"
release: "1"
section: net
priority: optional
maintainer: Ony developers
description: |
  SSH, SFTP, RDP, VNC and database connections, kept in one file
  Ony keeps your connections in a file you can read, edit and track in version control.
  An mRemoteNG confCons.xml opens as it is and is converted beside it, leaving the original
  untouched.
homepage: https://github.com/Sceptive/Ony
license: GPL-2.0-or-later
contents:
  # /usr/bin/ony is a link: the program finds its libraries beside where it really is.
  - {src: $appdir/usr/bin/ony, dst: /usr/lib/ony/bin/ony, file_info: {mode: 0755}}
  - {src: $appdir/usr/lib, dst: /usr/lib/ony/lib, type: tree}
  - {src: ../lib/ony/bin/ony, dst: /usr/bin/ony, type: symlink}
  - {src: $appdir/usr/share/doc/ony, dst: /usr/share/doc/ony, type: tree}
  - {src: packaging/linux/app.ony.Ony.desktop, dst: /usr/share/applications/app.ony.Ony.desktop}
  - {src: packaging/linux/app.ony.Ony.metainfo.xml, dst: /usr/share/metainfo/app.ony.Ony.metainfo.xml}
  - {src: packaging/linux/app.ony.Ony.mime.xml, dst: /usr/share/mime/packages/app.ony.Ony.xml}
$(for s in 16 24 32 48 64 128 256 512; do
    echo "  - {src: packaging/linux/icons/${s}x$s/app.ony.Ony.png, dst: /usr/share/icons/hicolor/${s}x$s/apps/app.ony.Ony.png}"
done)
overrides:
  deb:
    depends: [$deb_needs]
    recommends: [mesa-vulkan-drivers, xdg-desktop-portal, "gnome-keyring | kwalletmanager"]
  # By library, not by package: Fedora and openSUSE name the packages differently.
  rpm:
    depends: [$rpm_needs]
    recommends: [xdg-desktop-portal]
  archlinux:
    depends: [$arch_needs]
YAML
    "$nfpm" package -f "$work/nfpm.yaml" -p deb -t "$deb"
    "$nfpm" package -f "$work/nfpm.yaml" -p rpm -t "$rpm"
    "$nfpm" package -f "$work/nfpm.yaml" -p archlinux -t "$pkg"
fi

if [ "${ONY_FLATPAK:-0}" = 1 ]; then
    step "Flatpak"
    scripts/package-flatpak.sh
fi

step "Done"
for made in "$appimage" "$deb" "$rpm" "$pkg" "$flatpak"; do
    [ ! -f "$made" ] || ls -l "$made"
done
