# Releasing Ony for Linux

Releases are made on a Linux machine, for x86_64, and built in an Ubuntu 22.04 container on it
(below). aarch64 is optional, and **untested: none of
its packages has been built yet** (see below). Each is a GitHub release of this repository, the
same one that has the macOS DMG when both are released, and it has to be public for people to
download it without logging in. Nothing is signed, and there is no update feed: Ony has no
updater on Linux, so people update by installing the newer package.

## What a release holds

For each architecture it is made for:

| File | For | Made with |
|---|---|---|
| `Ony-<version>-<arch>.AppImage` | any distribution, without installing | linuxdeploy |
| `ony_<version>_<amd64 or arm64>.deb` | Debian, Ubuntu and what is made from them | nfpm |
| `ony-<version>.<arch>.rpm` | Fedora, openSUSE | nfpm |
| `ony-<version>-<arch>.pkg.tar.zst` | Arch | nfpm |
| `Ony-<version>-<arch>.flatpak` | any distribution with Flatpak | flatpak-builder |
| `Ony-<version>-linux-<arch>.sha256` | checking a download | sha256sum |

The checksums say that a download is whole. They do not say who made it: someone who could
change the packages on the release could change the checksums too.

**The libraries.** The first four hold the same files: Ony with the libraries it was built with,
FreeRDP and OpenSSL among them, because the distributions do not agree on those (OpenSSL 3 or 4,
`libjpeg.so.8` or `.62`). glibc, X11, Wayland, ALSA, libusb, the Vulkan loader and OpenSSH's `ssh`
come from the system: the packages depend on them, and the AppImage expects a desktop to have
them. The Flatpak builds its own FreeRDP and takes the rest from its runtime
(`packaging/linux/app.ony.Ony.yml`).

So a security fix in FreeRDP or OpenSSL reaches people only with a new release of Ony. Bring the
release machine up to date before building (`sudo apt upgrade`), and raise the FreeRDP version
and checksum in the Flatpak manifest.

**The oldest system they run on** is decided by the system they are built on: the first four
need a glibc at least as new as the newest one the program or a bundled library asks for.
`scripts/package-linux.sh` prints that version and writes it into the packages. So
`scripts/release-linux.sh` builds them, for every architecture, in an Ubuntu 22.04 container
(`packaging/linux/release.Dockerfile`), whatever the machine runs. They then need glibc 2.35:
Ubuntu 22.04 and newer, Debian 12 (2.36) and newer, and the current Fedora, openSUSE Tumbleweed
and Arch. `LINUX_RELEASE_GLIBC` in [build/deps.env](../build/deps.env) holds them to it: the
release stops if something would need a newer glibc, and names what does.

Ubuntu 22.04 is the oldest Ubuntu LTS release in standard support, and the one the
[AppImage catalog](https://appimage.github.io) tests an AppImage on: one built on 24.04 (glibc
2.39) fails its test. 22.04 has no FreeRDP 3 package, so the container builds FreeRDP from
source, at the version and checksum of the Flatpak's manifest. When 22.04 leaves standard support
(April 2027), move the container to the next LTS release, together with `LINUX_RELEASE_GLIBC`.
The Flatpak is not affected: its glibc is its runtime's.

## aarch64, optional

`scripts/release-linux.sh` makes x86_64 packages unless told `--arch aarch64`. Each architecture
is a run of its own; with `--publish`, the second adds to the release the first one made, if both
are from the same commit.

**Best on an aarch64 machine**, where nothing is emulated: set it up as below and run

    scripts/release-linux.sh --arch aarch64 --publish

On an x86_64 machine the same command works under emulation (and `--arch x86_64` on an aarch64
one). Nothing is cross-compiled: the other architecture's own compiler runs, and QEMU translates
it as it goes. As of 2026-12-16 only the first two steps below have been run, for aarch64 on
x86_64; compiling Ony that way has not.

1. The kernel hands programs of the other architecture to QEMU (`binfmt_misc`). If it does not
   yet, the script installs `qemu-user-static` with apt and sudo, which stays installed.
2. An Ubuntu 22.04 image for that architecture is made from
   `packaging/linux/release.Dockerfile`, with Rust, FreeRDP 3, the libraries of `build/deps.env`
   and the packaging tools. Docker keeps it for the next release.
3. In it, `scripts/package-linux.sh` builds a clone of the commit, kept in
   `target/release-<arch>`, and makes the AppImage, `.deb`, `.rpm` and Arch package.
4. The Flatpak is built outside the container, by `scripts/package-flatpak.sh <arch>`:
   flatpak-builder runs the other architecture's SDK by itself.

