# Linux support: what works, what is missing, and the plan

Checked on 2026-12-10 against `main` at 4a121b2, on Arch Linux (x86_64, kernel 7.2.3, a
Wayland session with an NVIDIA card), with the 1.100.1 toolchain `rust-toolchain.toml` pins.
The plan is [ONY_DEVPLAN.md](ONY_DEVPLAN.md); this file is only about Linux and is meant to be
folded into it, or into the phase sign-offs, as the work is scheduled.

## How it was checked

- Every `target_os`, `cfg(unix)` and `cfg(windows)` in the tree, with what each arm does off
  macOS; `build/deps.env`, `scripts/*`, `packaging/linux/*`, `.github/workflows/ci.yml`. The
  pinned interface stack was read from the published crates as well: `gpui-kit` 0.13.0 turns
  on `x11` by default and asks `gpui-pre-platform` for `wayland`, so both Linux backends are
  compiled in, and the renderer is `gpui-pre-wgpu` (Vulkan on Linux).
- **`scripts/build.sh --debug --test` passes**, after the one fix in 1.6 below: the whole
  workspace builds, `ony`, `ony-askpass` and `onyprobe` land in
  `dist/x86_64-unknown-linux-gnu/`, `cargo fmt --check` and `clippy -D warnings` are clean,
  and **161 tests pass**, the 27 GPUI view tests and the `sshd` integration tests among them.
  Nothing is skipped off macOS but the suites that are macOS-only by construction (the
  WKWebView test's own main, and the RDP session tests against the FreeRDP test server).
- **The app starts**, in that session and again with `WAYLAND_DISPLAY` unset so GPUI takes the
  X11 path: both stay up with nothing on stderr and write their profile. That is a smoke test,
  not a check of what the window shows.

**What is still unchecked.** Everything a person would do with the running app — opening a
file, SSH with a password and with a key, SFTP, the terminal, the editor, settings,
Quick Connect — because the OculiX suite does not run on Linux (3.3) and this was one machine,
one distribution, one card, and XWayland rather than a real X11 session. The x86_64
packages have since been built and started (3.4).

## What already works

- **The core crates.** `ony-core`, `ony-i18n`, `onyprobe` and `ony-term` (the terminal runs on
  `alacritty_terminal`'s own tty layer) have nothing per-OS in them.
- **`ony-platform`.** XDG configuration and data folders, private file modes, backups; the
  secret store through Secret Service (`keyring` with `async-secret-service`); the interface
  font size from GNOME's `gsettings` or KDE's `kdeglobals`.
- **`ony-ssh`.** The askpass broker is a Unix socket under `XDG_RUNTIME_DIR`, which is the same
  code macOS uses, and `ssh` and `ssh-keygen` are looked for in
  `/usr/bin`, `/bin`, `/usr/local/bin`, then `PATH`. Its `sshd` integration tests are
  OS-neutral (`openssh-server` is in `build/deps.env`).
- **The app.** `gpui-kit` brings both Linux backends; shortcuts fall back to Ctrl+Shift where
  macOS uses Cmd; the starting external tools are `ping -c 5`, `traceroute` and `xdg-open`;
  `NativeView` is compiled on every platform and only fails at runtime off macOS, so the web
  view's stub is no obstacle to compiling the app.
- **RDP sessions**, since 2026-12-10: see the fixed note under gap 2 below.
- **Degrading, not crashing.** An HTTP/HTTPS tab says "Web pages cannot be shown in this
  version" (`Ony.Web.Unavailable`); nothing crashes where a feature is missing.
- **Packaging is written:** AppImage (linuxdeploy), `.deb`, `.rpm` and Arch package (nfpm) and
  Flatpak (`packaging/linux/app.ony.Ony.yml`), all through `scripts/package-linux.sh`, and
  released, unsigned, with `scripts/release-linux.sh`. All but the Flatpak carry FreeRDP and
  OpenSSL with them: in December 2026 Fedora 45 and Arch have OpenSSL 4 where Debian 13 and
  Ubuntu have 3, so no one build fits every distribution's own. The Flatpak builds FreeRDP
  itself. Since 2026-12-16 the x86_64 ones are built, and each installs and starts: the first
  four in clean containers of Debian 13, Ubuntu 24.04 and 26.04, Fedora, openSUSE Tumbleweed
  and Arch (`scripts/try-linux-packages.sh`), the Flatpak on Ubuntu 24.04. Not yet tried: a real
  desktop and card, connections from an installed package, and aarch64.
- **No updater, on purpose:** updates come from the package manager, AppImageUpdate or
  Flatpak (`ony-update` is a stub off macOS and Windows).

## What is missing

### 1. Build environment and CI

| # | Gap | Where |
|---|---|---|
| 1.1 | `install-deps.sh` knows only `apt` and `dnf`. On Arch (and openSUSE, Alpine) it prints the apt list and gives up, so `--check` neither checks nor installs. | `scripts/install-deps.sh`, `build/deps.env` |
| 1.2 | The Linux list has the Vulkan *loader* (`libvulkan1`) but no driver. GPUI renders through wgpu on Vulkan, so a machine needs an ICD (`mesa-vulkan-drivers`, or `vulkan-radeon`/`vulkan-intel`/`vulkan-nouveau` on Arch, `mesa-vulkan-drivers` with lavapipe for headless). | `build/deps.env` |
| 1.3 | The list mixes what is needed now with what is needed later: WebKitGTK 4.1, GTK 3 and libsoup 3 are there for wry, and wry is not a dependency of any crate yet (it is not in `Cargo.lock`). `build.sh` then prints "(not needed by what is built so far)" over the whole set, which is wrong now that the app needs libxkbcommon and friends: without them the build fails. | `build/deps.env`, `scripts/build.sh` |
| 1.4 | CI runs `install-deps.sh` only on macOS; the `ubuntu-latest` and `windows-latest` jobs go straight to `build.sh --test` with whatever the runner image happens to carry. | `.github/workflows/ci.yml` |
| 1.5 | Nothing says what Linux needs at *run* time, as against build time: an XDG desktop portal (GPUI asks the portal's file chooser through `ashpd` — checked in `gpui-pre-linux` 0.3.16 — so with no portal backend installed the request fails and no "Open…" or "Save as…" dialog appears), a Vulkan driver, and `xdg-open` for the "Open in browser" tool. | `build/deps.env`, `README.md`, the package dependencies |
| 1.6 | `RdpView::shown` is `#[cfg(test)]`, and its only caller is the macOS-only RDP suite, so off macOS it is dead code — and `clippy -D warnings` makes that an error. `scripts/build.sh --test` therefore failed on Linux, which is what the `ubuntu-latest` job runs. | `crates/ony-app/src/rdp_view.rs:337` |

**Fixed on 2026-12-10** (one change set, `ci/linux-prerequisites`):

- `build/deps.env` now has three Linux groups — what the build links (`LINUX_*_PACKAGES`),
  what the web view will link (`LINUX_*_LATER_PACKAGES`), and what a built Ony needs at run
  time, in a comment because no package name fits every machine — with `pacman` and `zypper`
  lists beside `apt` and `dnf` (the Arch names were checked against `pacman -Si`; openSUSE's
  are written from its conventions and still untried).
- `scripts/install-deps.sh` picks the manager from `apt-get`, `dnf`, `pacman` or `zypper` and
  then shares one loop, reports the web view's packages without installing them, and looks for
  a Vulkan ICD (`/usr/share/vulkan/icd.d/*.json`) and a desktop portal
  (`org.freedesktop.portal.Desktop.service`), neither of them fatal. An unknown package
  manager is still only a note: the libraries may be there under names it cannot check.
- `scripts/build.sh` stops when `install-deps.sh --check` reports something missing, instead
  of printing "(not needed by what is built so far)"; `ONY_SKIP_DEPS_CHECK=1` builds anyway.
- CI runs `install-deps.sh` on macOS **and** Linux (`if: runner.os != 'Windows'`); Windows'
  prerequisites are in the runner image and `build.sh` checks them.
- The README's prerequisites paragraph says all of this, including the two run-time needs, and
  points here.
- `RdpView::shown` is gated to where its caller is, the way `ony-platform`'s own test
  modules are, so clippy is clean off macOS (1.6). With RDP built on Linux (gap 2 below)
  that is now `#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]`.

### 2. Features that were macOS-only in the code

| # | Gap | Where |
|---|---|---|
| 2.1 | **The HTTP/HTTPS tab.** `ony-web` has a WKWebView backend and, everywhere else, an uninhabited stub whose `new` returns `None`. Nothing of the Linux path exists: no wry dependency, no WebKitGTK TLS hook, no GTK main-loop pump beside GPUI's, and `NativeView::new` fails off macOS, so a child view cannot be composited in the tab as it is on macOS. | `crates/ony-web/src/other.rs`, `crates/ony-app/src/web_view.rs` |
| 2.2 | ~~**RDP.** `ony-engines-sys`' build script returns early off macOS…~~ **Done, 2026-12-10** — see "Fixed" below. | |
| 2.3 | Of the three `ony-platform` modules that are no-ops off macOS, `key_events` is **done** for RDP's purposes (the view takes GPUI's keys directly instead, see below). **Still missing:** `clipboard` (text and pictures between the session and the desktop) and `cursor` (the remote's own pointer; GPUI has no API for a pointer made from a picture, so this needs an addition to GPUI). | `crates/ony-platform/src/{clipboard,cursor}.rs` |
| 2.4 | `ony_rdp::trust::system_trusts` still returns `false` off macOS, so a server certificate the system already trusts is asked about once per host. The answer is then remembered by fingerprint, so it is one prompt, not a prompt every time. Implementing it means reading the system CA store (`rustls-native-certs` and a verifier, or OpenSSL), which is a new dependency and so a `deps/…` change of its own. | `crates/ony-rdp/src/trust.rs` |

**Fixed on 2026-12-10** (`feat/linux-rdp`): **RDP sessions work on Linux.**

- `ony-engines-sys` builds `RDPCore.c` against the distribution's FreeRDP 3 (3.31.1 here).
  The five Darwin-only things in it are `#ifdef __APPLE__` seams, each marked `Ony:`: the
  `CoreFoundation` and `dispatch` includes, `st_atimespec`/`st_mtimespec`, and
  `clock_gettime_nsec_np` and `pthread_cond_timedwait_relative_np`, the last two behind two
  small helpers; the diagnostic log's compressor runs on a detached pthread where there is no
  libdispatch. `c/test/RDPProbe.c` and `c/test/RDPTestServer.c` needed two more
  (`SO_NOSIGPIPE`, `sin_len`), so the tests' own RDP server builds here too.
- **Sound plays.** `RDPSound.c`'s AudioQueue backend exists only because FreeRDP's macOS
  backend cannot be loaded under the Hardened Runtime. There is nothing to work around here,
  so the new `RDPSoundNone.c` registers no provider and `rdpcore_set_sound` adds the rdpsnd
  channel without a subsystem, which leaves the choice to FreeRDP: the test log shows it
  loading its PulseAudio backend.
- **The keyboard** was the one part that had to be written rather than ported. `RdpView` read
  AppKit's last `NSEvent` for the key code; GPUI carries none (`Keystroke` is
  `{modifiers, key, key_char}` in gpui-pre 0.3.16, so the plan's risk 3 is still open). So
  `ony_rdp::keys` has a `NamedKey` path beside `MacKey`, by the same rules: the specials and
  the navigation block by position, Ctrl and Alt accelerators by position, and plain typing as
  the characters the layout made. **The limit:** a name's position is the one it has on a US
  keyboard, so on another Latin layout a shortcut reaches the server as the key of the same
  character rather than of the same place (Ctrl+A typed on AZERTY arrives as Ctrl+A, not
  Ctrl+Q). Typing is exact on every layout. Alt is always Alt off macOS, Super is left to the
  window manager, and no keyboard layout is announced to the server, because announcing one
  without real key positions would make it read those characters as other keys.
- **Checked, not assumed:** `crates/ony-rdp/tests/session.rs` — 17 real sessions against
  `RDPTestServer` over TLS on loopback: the session coming up at the size asked for, a
  refused certificate, a frame reaching the slot, mouse and keys arriving as Windows reads
  them, the desktop resized by the server, a dropped connection coming back, pointer shapes,
  signing out. And `ui_tests::rdp::an_rdp_tab_shows_the_desktop_at_its_size_and_clicks_land_where_they_point`,
  a session inside a GPUI window. Three unit tests cover `named_key`.
- The engine's diagnostic log goes to the data folder's `logs` here, not `~/Library/Logs`;
  `scripts/build.sh` now refuses a `dist/` binary that links the test server on Linux as well
  as macOS (`ldd` beside `otool`); `build/deps.env` lists FreeRDP and OpenSSL for all four
  package managers; the desktop entry and the metainfo say RDP.
- **Left for later, and why:** clipboard sharing and the remote pointer (2.3), the system's
  trust store (2.4). The Flatpak's runtime has no FreeRDP, so its manifest builds one
  (2026-12-16).

Note, so that nobody fixes more than this: the terminal, the editor and the tree use GPUI's
own clipboard (`cx.write_to_clipboard`), so copy and paste work on Linux today. `clipboard.rs`
is only the RDP session's path, and what it needs that GPUI has not got is a change counter —
something that says the desktop's clipboard has changed without reading it on every poll.

### 3. Linux-specific risks and polish

| # | Gap | Where |
|---|---|---|
| 3.1 | **The secret store is on by default off macOS** (`DEFAULT_ENABLED`), and the first read happens while the file is opened at start-up (`startup::open`). On a desktop with no Secret Service — a minimal Wayland session without gnome-keyring, say — that call fails, or waits on a D-Bus timeout before the window appears. The error is printed to stderr, or shown only when "Remember" is ticked. The machine this was checked on runs gnome-keyring, so the start-up path without a store was not exercised. | `crates/ony-platform/src/secrets.rs`, `crates/ony-app/src/startup.rs` |
| 3.2 | **No screenshots on Linux.** `Window::render_to_image` has no Linux implementation in `gpui-pre` (the platform default bails with "not implemented for this platform"), so the `screenshot` feature, which the documentation images and the GUI suite's reference pictures come from, works on macOS only. | `gpui-pre-linux` 0.3.16 |
| 3.3 | **The GUI suite is macOS-only**, although AGENTS.md says it runs on macOS, Linux X11 and Windows: `gui-tests.sh` exits on anything but Darwin, `OnyLibrary.py` reads its pictures from `tests/gui/images/macos` and defaults its shortcuts to Cmd. | `scripts/gui-tests.sh`, `tests/gui/OnyLibrary.py` |
| 3.4 | ~~**The packages have never been built or installed.**~~ **Built and started for x86_64, 2026-12-16** ([LINUX_RELEASE.md](LINUX_RELEASE.md)); aarch64 has not been. Runtime 26.08 has `ssh`. Still open: in the Flatpak, the SFTP file manager sees none of the person's folders there until the sandbox is opened to them. ~~The desktop file claims `MimeType=application/xml`, which is every XML file on the machine.~~ **Fixed 2026-12-12:** `packaging/linux/app.ony.Ony.mime.xml` declares `application/vnd.ony.connections+yaml` for `*.ony`, and the desktop file claims that instead. Installed by the packaging script, the Flatpak manifest and the `.deb`. | `scripts/package-linux.sh`, `packaging/linux/*` |
| 3.5 | The app's own 110 `Ony.*` strings exist in English only, and every non-macOS label is in that set ("Ctrl+Shift+W closes the tab", "the system's secret store"), so a Romanian or Turkish interface on Linux falls back to English exactly where the platform differs. | `resources/*.lproj` |

## The plan

Branch names follow AGENTS.md, one change per pull request.

1. ~~**`ci/linux-prerequisites`**~~ — **done**, 2026-12-10: see "Fixed" under gap 1 above.
   It covers 1.1 to 1.5.
2. **`test/linux-first-run`** — half the work is done: `scripts/build.sh --debug --test`
   passes on Arch with the pinned toolchain, and the app starts on Wayland and on X11. What is
   left, half a day each: the hand checks of Phase 1's sign-off list on Linux (open a file,
   SSH with a password and with a key, SFTP, the terminal, the editor, settings, Quick
   Connect), a release build, a second distribution (Debian or Fedora, where the package names
   differ and the CI runner lives), and a real X11 session rather than XWayland. Write the
   result into `docs/PHASE1_SIGNOFF.md`, which leaves Linux out today.
3. **`fix/linux-secret-store`** — one to two days. Probe Secret Service once, off the
   interface's thread and with a short timeout; when it is not there, leave the store off,
   say which package provides it (gnome-keyring, kwallet), and ask for the master password as
   usual. Fixes 3.1.
4. **`test/linux-gui-suite`** — two to three days. Per-OS picture folders in `tests/gui`, the
   shortcut modifier from the platform, the Darwin gate out of `gui-tests.sh`, and the
   reference pictures cut from a real X11 screenshot while `render_to_image` has no Linux
   implementation (offering one to `gpui-pre` is the better fix, 3.2). Fixes 3.3.
5. **`feat/linux-packages`** — two to three days. Build and install all three packages on a
   clean Linux machine: `.deb` (add `xdg-desktop-portal` and a Vulkan driver to the
   dependencies, `ssh` where it is needed), AppImage (check what it carries with
   `ldd` on a bare machine), Flatpak (check `ssh` in the runtime and add
   modules for what is missing). Narrow the desktop file's MIME type. Fixes 3.4.
6. **`feat/linux-web-view`** — Phase 3 leftover, one to two weeks. wry with WebKitGTK behind
   `ony-web`, `load-failed-with-tls-errors` plus
   `webkit_web_context_allow_tls_certificate_for_host` against the existing fingerprint
   store, a GTK main-loop pump from a GPUI timer, and the child window positioned on every
   layout change — or, where GPUI cannot composite it (Wayland, and `NativeView` off macOS), a
   separate window, as devplan risk 2 allows. Fixes 2.1; `ony-web`'s tests get a Linux arm.
7. ~~**`feat/linux-rdp`**~~ — **done**, 2026-12-10, except the three pieces named above:
   the clipboard and the remote pointer (2.3, the pointer needs an addition to GPUI), the
   system trust store (2.4, a `deps/…` change for the CA-store crate), and a FreeRDP module
   for the Flatpak. A session, its keyboard, mouse, sound, resizing and certificates all work
   and are covered by tests that run here.
8. **`docs/linux-strings`** — small, any time. Translate the `Ony.*` keys, or at least the
   platform ones, into the other six languages. Fixes 3.5.

Items 1 to 5 make Linux a platform someone can use for SSH, SFTP and now RDP, and are
worth doing before 6, the web view, which is Phase 3's remaining work.
