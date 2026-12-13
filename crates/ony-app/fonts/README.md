# Fonts

IBM Plex Mono, by IBM, under the SIL Open Font License 1.1 (`OFL.txt`). Built into the `ony`
executable and registered at start-up, so the interface looks the same on every machine
whether or not the fonts are installed.

| Family | Used for | Release | Files |
|---|---|---|---|
| IBM Plex Mono | the interface and the terminal | [`@ibm/plex-mono@2.5.0`](https://github.com/IBM/plex/releases/tag/%40ibm%2Fplex-mono%402.5.0), `ibm-plex-mono.zip` (SHA-256 `6d23f01257663d8cc49a0d64c22ced630b79e0e2a0ac08a0da86e9a38bbc481c`) | Regular, Medium, SemiBold, Bold and their italics, from `fonts/complete/ttf` |

The files are copied unchanged; "Plex" is a Reserved Font Name, so they are never modified or
subset. The "Ony" wordmark in the toolbar is a drawing, not a font: see `packaging/icon`. Updating them is a `deps/` change of its own: replace the
files from the new release and update this table.
