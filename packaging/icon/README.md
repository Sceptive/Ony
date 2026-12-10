# The app icon

`source.jpg` is Ony's app icon artwork, 1408×1408: a white ring on a round base, lit in pale
blue, on a light grey background. `scripts/make-icons.sh` makes every platform's icon from it, and its output is
kept in git:

| File | For |
|---|---|
| `packaging/macos/Ony.icns` | the Mac app (`Ony.app`), 16 to 1024 pixels: a full-bleed square, which macOS 26 masks to its own shape (an icon with transparent margins gets a grey plate there) |
| `packaging/windows/Ony.ico` | the Windows installer, Start menu and Apps & features, 16 to 256 pixels |
| `packaging/linux/icons/<n>x<n>/app.ony.Ony.png` | Linux (hicolor theme): the .deb, Flatpak and AppImage, 16 to 512 pixels |

To change the icon, replace `source.jpg` and run `scripts/make-icons.sh` (ImageMagick 7; the
`.icns` needs macOS's `iconutil`). If the new picture is laid out differently, change `FLAT_CROP`
and `MAC_CROP` at the top of the script.
