# Ony

A remote connection manager for macOS, Linux and Windows that opens mRemoteNG's
`confCons.xml` as it is: SSH (with key login), SFTP, RDP, then HTTP/HTTPS and VNC.
Connections are kept in a file you can read, hand-edit and review in a diff.
Ony is the cross-platform rewrite of [mRemoteNXT](https://github.com/cremenescu/mRemoteNXT),
in Rust: a [GPUI](https://www.gpui.rs) interface, Alacritty's terminal engine
(`alacritty_terminal`), and the system's own web view for HTTP/HTTPS (WKWebView on macOS,
composited by GPUI as a native view).

The development plan is [docs/ONY_DEVPLAN.md](docs/ONY_DEVPLAN.md).

## Status

Phase 1 (foundation and SSH) has started. Done so far:

- **`ony-core`**: reads mRemoteNG's `confCons.xml`, schemas 2.5 to 2.9, and reads and writes
  Ony's own `.ony` ([docs/ONY_FORMAT.md](docs/ONY_FORMAT.md)). It also handles mRemoteNG's
  encryption (AES-GCM with PBKDF2-SHA1, and reading the AES-CBC scheme of 1.75 and older),
  ChaCha20-Poly1305 as an alternative for a `.ony`, Argon2id keys and a tamper signature for a
  `.ony`, and Ony's master-password rules.
- **`onyprobe`**: reads a file in either format and says what Ony makes of it.
- **`ony-sftp`**: the SFTP protocol over the system's `ssh`, and copying, moving and deleting
  between this computer and servers, also from one server to another.
- **`ony-ssh`**: the ssh command for a connection, through its jump hosts;
  SSH key and agent login (`OnySSHAuth`, `OnySSHIdentityFile`, inheritable); and the askpass
  broker, which answers ssh's password and passphrase prompts from the app instead of reading
  the terminal (macOS and Linux; Windows still to come). Its tests run real `sshd` servers.

- **`ony-term`** and **`ony`** (the app):
  - one window per connection file, with the tree, tabs in panels, the connection editor, settings, quick connect and the master-password dialogs; the main window opens where it was last, when that place is still on a screen;
  - filled, one-colour icons for devices, protocols and folders (Material Design Icons) in the theme's text colour, or a colour of each connection's own (`OnyIconColor`, `#RRGGBB`, inheritable), picked from palettes, typed as hex or set with sliders;
  - the terminal runs on Alacritty's engine, with selection, mouse reporting, themes and IME;
  - the interface is in mRemoteNXT's seven languages.
  - SFTP tabs: a file manager with two panes, each this computer or any SSH connection of the file, worked from the keyboard (F5 copies, F6 moves) or by dragging.

  - VNC tabs: LibVNCClient through mRemoteNXT's engine, with VNC, Apple and UltraVNC Windows sign-ins, VeNCrypt with TLS, scaling, view only and the clipboard's text.

## Master passwords

mRemoteNG uses the built-in password `mR3m` when a file has no master password of its own, so
anyone with the file can read every stored password. Ony reads those files but never writes one:

- a new file gets a random 24-character master password, shown once;
- a file sealed with `mR3m` opens **read-only** until you protect it with a new password, which
  re-encrypts every stored secret;
- `mR3m` is refused as a new password.

A file Ony protects still opens in mRemoteNG and mRemoteNXT: they ask for the password.

## Security

What Ony does beyond the master password is planned in
[docs/ONY_SEC_PLAN.md](docs/ONY_SEC_PLAN.md), and set in **Settings › Security**:

- new `.ony` files derive their keys with **Argon2id**, and every save is **signed**, so a file
  changed outside Ony opens read-only until it is accepted;
- an open file **locks** after a time without input, when the screen locks, or with File › Lock,
  and can be **unlocked with Touch ID** when its password is kept in the Keychain;
- a copied password is marked as concealed and **cleared from the clipboard** after 30 seconds;
- ssh asks before trusting a machine's **first host key** and explains a changed one; a trusted
  PostgreSQL certificate is **pinned** to the first one seen;
- windows are **kept out of screen capture** while a password may be on screen.

## The connection file

Ony's own format is `.ony`: the same connections as `confCons.xml`, written as YAML, so the
file can be read, hand-edited and reviewed in a diff. It is specified in
[docs/ONY_FORMAT.md](docs/ONY_FORMAT.md).

`ony file.ony` opens that file, and so does `ony confCons.xml` -- which format a file is in
is decided by what is in it, not by its name. **Opening a `confCons.xml` converts it** to
`<stem>.ony` beside it and works in that from then on; the XML is never written to, so
mRemoteNG keeps working on its own file. A file under mRemoteNG's built-in password opens
read-only and nothing is written at all until you protect it.

Started without a path, Ony opens `connections.ony` in its configuration folder, failing that
an existing `confCons.xml` in the same folder, and otherwise creates `connections.ony`, empty
and with a new random master password:

| OS | Folder |
|---|---|
| macOS | `~/Library/Application Support/Ony` |
| Windows | `%APPDATA%\Ony` |
| Linux and others | `$XDG_CONFIG_HOME/ony`, or `~/.config/ony` |

The folder is private to you (0700) and so is the file (0600). The master password goes into
the system's secret store (Keychain, Credential Manager or Secret Service), under the file's
path, so Ony opens the file without asking; `ONY_PASSWORD` overrides it. `ONY_TEST_PROFILE=<folder>`
moves everything, secrets included, into that folder, for tests.

## Build and test

Builds run on the machine they are for, with `scripts/build.sh` (macOS, Linux, or Windows
under Git Bash/MSYS2). It builds for the host and puts the binaries and a `BUILDINFO` file in
`dist/<target>/`:

```bash
scripts/build.sh                 # release build
scripts/build.sh --test          # plus format check, clippy and all tests
scripts/build.sh --debug         # debug build
scripts/build.sh --package       # plus the packages for this OS, in dist/
scripts/build.sh --help          # all options
```

On Windows, `scripts\build.ps1` runs the same `build.sh` from PowerShell or cmd, with the same
options, in Git for Windows' bash (or MSYS2's, never WSL's):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 --debug --test
```

The package scripts read their signing and update settings from the environment. The settings are listed at the top of each script:

- `scripts/package-macos.sh`: .app and DMG; Developer ID signing, notarization, Sparkle;
- `scripts/package-windows.ps1`: MSI through cargo-wix; Authenticode, WinSparkle;
- `scripts/package-linux.sh`: .deb, AppImage and Flatpak.

Without signing settings the macOS app is signed ad hoc and runs only on the Mac that built it.

Each package script can be run on its own: it first checks that `dist/` holds a release build of the code as it is now, and builds one when it does not (`scripts/ensure-build.sh`). `scripts/build.sh` records a fingerprint of the sources the build was made from (`crates/`, `resources/`, `Cargo.toml`, `Cargo.lock`, the toolchain) in `dist/<target>/BUILDINFO`, and the check compares it with the tree.

The app icons for all three (`.icns`, `.ico` and the Linux PNGs) are made from `packaging/icon/source.jpg` by `scripts/make-icons.sh`; see `packaging/icon/README.md`.

Versions are pinned: Rust in `rust-toolchain.toml` (1.100.1, the release Zed builds GPUI with), and the libraries in the root
`Cargo.toml` and `Cargo.lock`:

| Library | Version | For |
|---|---|---|
| `gpui-kit` | 0.13.0 | the interface: GPUI (Zed's UI framework, as `gpui-pre` 0.3.16) and gpui-component's tree, tabs, forms and dialogs |
| `alacritty_terminal` | 0.26.0 | the terminal engine |
| `objc2-web-kit` | 0.3 | the HTTP/HTTPS tab on macOS: WKWebView |

The system prerequisites are in [build/deps.env](build/deps.env): full Xcode with its Metal
toolchain on macOS; MSVC and the WebView2 Runtime on Windows; on Linux what GPUI links
(xkbcommon, Wayland, X11/xcb, the Vulkan loader, fontconfig, freetype), with the WebKitGTK
packages listed separately for the HTTP/HTTPS tab that is still to come.
`scripts/install-deps.sh --check` reports what is missing, and `scripts/build.sh
--install-deps` installs the Linux packages (apt, dnf, pacman or zypper, with sudo). A
missing prerequisite stops the build; `ONY_SKIP_DEPS_CHECK=1` builds anyway.

To run Ony on Linux, two things the package lists cannot name for every machine: a Vulkan
driver for the card (GPUI draws through Vulkan) and an XDG desktop portal with a backend for
the desktop (the Open and Save dialogs are the portal's file chooser). `install-deps.sh`
says whether it finds them.

What works on Linux and what is still missing is in
[docs/LINUX_SUPPORT.md](docs/LINUX_SUPPORT.md).

The fuzz test (`tests/mutation.rs`) uses a fixed seed. `ONY_FUZZ_SEED=random` tries a new
one and `ONY_FUZZ_ROUNDS` sets the number of inputs; a failure prints the seed and the input.

### Compatibility with mRemoteNXT

Ony reads mRemoteNG and mRemoteNXT `confCons.xml` files; `ony-core`'s tests check that
against the files in `tests/fixtures`. Nothing compares Ony with mRemoteNXT itself any more.

Ony does not write `confCons.xml` at all. It converts one to `.ony` on open and leaves the
original untouched, so mRemoteNG and mRemoteNXT go on opening their own file; the two can
share a folder, backups included.

## Licence

GPL-2.0-or-later; see [LICENSE](LICENSE) and [NOTICE](NOTICE).

The interface and the terminal use IBM Plex Mono, built in and under the SIL Open Font License
1.1: see [crates/ony-app/fonts](crates/ony-app/fonts/README.md). The theme is Tokyo Night, dark
or light as the system is, with colours from enkia's Tokyo Night (MIT).
