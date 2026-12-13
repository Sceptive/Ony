# The app icon and the wordmark

Ony's mark is "O.": the O of Ony, open at the top right, and a node just past the opening, a
connection leaving for somewhere else, whatever it runs. The colours are Tokyo Night's: the
ring from purple `#bb9af7` to blue `#7aa2f7`, the node cyan `#7dcfff`, on `#2a2f45` to
`#16161e`.

| File | What it is |
|---|---|
| `ony.svg` | the app icon's artwork: a full-bleed 1024 square, the mark centred at about 62% of its width |
| `wordmark-dark.svg`, `wordmark-light.svg` | "Ony" for a dark and a light background: the app icon's mark (the open ring and its node) as the O, then "ny" in Outfit SemiBold (as outlines) |
| `OFL-Outfit.txt` | Outfit's licence, the SIL Open Font License 1.1 |

The toolbar draws the wordmark from `resources/ui-icons/logo-ring.svg`, `logo-node.svg` and
`logo-ny.svg`: the same drawing in three single-colour layers with one view box, so that the
theme colours each (the accent, cyan, the text colour).

`scripts/make-icons.sh` makes every platform's icon from `ony.svg` (rsvg-convert, ImageMagick 7,
and `iconutil` for the `.icns`), and its output is kept in git:

| File | For |
|---|---|
| `packaging/macos/Ony.icns` | the Mac app (`Ony.app`), 16 to 1024 pixels: a full-bleed square, which macOS 26 masks to its own shape (an icon with transparent margins gets a grey plate there) |
| `packaging/windows/Ony.ico` | the Windows installer, Start menu and Apps & features, 16 to 256 pixels |
| `packaging/linux/icons/<n>x<n>/app.ony.Ony.png` | Linux (hicolor theme): the .deb, Flatpak and AppImage, 16 to 512 pixels |

To change the icon, edit `ony.svg` and run `scripts/make-icons.sh`.
