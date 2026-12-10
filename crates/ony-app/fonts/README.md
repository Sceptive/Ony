# Fonts

IBM Plex, by IBM, under the SIL Open Font License 1.1 (`OFL.txt`), and Norwester, by Jamie
Wilson, under the same licence (`OFL-Norwester.txt`). Built into the `ony`
executable and registered at start-up, so the interface looks the same on every machine
whether or not the fonts are installed.

| Family | Used for | Release | Files |
|---|---|---|---|
| IBM Plex Sans | the interface | [`@ibm/plex-sans@1.3.6`](https://github.com/IBM/plex/releases/tag/%40ibm%2Fplex-sans%401.3.6), `ibm-plex-sans.zip` (SHA-256 `a52bd405930040a6bfdb5c8aff67f1b7205538999986e2186d8f8895ca6a5de1`) | Regular, Italic, Medium, SemiBold, Bold and their italics, from `fonts/complete/ttf` |
| IBM Plex Mono | the terminal | [`@ibm/plex-mono@2.5.0`](https://github.com/IBM/plex/releases/tag/%40ibm%2Fplex-mono%402.5.0), `ibm-plex-mono.zip` (SHA-256 `6d23f01257663d8cc49a0d64c22ced630b79e0e2a0ac08a0da86e9a38bbc481c`) | Regular, Italic, Bold, Bold Italic, from `fonts/complete/ttf` |
| Norwester | the "Ony." logo in the toolbar | Norwester 1.002 (jamiewilson.io), `norwester.otf` (SHA-256 `76c945ff05194937565da5f2057b40c260a767b18dc67cdd0d85714d332b881b`) | Regular |

The files are copied unchanged; "Norwester" is a Reserved Font Name, so the file is never
modified or subset. Updating them is a `deps/` change of its own: replace the
files from the new release and update this table.
