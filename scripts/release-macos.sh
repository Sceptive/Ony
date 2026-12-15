#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Makes a macOS release on this Mac: Ony.app signed with the Developer ID of ONY_TEAM_ID and
# Sparkle inside, the DMG notarized and stapled, the DMG signed for Sparkle, and appcast.xml
# with the new version added. With --publish it then uploads the DMG to a GitHub release of
# the public releases repository and pushes the feed there (served by GitHub Pages).
#
#   scripts/release-macos.sh             build, sign, notarize; the feed is left in target/
#   scripts/release-macos.sh --publish   the same, then upload and push
#
# Needs, once per Mac (docs/MACOS_RELEASE.md):
#   - the Developer ID Application certificate of ONY_TEAM_ID in the keychain;
#   - a notarytool profile named ONY_NOTARY_PROFILE (xcrun notarytool store-credentials);
#   - Sparkle's private key in the keychain (target/sparkle/bin/generate_keys), whose public
#     half is packaging/macos/sparkle-public-key.
#
# Settings, from the environment:
#   ONY_TEAM_ID         default GBWF586RFG
#   ONY_NOTARY_PROFILE  default ony-notary
#   ONY_RELEASES_REPO   default Sceptive/Ony-releases

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

die() { echo "error: $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }

publish=false
case "${1:-}" in
    --publish) publish=true ;;
    "") ;;
    *) die "unknown option: $1" ;;
esac

team=${ONY_TEAM_ID:-GBWF586RFG}
profile=${ONY_NOTARY_PROFILE:-ony-notary}
repo=${ONY_RELEASES_REPO:-Sceptive/Ony-releases}
owner=${repo%%/*}
name=${repo#*/}
pages="https://$(echo "$owner" | tr '[:upper:]' '[:lower:]').github.io/$name"
appcast_url="$pages/appcast.xml"

[ "$(uname -s)" = Darwin ] || die "release-macos.sh runs on macOS"
[ -z "$(git status --porcelain)" ] || die "the working tree has changes: a release is made from a commit"

step "Checking the signing setup"
# By its SHA-1, not its name: the keychain may hold another team's Developer ID too.
identity=$(security find-identity -v -p codesigning | grep '"Developer ID Application: ' \
    | grep "($team)\"" | awk '{print $2}' | head -1)
[ -n "$identity" ] || die "no Developer ID Application certificate of team $team in the keychain"
xcrun notarytool history --keychain-profile "$profile" >/dev/null 2>&1 \
    || die "the notarytool profile '$profile' does not work (xcrun notarytool store-credentials)"
key_file=packaging/macos/sparkle-public-key
[ -s "$key_file" ] || die "$key_file is missing: run target/sparkle/bin/generate_keys and put its public key there"
public_key=$(tr -d '[:space:]' < "$key_file")
sparkle=$(scripts/fetch-sparkle.sh)
echo "team $team, notary profile $profile, Sparkle $(cat "$sparkle/VERSION"), feed $appcast_url"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
build=$(git rev-list --count HEAD)
arch=$(uname -m)
tag="v$version"
dmg="dist/Ony-$version-macos-$arch.dmg"
dmg_url="https://github.com/$repo/releases/download/$tag/$(basename "$dmg")"

step "Packaging, signing and notarizing"
ONY_SIGN_IDENTITY="$identity" ONY_NOTARY_PROFILE="$profile" \
    ONY_SPARKLE_FRAMEWORK="$sparkle/Sparkle.framework" ONY_APPCAST_URL="$appcast_url" \
    ONY_SPARKLE_PUBLIC_KEY="$public_key" scripts/package-macos.sh
[ -f "$dmg" ] || die "$dmg was not made"
xcrun stapler validate "$dmg" >/dev/null || die "$dmg is not notarized"

step "Signing the DMG for Sparkle"
# Prints: sparkle:edSignature="…" length="…"; the private key never leaves the keychain.
ed=$("$sparkle/bin/sign_update" "$dmg")
case "$ed" in *'sparkle:edSignature="'*'length="'*) ;; *) die "sign_update said: $ed" ;; esac
"$sparkle/bin/sign_update" --verify "$dmg" "$(sed -n 's/.*edSignature="\([^"]*\)".*/\1/p' <<<"$ed")" >/dev/null 2>&1 \
    || echo "note: this sign_update cannot verify; the signature is checked again by Sparkle on update"

step "Adding $version (build $build) to the feed"
work=target/ony-releases
if $publish; then
    rm -rf "$work"
    # Over SSH, as this repository is pushed: the gh login may not be the one that can push.
    git clone --quiet --depth 1 "git@github.com:$repo.git" "$work"
else
    mkdir -p "$work"
fi
min_macos=$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "dist/$(rustc -vV | sed -n 's/^host: //p')/Ony.app/Contents/Info.plist")
python3 -I - "$work/appcast.xml" "$version" "$build" "$min_macos" "$dmg_url" "$ed" \
    "https://github.com/$repo/releases/tag/$tag" "$appcast_url" <<'PY'
import sys, pathlib, email.utils, re
from xml.sax.saxutils import escape, quoteattr
path, version, build, min_macos, url, ed, notes, feed = sys.argv[1:]
p = pathlib.Path(path)
head = ('<?xml version="1.0" encoding="utf-8"?>\n'
        '<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">\n'
        '  <channel>\n    <title>Ony</title>\n    <link>' + escape(feed) + '</link>\n')
text = p.read_text() if p.exists() else head + '  </channel>\n</rss>\n'
if re.search(r'<sparkle:version>' + re.escape(build) + r'</sparkle:version>', text):
    sys.exit(f"the feed already lists build {build}")
item = (
    '    <item>\n'
    f'      <title>Ony {escape(version)}</title>\n'
    f'      <pubDate>{email.utils.formatdate(usegmt=True)}</pubDate>\n'
    f'      <sparkle:version>{escape(build)}</sparkle:version>\n'
    f'      <sparkle:shortVersionString>{escape(version)}</sparkle:shortVersionString>\n'
    f'      <sparkle:minimumSystemVersion>{escape(min_macos)}</sparkle:minimumSystemVersion>\n'
    f'      <sparkle:fullReleaseNotesLink>{escape(notes)}</sparkle:fullReleaseNotesLink>\n'
    f'      <enclosure url={quoteattr(url)} type="application/octet-stream" {ed.strip()} />\n'
    '    </item>\n')
# Newest first, after the channel's own elements.
at = text.find('    <item>')
text = text[:at] + item + text[at:] if at >= 0 else text.replace('  </channel>', item + '  </channel>')
p.write_text(text)
PY
xmllint --noout "$work/appcast.xml"

if ! $publish; then
    step "Done, not published"
    ls -l "$dmg"
    echo "The feed with this version: $work/appcast.xml"
    echo "To publish: scripts/release-macos.sh --publish"
    exit 0
fi

step "Publishing $tag to $repo"
gh release view "$tag" --repo "$repo" >/dev/null 2>&1 && die "$repo already has a release $tag"
gh release create "$tag" "$dmg" --repo "$repo" --title "Ony $version" \
    --notes "Ony $version for macOS on Apple silicon (build $build, $(git rev-parse --short HEAD))."
git -C "$work" add appcast.xml
git -C "$work" commit -q -m "Ony $version (build $build)"
git -C "$work" push -q
echo "Published: https://github.com/$repo/releases/tag/$tag; feed $appcast_url"
