# Releasing Ony for macOS

Releases are made on a Mac, signed with Sceptive's Developer ID (team `GBWF586RFG`), notarized
by Apple, and offered to installed copies through [Sparkle](https://sparkle-project.org). Each
release, with its DMG, is a GitHub release of this repository, which has to be public: Sparkle
downloads without logging in. The update feed lives apart, in
[Sceptive/Ony-releases](https://github.com/Sceptive/Ony-releases), whose GitHub Pages serve it;
its address is in every copy shipped, so it stays there. Until 2026-12-16 the DMGs were
published there too, while this repository was private.

## How an update reaches a Mac

1. Ony ships `Sparkle.framework` inside the app (`Contents/Frameworks`), with two values in its
   `Info.plist`: `SUFeedURL`, the feed at `https://sceptive.github.io/Ony-releases/appcast.xml`,
   and `SUPublicEDKey`, the public half of Sceptive's Sparkle key
   (`packaging/macos/sparkle-public-key`).
2. `ony-update` loads Sparkle when the app starts. Sparkle asks on the second launch whether to
   check automatically, then checks the feed once a day; *Check for Updates…* in the app menu
   checks at once.
3. The feed lists each version: its build number (`sparkle:version`, compared with the app's
   `CFBundleVersion`, the commit count), the DMG's address (in this repository's releases) and
   its EdDSA signature.
4. Sparkle installs a newer version only if the DMG's signature matches the public key built into
   the running app **and** the new app is signed with the same Developer ID. Someone who could
   change the feed or the download still cannot ship an update.

Both the feed address and the public key are fixed in every copy shipped. Losing the Sparkle
private key means installed copies can never update again; keep its backup.

## Once per Mac

1. The **Developer ID Application** certificate of team `GBWF586RFG`, with its private key, in
   the login keychain (Xcode › Settings › Accounts › Manage Certificates, or the `.p12` backup).
2. A **notarytool profile** named `ony-notary`, from an App Store Connect API key with the
   Developer role:

       xcrun notarytool store-credentials ony-notary --key <AuthKey_XXXX.p8> --key-id <id> --issuer <issuer>

3. Sparkle's tools: `scripts/fetch-sparkle.sh` downloads the pinned version into
   `target/sparkle`.
4. The **Sparkle private key** in the login keychain. On the first Mac only:
   `target/sparkle/bin/generate_keys` makes it and prints the public key, which goes into
   `packaging/macos/sparkle-public-key` (committed; it is not secret). Back the private key up
   with `generate_keys -x <file>` into the password manager and delete the file. On another Mac:
   `generate_keys -f <file>` imports it.

## Each release

For a release on macOS, Linux and Windows together, follow [RELEASE_GUIDE.md](RELEASE_GUIDE.md)
instead. The steps below release this platform on its own.

1. Set the version in `Cargo.toml`, commit, push, and leave the working tree clean.
2. `scripts/release-macos.sh` builds, signs, notarizes and staples the DMG, signs it for
   Sparkle, and writes the feed with the new version into `target/ony-releases/appcast.xml`.
   Try the DMG from `dist/` on a Mac first.
3. `scripts/release-macos.sh --publish` does the same, then creates the release `v<version>` in
   Sceptive/Ony with the DMG, tagged on the commit it was built from, and pushes the feed to
   Sceptive/Ony-releases. Installed copies see it at their next check. Before building, it
   stops if Sceptive/Ony is not public, the commit is not pushed, or the version was released
   already.

`ONY_RELEASES_REPO` and `ONY_FEED_REPO` change the two repositories, for a trial run against
others.
