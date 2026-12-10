# Phase 1 sign-off (macOS)

Linux and Windows are left out of this sign-off by decision (2026-12-09); their spike
checks, packages and test runs come later. Each line says how it was checked and when.

## Automated

| Check | Command | State |
|---|---|---|
| Format, clippy (`-D warnings`), every test: unit, sshd integration, GPUI view tests | `scripts/build.sh --debug --test` | passes here, 2026-12-09 (120 tests) |
| Compatibility with mRemoteNXT, C1 to C4 and C7, on 9 fixtures | `scripts/build.sh --compat <mrngprobe>` | passes here against `mrngprobe` from mRemoteNXT branch `test/probe-resolved-dump`; CI pins a commit without `--dump-resolved` until that branch is merged and `.github/workflows/ci.yml` points at it |
| CI on macOS | GitHub Actions | not run yet: nothing is pushed |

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
| Notarized and stapled | **to do**: `xcrun notarytool store-credentials ony-notary` once, then the build with `ONY_NOTARY_PROFILE=ony-notary`; Gatekeeper rejects the DMG until then ("Unnotarized Developer ID") |
| Bundle identifier | **to decide**: `app.ony.Ony` is the placeholder (`ONY_BUNDLE_ID`) |
| Sparkle updates | **to decide**: where the appcast lives, the EdDSA key (`generate_keys`), `ONY_SPARKLE_FRAMEWORK` |

## By hand, on a Mac

- [ ] Protocol menu icons in Quick Connect, and the key menu beside it (Automatic, Password, Key file, SSH agent, Choose key file…, Generate key…).
- [ ] The cross-fade when the theme changes, and following macOS light/dark with Appearance on System.
- [ ] Closing a window while a password prompt waits: it closes at once.
- [ ] The unlock dialog with Remember off: Return opens the file.
- [ ] A real ssh password prompt, focus in the answer box.
- [ ] The notarized DMG opened on a second Mac that never ran Ony: no Gatekeeper warning.
