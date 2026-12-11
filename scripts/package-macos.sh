#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Packages the build in dist/<target>/ as Ony.app and a DMG, on a Mac, for that Mac's
# architecture (native builds only). Builds first when dist/ has no release build of the code
# as it is now, so what is bundled is always this source (scripts/ensure-build.sh).
#
#   scripts/package-macos.sh
#
# Settings, all from the environment and all optional:
#   ONY_BUNDLE_ID          bundle identifier (default app.ony.Ony; set the real one to ship)
#   ONY_SIGN_IDENTITY      a "Developer ID Application: …" identity from the keychain; without
#                          it the app is signed ad hoc and runs only on this Mac
#   ONY_NOTARY_PROFILE     a notarytool keychain profile (xcrun notarytool store-credentials);
#                          with it and a Developer ID identity the DMG is notarized and stapled
#   ONY_SPARKLE_FRAMEWORK  path to Sparkle.framework (2.x) to embed
#   ONY_APPCAST_URL        the appcast feed URL                } all three, or no update check
#   ONY_SPARKLE_PUBLIC_KEY the EdDSA public key (generate_keys) }
#   ONY_APP_ICON           an .icns file for the app icon (default packaging/macos/Ony.icns,
#                          made by scripts/make-icons.sh)
#
# Result: dist/<target>/Ony.app and dist/Ony-<version>-macos-<arch>.dmg.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

