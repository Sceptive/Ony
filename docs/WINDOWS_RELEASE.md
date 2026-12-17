# Releasing Ony for Windows

Releases are made on a Windows computer, for x86_64, signed with Authenticode, and offered to
installed copies through [WinSparkle](https://winsparkle.org). Each release, with its MSI, is a
GitHub release of this repository, which has to be public: WinSparkle downloads without logging
in. The macOS and Windows packages of one version share one release. The update feed lives apart,
in [Sceptive/Ony-releases](https://github.com/Sceptive/Ony-releases), whose GitHub Pages serve
it; its address is in every copy shipped, so it stays there. The macOS side is in
[MACOS_RELEASE.md](MACOS_RELEASE.md).

## How an update reaches a Windows computer

1. The MSI installs `WinSparkle.dll` and `update.ini` beside `ony.exe`. `update.ini` has the
   feed, `https://sceptive.github.io/Ony-releases/appcast-windows.xml`; the public half of
   Ony's WinSparkle key (`packaging/windows/winsparkle-public-key`); the version; and the build
   number, which is the commit count, as on macOS.
2. `ony-update` loads WinSparkle when the app starts and gives it those four. WinSparkle checks
   the feed on its own schedule; *Check for Updates…* in the app menu checks at once.
3. The feed lists each version: its build number (`sparkle:version`, compared with the one in
   `update.ini`), the MSI's address (in this repository's releases) and its EdDSA signature.
4. WinSparkle installs a newer version only if the MSI's signature matches the public key of the
   running copy. Someone who could change the feed or the download still cannot ship an update.
   Ony quits for the installer, which could not replace a running `ony.exe`. With connections open
   or changes unsaved the installer is not started, and WinSparkle says to try again.

The Authenticode signature is separate: it is what Windows shows as the publisher when the MSI
is opened, and what SmartScreen goes by. WinSparkle does not need it, but `--publish` does.

Windows has a feed of its own, not `appcast.xml`, because WinSparkle takes an entry that names
no system as one for Windows, and the macOS entries name none: it would offer the DMG.

Both the feed address and the public key are fixed in every copy shipped. Losing the WinSparkle
private key means installed copies can never update again; keep its backup.

## Once per computer

1. **What a build needs**: `scripts\build.ps1` reports what is missing (Visual Studio Build
   Tools, Rust, vcpkg, Git for Windows).
2. **cargo-wix and the WiX Toolset 3**, which make the MSI:

       cargo install cargo-wix
       winget install WiXToolset.WiXToolset

3. A **code signing certificate**, with its private key, in the certificate store of the user or
   the computer. One on a hardware token appears there once the maker's driver is installed.
   When there are several, set `ONY_SIGN_CERT_SHA1` to the thumbprint of the right one:

       Get-ChildItem Cert:\CurrentUser\My, Cert:\LocalMachine\My -CodeSigningCert

4. The **WinSparkle private key**, in `%USERPROFILE%\.ony\winsparkle.key` (or wherever
   `ONY_WINSPARKLE_KEY` says), never in the repository. On the first computer only, make it with
   the `winsparkle-tool.exe` from the `bin` folder of
   [WinSparkle's release](https://github.com/vslavik/winsparkle/releases):

       mkdir $env:USERPROFILE\.ony
       winsparkle-tool generate-key --file $env:USERPROFILE\.ony\winsparkle.key

   It prints the public key, which goes into `packaging/windows/winsparkle-public-key`
   (committed; it is not secret). Back the private key up into the password manager. On another
   computer, put the same file back; a new key would cut off every copy already installed. The
   file is not encrypted: whoever can read it can sign an update.
5. For `--publish`, the **GitHub CLI**, logged in to an account that can make releases here
   (`winget install GitHub.cli`, then `gh auth login`), and an **SSH key** that can push to
   Sceptive/Ony-releases.

The MSI also installs Microsoft's C runtime (`vcruntime140.dll` and `vcruntime140_1.dll`) beside
`ony.exe`, which does not start without it and which a new Windows does not have.
`scripts\package-windows.ps1` takes it from the Visual Studio Build Tools.

The MSI starts Ony when it is done, also after an update, unless it was installed silently
(`/quiet` or `/passive`).

The script downloads WinSparkle itself, at the version and checksum pinned in it, into
`target\winsparkle`.

## Each release

For a release on macOS, Linux and Windows together, follow [RELEASE_GUIDE.md](RELEASE_GUIDE.md)
instead. The steps below release this platform on its own.

1. Set the version in `Cargo.toml`, commit, push, and leave the working tree clean. **Raise the
   number itself, not only what follows the dash**: Windows Installer compares three numbers, so
   `0.1.0-dev.3` does not replace an installed `0.1.0-dev.2`, but `0.1.1-dev` does. The script
   refuses to publish a version that would not install over the last one.
2. `powershell -ExecutionPolicy Bypass -File scripts\release_windows.ps1` builds, signs and
   timestamps `ony.exe` and the MSI, signs the MSI for WinSparkle, and writes the feed with the
   new version into `target\ony-releases\appcast-windows.xml`. Try the MSI from `dist\` first.
   Without a certificate or the WinSparkle key this still makes an MSI to try out, and says what
   it lacks.
3. The same with `--publish` then puts the MSI in the release `v<version>` in Sceptive/Ony and
   pushes the feed to Sceptive/Ony-releases. Installed copies see it at their next check. Before
   building, it stops if the certificate or the key is missing, Sceptive/Ony is not public, the
   commit is not pushed, or the version was released already.

**With macOS:** when a version is for both, run `scripts/release-macos.sh --publish` first, then
this script on the same commit. The macOS script always makes the release and stops if there is
one; this one adds its MSI to a release that is there, if it was made from the same commit, and
otherwise makes it.

**If it stops after the upload:** the MSI is in the release but the feed was not pushed, so no
installed copy is offered it. Do not run the script again, which would refuse. The feed is ready
in `target\ony-releases`: commit it there if it is not, and push it.

`ONY_RELEASES_REPO` and `ONY_FEED_REPO` change the two repositories, for a trial run against
others. `ONY_TIMESTAMP_URL` changes the timestamp server.
