# Phase 1 sign-off (macOS)

Linux and Windows are left out of this sign-off by decision (2026-12-09); their spike
checks, packages and test runs come later. Each line says how it was checked and when.

## Automated

| Check | Command | State |
|---|---|---|
| Format, clippy (`-D warnings`), every test: unit, sshd integration, GPUI view tests | `scripts/build.sh --debug --test` | passes here, 2026-12-09 (120 tests) |
| CI on macOS | GitHub Actions, run by hand (`workflow_dispatch`) | passed on 2026-12-13 (macOS and Ubuntu). The workflows were removed on 2026-12-16: builds and checks are local since |

## GUI suite (OculiX)

`scripts/gui-tests.sh`, five tests in `tests/gui/phase1.robot`. **Written, not run yet.**
Before the first run: Screen Recording and Accessibility for the terminal, and the OculiX
engine's SHA-256 checked and passed as `ONY_OCULIX_JAR_SHA256`. Attach
`target/gui-report/report.html` here when it passes.

## Package

| Step | State |
|---|---|
| Release build, `Ony.app` and DMG | done: `ONY_SIGN_IDENTITY=<Developer ID> scripts/build.sh --package` |
| Signed with Developer ID, hardened runtime, secure timestamp | done and verified (`codesign --verify --deep --strict`, `codesign -dvv`) |
| Starts signed, under the hardened runtime | checked: runs, stays up |
| Only system libraries linked | checked (`otool -L`) |
| Licences in the bundle: LICENSE, NOTICE, IBM Plex and Norwester OFL | done |
| Notarized and stapled | done 2026-12-14 with the `ony-notary` profile: accepted and stapled; `spctl` says "Notarized Developer ID" for the DMG and the app |
| Bundle identifier | `com.sceptive.ony` on macOS (`ONY_BUNDLE_ID` overrides it); `.ony` files are `com.sceptive.ony.connections`. Linux keeps `app.ony.Ony` |
| Sparkle updates | decided and wired: the feed is `https://sceptive.github.io/Ony-releases/appcast.xml` (GitHub Pages of `Sceptive/Ony-releases`), the public key is in `packaging/macos/sparkle-public-key`, and `scripts/release-macos.sh` signs each DMG. **To do:** a first real release through it, and an update seen arriving in an older build |

## By hand, on a Mac

- [ ] Protocol menu icons in Quick Connect, and the key menu beside it (Automatic, Password, Key file, SSH agent, Choose key file…, Generate key…).
- [ ] The cross-fade when the theme changes, and following macOS light/dark with Appearance on System.
- [ ] Closing a window while a password prompt waits: it closes at once.
- [ ] The unlock dialog with Remember off: Return opens the file.
- [ ] A real ssh password prompt, focus in the answer box.
- [ ] The notarized DMG opened on a second Mac that never ran Ony: no Gatekeeper warning.
- [ ] On that Mac, the first connection to a LAN machine: macOS asks for local network access with Ony's sentence.
