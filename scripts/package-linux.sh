#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Packages the build in dist/<target>/ for Linux, on Linux, for that machine's architecture:
#   - dist/ony_<version>_<arch>.deb    with cargo-deb (cargo install cargo-deb)
#   - dist/Ony-<version>-<arch>.AppImage  with linuxdeploy (on PATH, or LINUXDEPLOY=<path>)
#   - the Flatpak with flatpak-builder, when ONY_FLATPAK=1 (packaging/linux/app.ony.Ony.yml)
# A tool that is missing is reported and its package skipped, or, with ONY_REQUIRE_ALL=1 (as
# the release workflow sets it), the script fails: a release must not quietly lack a package.
# Builds first when dist/ has no release build of the code as it is now
# (scripts/ensure-build.sh).
#
# Updates come from the package manager, Flatpak, or AppImageUpdate; Ony has no updater here.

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
dist="dist/$target"
# Never a package of older code: builds first unless dist/ holds a release build of the
# source as it is now (see scripts/ensure-build.sh).
scripts/ensure-build.sh
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(uname -m)

step ".deb"
if cargo deb --version >/dev/null 2>&1; then
    # cargo-deb takes target/release/ony, which `cargo test` (build.sh --test) rebuilds with
    # the RDP test server in it; the binary checked above goes in its place.
    install -m755 "$dist/ony" target/release/ony
    cargo deb --no-build -p ony-app --output dist/
else
    missing "cargo-deb not installed (cargo install cargo-deb)"
fi

step "AppImage"
linuxdeploy=${LINUXDEPLOY:-$(command -v linuxdeploy || command -v "linuxdeploy-$arch.AppImage" || true)}
if [ -n "$linuxdeploy" ]; then
    appdir=$(mktemp -d)/AppDir
    trap 'rm -rf "$(dirname "$appdir")"' EXIT
    install -Dm755 "$dist/ony" "$appdir/usr/bin/ony"
    install -Dm644 packaging/linux/app.ony.Ony.metainfo.xml "$appdir/usr/share/metainfo/app.ony.Ony.appdata.xml"
    install -Dm644 packaging/linux/app.ony.Ony.mime.xml \
        "$appdir/usr/share/mime/packages/app.ony.Ony.xml"
    # The AppStream metadata is checked here, offline: linuxdeploy's own check also opens
    # every link in it and stops on one it cannot reach, which a private repository's
    # homepage is to anyone not logged in. Everything else is checked the same.
    if command -v appstreamcli >/dev/null; then
        appstreamcli validate --no-net packaging/linux/app.ony.Ony.metainfo.xml \
            || die "the AppStream metadata does not validate"
    else
        missing "appstreamcli not installed (the appstream package)"
    fi
    LDAI_NO_APPSTREAM=1 ARCH=$arch LINUXDEPLOY_OUTPUT_VERSION=$version "$linuxdeploy" --appdir "$appdir" \
        --desktop-file packaging/linux/app.ony.Ony.desktop \
        --icon-file packaging/linux/icons/256x256/app.ony.Ony.png \
        --output appimage
    mv Ony-*.AppImage dist/
else
    missing "linuxdeploy not found (https://github.com/linuxdeploy/linuxdeploy)"
fi

if [ "${ONY_FLATPAK:-0}" = 1 ]; then
    step "Flatpak"
    command -v flatpak-builder >/dev/null || die "flatpak-builder not installed"
    flatpak-builder --force-clean --repo=dist/flatpak-repo build-flatpak packaging/linux/app.ony.Ony.yml
    flatpak build-bundle dist/flatpak-repo "dist/Ony-$version-$arch.flatpak" app.ony.Ony
fi

step "Done"
ls -l dist/*.deb dist/*.AppImage dist/*.flatpak 2>/dev/null || true