die() { echo "error: $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }

[ "$(uname -s)" = Darwin ] || die "package-macos.sh runs on macOS"
target=$(rustc -vV | sed -n 's/^host: //p')
dist="dist/$target"
# Never a package of older code: builds first unless dist/ holds a release build of the
# source as it is now (see scripts/ensure-build.sh).
scripts/ensure-build.sh

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
short=${version%%-*}                  # CFBundleShortVersionString takes numbers only
build=$(git rev-list --count HEAD 2>/dev/null || echo 1)
arch=$(uname -m)
bundle_id=${ONY_BUNDLE_ID:-app.ony.Ony}
identity=${ONY_SIGN_IDENTITY:-}
# FreeRDP and OpenSSL from Homebrew are built for the macOS they were installed on.
min_macos=26.0

app="$dist/Ony.app"
step "Making $app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"
cp "$dist/ony" "$app/Contents/MacOS/ony"
# The interface text and the connection icons are built into the binary; the .lproj folders
# are there so that macOS knows which languages Ony has (CFBundleLocalizations as well).
localizations=""
for d in resources/*.lproj; do
    lang=$(basename "$d" .lproj)
    mkdir -p "$app/Contents/Resources/$lang.lproj"
    localizations+="        <string>$lang</string>"$'\n'
done
cp NOTICE LICENSE "$app/Contents/Resources/" 2>/dev/null || true
cp crates/ony-app/fonts/OFL.txt "$app/Contents/Resources/IBM-Plex-OFL.txt"
cp crates/ony-app/fonts/OFL-Norwester.txt "$app/Contents/Resources/Norwester-OFL.txt"

step "Bundling FreeRDP and OpenSSL"
# The RDP engine links Homebrew's dylibs. They go into Contents/Frameworks with every dylib
# they need in turn, and their install names become @rpath/<name>, so the app needs nothing
# from /opt/homebrew. OpenSSL's legacy provider is loaded at run time, not linked: it gives
# MD4, which NTLM needs against Windows computers outside a domain. It must be the one built
# for the libcrypto FreeRDP links (openssl@4). As in mRemoteNXT's build/package.sh.
legacy=$(python3 -I -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' \
    "$(brew --prefix openssl@4 2>/dev/null || echo /opt/homebrew/opt/openssl@4)/lib/ossl-modules/legacy.dylib")
[ -f "$legacy" ] || die "OpenSSL's legacy provider is missing ($legacy): brew install openssl@4"
python3 -I - "$app/Contents/MacOS/ony" "$app/Contents/Frameworks" "$legacy" <<'PY'
import os, shutil, subprocess, sys
main, frameworks, legacy = sys.argv[1:]

def external(path):
    return path.startswith(("/opt/homebrew/", "/usr/local/"))

def deps(binary):
    lines = subprocess.run(["otool", "-L", binary], check=True, capture_output=True,
                           text=True).stdout.splitlines()[1:]
    return [line.split(" (")[0].strip() for line in lines]

def run(*args):
    subprocess.run(args, check=True, capture_output=True)

# Every external dylib, followed through the ones they link.
found, queue = {}, [main]
while queue:
    for dep in deps(queue.pop()):
        if external(dep):
            real = os.path.realpath(dep)
            name = os.path.basename(real)
            if name not in found:
                found[name] = real
                queue.append(real)
for name, real in found.items():
    shutil.copy(real, os.path.join(frameworks, name))
    os.chmod(os.path.join(frameworks, name), 0o644)
shutil.copy(legacy, os.path.join(frameworks, "legacy.dylib"))
os.chmod(os.path.join(frameworks, "legacy.dylib"), 0o644)

crypto = sorted(n for n in os.listdir(frameworks) if n.startswith("libcrypto."))
if crypto != ["libcrypto.4.dylib"]:
    sys.exit(f"one OpenSSL expected in Frameworks (libcrypto.4.dylib), found {crypto}")
if any("freerdp-server" in n for n in found):
    sys.exit("the app links the RDP test server: package a build made without tests")

def rewrite(binary):
    for dep in deps(binary):
        if external(dep):
            run("install_name_tool", "-change", dep,
                "@rpath/" + os.path.basename(os.path.realpath(dep)), binary)

for name in list(found) + ["legacy.dylib"]:
    lib = os.path.join(frameworks, name)
    run("install_name_tool", "-id", "@rpath/" + name, lib)
    rewrite(lib)
    # Install names that are not paths (the dylibs' own @rpath ones) resolve next to them.
    if b"path @loader_path " not in subprocess.run(["otool", "-l", lib], check=True,
                                                    capture_output=True).stdout:
        run("install_name_tool", "-add_rpath", "@loader_path", lib)
rewrite(main)
rpaths = subprocess.run(["otool", "-l", main], check=True, capture_output=True, text=True).stdout
if "@executable_path/../Frameworks" not in rpaths:
    run("install_name_tool", "-add_rpath", "@executable_path/../Frameworks", main)

for binary in [main] + [os.path.join(frameworks, n) for n in os.listdir(frameworks)
                        if n.endswith(".dylib")]:
    left = [d for d in deps(binary) if external(d)]
    if left:
        sys.exit(f"{binary} still links {left}")
print(f"{len(found)} dylibs and the legacy provider in Contents/Frameworks")
PY

icon=""
ONY_APP_ICON=${ONY_APP_ICON-packaging/macos/Ony.icns}
if [ -n "$ONY_APP_ICON" ]; then
    [ -f "$ONY_APP_ICON" ] || die "$ONY_APP_ICON not found; run scripts/make-icons.sh"
    cp "$ONY_APP_ICON" "$app/Contents/Resources/Ony.icns"
    icon="    <key>CFBundleIconFile</key>
    <string>Ony</string>"
fi

sparkle=""
if [ -n "${ONY_SPARKLE_FRAMEWORK:-}" ]; then
    [ -n "${ONY_APPCAST_URL:-}" ] && [ -n "${ONY_SPARKLE_PUBLIC_KEY:-}" ] \
        || die "ONY_SPARKLE_FRAMEWORK needs ONY_APPCAST_URL and ONY_SPARKLE_PUBLIC_KEY"
    ditto "$ONY_SPARKLE_FRAMEWORK" "$app/Contents/Frameworks/Sparkle.framework"
    sparkle="    <key>SUFeedURL</key>
    <string>$ONY_APPCAST_URL</string>
    <key>SUPublicEDKey</key>
    <string>$ONY_SPARKLE_PUBLIC_KEY</string>
    <key>SUEnableAutomaticChecks</key>
    <true/>"
fi

python3 -I - "$app/Contents/Info.plist" "$bundle_id" "$short" "$build" "$min_macos" \
    "$localizations" "$icon" "$sparkle" <<'PY'
import sys, pathlib
out, bundle_id, version, build, min_macos, locs, icon, sparkle = sys.argv[1:]
text = pathlib.Path("packaging/macos/Info.plist.in").read_text()
for k, v in {"@BUNDLE_ID@": bundle_id, "@VERSION@": version, "@BUILD@": build,
             "@MIN_MACOS@": min_macos, "@LOCALIZATIONS@": locs.rstrip("\n"),
             "@ICON@": icon, "@SPARKLE@": sparkle}.items():
    text = text.replace(k, v)
pathlib.Path(out).write_text(text)
PY
plutil -lint "$app/Contents/Info.plist" >/dev/null

step "Signing"
if [ -n "$identity" ]; then
    sign=(codesign --force --timestamp --options runtime --sign "$identity")
else
    echo "ONY_SIGN_IDENTITY not set: signing ad hoc (runs on this Mac only, not notarized)"
    sign=(codesign --force --sign -)
fi
# Inside out: the bundled dylibs, Sparkle's helpers, then the framework, then the app.
for lib in "$app/Contents/Frameworks"/*.dylib; do
    [ -e "$lib" ] && "${sign[@]}" "$lib"
done
if [ -d "$app/Contents/Frameworks/Sparkle.framework" ]; then
    fw="$app/Contents/Frameworks/Sparkle.framework/Versions/B"
    for helper in "$fw/XPCServices/Installer.xpc" "$fw/XPCServices/Downloader.xpc" \
                  "$fw/Autoupdate" "$fw/Updater.app"; do
        [ -e "$helper" ] && "${sign[@]}" "$helper"
    done
    "${sign[@]}" "$app/Contents/Frameworks/Sparkle.framework"
fi
"${sign[@]}" --entitlements packaging/macos/Ony.entitlements "$app"
codesign --verify --deep --strict "$app"

dmg="dist/Ony-$version-macos-$arch.dmg"
step "Making $dmg"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/Ony.app"
ln -s /Applications "$stage/Applications"
rm -f "$dmg"
hdiutil create -quiet -volname "Ony $version" -srcfolder "$stage" -fs HFS+ -format UDZO "$dmg"
if [ -n "$identity" ]; then codesign --force --timestamp --sign "$identity" "$dmg"; fi

if [ -n "$identity" ] && [ -n "${ONY_NOTARY_PROFILE:-}" ]; then
    step "Notarizing"
    xcrun notarytool submit "$dmg" --keychain-profile "$ONY_NOTARY_PROFILE" --wait
    xcrun stapler staple "$dmg"
    xcrun stapler validate "$dmg"
    spctl --assess --type open --context context:primary-signature -v "$dmg"
else
    echo "Not notarized (needs ONY_SIGN_IDENTITY with a Developer ID and ONY_NOTARY_PROFILE)"
fi

step "Done"
ls -l "$dmg"