Emulated compiling is many times slower than native: allow hours, twice, since the Flatpak
compiles Ony again. Leave 30 GB of disk free. `target/release-<arch>` and Docker's image make
the next release quicker; removing them only costs time.

Emulation proves that the packages can be built, not that they work: try them on
a real machine, its graphics above all. `scripts/try-linux-packages.sh aarch64` is a first check.

## Once per machine

1. **Docker** with buildx, usable by your user: the packages are built in its container, which
   has Rust, FreeRDP, linuxdeploy and nfpm, and they are tried in it too. QEMU is for an
   architecture the machine is not. On Debian and Ubuntu:

       sudo apt install docker.io docker-buildx qemu-user-static
       sudo usermod -aG docker $USER      # then log out and in; this is as good as root

   The first release makes the image, which compiles FreeRDP; Docker keeps it for the next.
2. **Flatpak**; on Debian and Ubuntu:

       sudo apt install appstream flatpak flatpak-builder

   The script adds Flathub for your user, and downloads the runtime and SDK (several GB) the
   first time.
3. Only to build and test Ony on the machine itself, outside the container: Rust from
   [rustup](https://rustup.rs), then `scripts/install-deps.sh`; and for
   `scripts/package-linux.sh` on its own, **linuxdeploy** and **nfpm** from their GitHub releases
   ([linuxdeploy](https://github.com/linuxdeploy/linuxdeploy/releases),
   [nfpm](https://github.com/goreleaser/nfpm/releases)), on `PATH` or named by `LINUXDEPLOY`
   and `NFPM`, at the versions in `packaging/linux/release.Dockerfile`. Packages made that way
   need this machine's glibc.
4. To publish, the [GitHub CLI](https://cli.github.com) (`gh`), logged in with `gh auth login` as
   someone who can write to Sceptive/Ony.

## Each release

For a release on macOS, Linux and Windows together, follow [RELEASE_GUIDE.md](RELEASE_GUIDE.md)
instead. The steps below release this platform on its own.

1. Set the version in `Cargo.toml`, commit, push, and leave the working tree clean.
2. Run the tests: `scripts/build.sh --test`, or `--test-servers` to include the databases, SFTP
   and VNC servers in Docker. The release script does not run them.
3. If this version is also released for macOS, publish that one first
   ([MACOS_RELEASE.md](MACOS_RELEASE.md)), from the same commit: `release-macos.sh` stops when
   the release is already there, while the Linux script adds to it.
4. `scripts/release-linux.sh` builds and packages for x86_64, and leaves everything in `dist/` with the
   checksums. Try the packages first (below).
5. `scripts/release-linux.sh --publish` does the same, then uploads the files to the release
   `v<version>` in Sceptive/Ony, or creates it, tagged on the commit they were built from.
   Before building, it stops if:
   - Sceptive/Ony is not public;
   - the commit is not pushed;
   - the release `v<version>` was made from another commit, or already has one of these files;
   - the tag is there without a release.

It also stops when a packaging tool or a package is missing, so a release never quietly lacks
one. `--publish` packages again: what it uploads is a fresh build of the same commit, not the
files you tried. The second time is quicker, except for the Flatpak.

`ONY_RELEASES_REPO` changes the repository, for a trial run against another. Run it from a clone
whose `origin` is that repository, because the tag is looked up there.

## Trying the packages

`scripts/try-linux-packages.sh` installs each of them in a clean container of the distributions
it is for, checks that every library is found, and starts Ony on a virtual screen. It needs
Docker. It does not try the Flatpak, nor a real desktop, card or connection, so after it:

    sudo apt install ./dist/ony_<version>_amd64.deb            # Debian, Ubuntu
    sudo dnf install ./dist/ony-<version>.x86_64.rpm           # Fedora
    sudo zypper install --allow-unsigned-rpm ./dist/ony-<version>.x86_64.rpm   # openSUSE
    sudo pacman -U dist/ony-<version>-x86_64.pkg.tar.zst       # Arch
    flatpak install --user dist/Ony-<version>-x86_64.flatpak
    chmod +x dist/Ony-<version>-x86_64.AppImage && dist/Ony-<version>-x86_64.AppImage

On each, start Ony from the desktop's menu, open a file, connect over SSH, and connect over RDP
to a Windows computer that is not in a domain: that sign-in uses NTLM, which needs the bundled
OpenSSL's `legacy` module to be found.

## If publishing stops halfway

The release is created before the files are uploaded, so a failed upload leaves a release with
some of them, and the script then stops because they are there. Delete the uploaded Linux files
from the release (`gh release delete-asset v<version> <file> --repo Sceptive/Ony`) and run
`--publish` again from the same commit. Do not delete the release itself if it has the DMG.
