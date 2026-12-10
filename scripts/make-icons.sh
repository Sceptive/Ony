#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Makes the app icons from packaging/icon/source.jpg (the artwork, 1408×1408):
#   packaging/macos/Ony.icns                     macOS 26: a full-bleed opaque square, which
#                                                the system masks to its own rounded shape
#   packaging/windows/Ony.ico                    Windows, 16 to 256 pixels
#   packaging/linux/icons/<n>x<n>/app.ony.Ony.png  Linux (hicolor), 16 to 512 pixels
# The outputs are kept in git; run this again after changing the artwork. Needs ImageMagick 7,
# and iconutil (macOS) for the .icns.
#
#   scripts/make-icons.sh

set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
src=packaging/icon/source.jpg
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The crops, around the portal: in the artwork it spans about 860×1047 from (280,168).
# FLAT_CROP for the rounded tiles (Windows, Linux); MAC_CROP a little wider, for macOS's mask.
FLAT_CROP=1190x1190+115+96
MAC_CROP=1300x1300+60+41
# The tile's faint edge, so that it keeps an outline on a background of its own colour.
RIM="rgba(60,70,90,0.28)"

magick "$src" -crop "$FLAT_CROP" +repage -resize 1024x1024 "$work/art.png"

# tile SIZE RADIUS OUT: the artwork in a rounded square, with a faint rim (RIM) so that
# the tile keeps an edge on a background of its own colour.
tile() {
    local size=$1 radius=$2 out=$3
    local rim=$((size / 256 > 0 ? size / 256 : 1))
    local last=$((size - 1)) inner=$((size - 1 - size / 256))
    magick "$work/art.png" -resize "${size}x${size}" \
        \( -size "${size}x${size}" xc:none -fill white \
           -draw "roundrectangle 0,0 $last,$last $radius,$radius" \) \
        -alpha set -compose DstIn -composite \
        \( -size "${size}x${size}" xc:none -fill none -stroke "$RIM" \
           -strokewidth "$rim" \
           -draw "roundrectangle $((rim / 2)),$((rim / 2)) $inner,$inner $radius,$radius" \) \
        -compose Over -composite "$out"
}

# macOS 26 masks an app icon to its own rounded shape, and puts one that is not a full
# opaque square (a rounded square with transparent margins, as before macOS 26) on a grey
# plate. So the Mac icon fills the square, from a wider crop so that the corners of the
# mask stay clear of the base.
magick "$src" -crop "$MAC_CROP" +repage -resize 1024x1024 -alpha off "$work/mac-1024.png"

# Windows and Linux: the rounded square nearly fills the canvas, as their icons do.
tile 992 200 "$work/flat-tile.png"
magick -size 1024x1024 xc:none "$work/flat-tile.png" -gravity center -composite "$work/flat-1024.png"

# Small sizes: resized from the large one, then a little sharpening so the ring stays crisp.
small() { # SRC SIZE OUT
    if [ "$2" -le 64 ]; then
        magick "$1" -filter Lanczos -resize "$2x$2" -unsharp 0x0.6+0.8+0 "$3"
    else
        magick "$1" -filter Lanczos -resize "$2x$2" "$3"
    fi
}

if command -v iconutil >/dev/null; then
    set_dir="$work/Ony.iconset"
    mkdir -p "$set_dir"
    for s in 16 32 128 256 512; do
        small "$work/mac-1024.png" "$s" "$set_dir/icon_${s}x${s}.png"
        small "$work/mac-1024.png" "$((s * 2))" "$set_dir/icon_${s}x${s}@2x.png"
    done
    iconutil -c icns "$set_dir" -o packaging/macos/Ony.icns
    echo "packaging/macos/Ony.icns"
else
    echo "iconutil not found (macOS only): Ony.icns not made"
fi

ico=()
for s in 16 20 24 32 40 48 64 96 128 256; do
    small "$work/flat-1024.png" "$s" "$work/ico-$s.png"
    ico+=("$work/ico-$s.png")
done
magick "${ico[@]}" packaging/windows/Ony.ico
echo "packaging/windows/Ony.ico"

for s in 16 24 32 48 64 128 256 512; do
    mkdir -p "packaging/linux/icons/${s}x${s}"
    small "$work/flat-1024.png" "$s" "packaging/linux/icons/${s}x${s}/app.ony.Ony.png"
done
echo "packaging/linux/icons/*/app.ony.Ony.png"

# For a look at the result.
if [ -n "${ONY_ICON_PREVIEW:-}" ]; then
    cp "$work/mac-1024.png" "$ONY_ICON_PREVIEW/mac-1024.png"
    cp "$work/flat-1024.png" "$ONY_ICON_PREVIEW/flat-1024.png"
fi
