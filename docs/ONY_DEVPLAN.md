# Ony: a Rust + GPUI rewrite of mRemoteNXT for macOS, Linux and Windows

## Context

mRemoteNXT is a macOS-only Swift client for SSH, RDP, VNC, Telnet, SFTP and HTTP that reads and writes mRemoteNG's `confCons.xml`. **Ony** is its rewrite:

- **Platforms:** macOS, Linux (X11 and Wayland) and Windows.
- **Stack:** all Rust. The interface is **GPUI** (Zed's UI framework) with **gpui-component** for the widgets.
- **Terminal:** **alacritty_terminal** (Alacritty's terminal engine), drawn by a GPUI element of Ony's own.
- **HTTP/HTTPS:** the system's own web view in the GPUI window. On macOS (done) WKWebView, driven directly through objc2 and composited by GPUI's `NativeView`; on Windows (done) WebView2, driven directly through webview2-com as a child window; wry remains the plan for WebKitGTK.
- **New SSH key login.**
- **No built-in default password.**
- **OculiX GUI tests from the start.**

Ony is built one protocol at a time, and each phase ends with a release on all three operating systems.

Decisions taken with the user:

- **Rewrite strategy:** full rewrite. mRemoteNXT is frozen once Ony reaches parity, and it stays the reference implementation for the file-format tests.
- **Stack:**
  - **gpui-kit 0.13.0** for the interface. It bundles gpui-component 0.13.0 and GPUI as `gpui-pre` 0.3.16, a snapshot of Zed's GPUI at commit `344bcda06a42`.
    - The snapshot was checked against Zed's source: it differs only by two marked build fixes.
    - It is published by gpui-component's maintainer, not by Zed. The crates.io `gpui` 0.2.x release is older than what gpui-component builds on.
  - **alacritty_terminal 0.26.0** for the terminal, **wry 0.58.2** for web pages. All are pinned exactly in the workspace `Cargo.toml`.
  - **Rust 1.100.1**, because this GPUI needs Rust 1.100. Zed builds that commit with 1.100.0.
  - GPUI was first rejected because it can't embed a web view. That is solved: GPUI's `Window` implements `raw-window-handle`'s `HasWindowHandle` (checked in gpui-pre 0.3.16), which is what wry's `build_as_child` needs.
  - Qt was dropped:
    - its open-source LTS line stopped getting fixes (6.8.3 was the last open-source 6.8 release);
    - the installer could not read Qt 6.12's Windows packages;
    - Qt WebEngine would have meant shipping, and patching, a copy of Chromium.
  - Ghostty's libghostty-vt was dropped along with Qt, and with it the Zig toolchain.
  - **SSH through the system OpenSSH.**
  - **RDP through FreeRDP** (FFI).
- **1Password is dropped.** Its `ExternalCredentialProvider` and `UserViaAPI` attributes are only passed through unchanged.
- **The built-in password `mR3m` is never used for files Ony writes.** Ony generates a random master password. When it opens an `mR3m` file, it asks whether to protect the file now. If the user says no, the file opens read-only.
- **OculiX GUI suites are run locally** on all three operating systems before each phase is signed off. They do not run in CI.
- **Builds are native:** `scripts/build.sh` builds on the machine it runs on, for that machine. No containers, VMs or cross-builds, except in a Linux release: `scripts/release-linux.sh` can build the architecture its machine is not in a container under QEMU (2026-12-16).
- **Naming:** `ony-*` crates, `onyprobe`, `ONY_*` environment variables and `Ony*` attributes, replacing `mrng`/`MRNG`/`NXT`. The one exception is the existing `NXTJumpConnectionId`, which is already in users' files: Ony still reads and writes it unchanged.

## Status (2026-12-14)

Done in Phase 1, with tests:

- **`ony-core`:** both file formats, the encryption, the tree and inheritance, and the master-password rules.
- **`onyprobe`.**
- **`ony-sftp` and the file manager** (2026-12-15, [ONY_NFM_FEATURE_PLAN.md](ONY_NFM_FEATURE_PLAN.md)): "Transfer files (SFTP)" opens two panes, each this computer or any SSH connection of the file, in place of the `sftp` command line. Copying, moving and deleting, also from server to server through this computer, with resume and questions about what is in the way. Tested on Windows; Linux and macOS still to be built and tested. Its OculiX suite is written, not yet run.
- **`ony-ssh`:** the ssh command, key and agent login, jump hosts, and the askpass broker on Unix. Telnet was dropped on 2026-12-10: the protocol is cleartext, every OS has stopped shipping a client, and a connection that has it keeps its attribute and opens as `Unsupported`.
- **`ony-term`:** alacritty_terminal in a pseudo-terminal, xterm key encoding, bracketed paste and screen snapshots, with tests that run real programs.
- **`ony-app`**, the window and its interface:
  - one window per file, with New, Open and Close, the window title, and a question before closing or quitting with unsaved changes;
  - windows and sessions restored at start;
  - master-password dialogs: unlock, the protect question for mR3m files (otherwise read-only), and change, with the new password shown once;
  - tree: drag and drop, multi-select, Move to and Copy to, and the Delete key. The tree has no search box of its own: Tab Tab's switcher (below) searches the file's connections;
  - editor: icon picker, external-tool picker, and Generate key… / Copy public key (`ssh-keygen` in a pseudo-terminal, so the passphrase never appears on a command line);
  - tabs grouped by panel;
  - the settings window, with mRemoteNXT's preference keys;
  - menus.
- **`ony-i18n`:** mRemoteNXT's seven languages, with English as the fallback.
- **Interface theme:** one fixed theme, Tokyo Night, with Tokyo Night Light when the system is light (`resources/theme/tokyo-night.json`, colours from enkia's Tokyo Night, MIT), set in IBM Plex Mono. Nothing to choose in Settings. The terminal's "Implicit" theme takes its background, text, cursor and ANSI colours from it. Escape in a dialog is its Discard or Cancel.
- **Terminal:** mouse selection (word and line), copy-on-select, mouse reporting (SGR and the original encoding), IME marked text, the six themes, font size, external tools (`ONY_PASSWORD`), and remembered key passphrases.
- **Packaging** (`scripts/build.sh --package`):
  - macOS: .app and DMG, signed with `ONY_SIGN_IDENTITY` and notarized with `ONY_NOTARY_PROFILE`, with Sparkle through `ony-update` when a feed is given. Done 2026-12-14: Developer ID (team GBWF586RFG), notarized and stapled, Gatekeeper accepts both the DMG and the app, bundle ID `com.sceptive.ony`. Releases go to `Sceptive/Ony` (public since 2026-12-16; before, to `Sceptive/Ony-releases`), and the Sparkle feed stays in `Sceptive/Ony-releases`, whose GitHub Pages serve it, through `scripts/release-macos.sh` ([MACOS_RELEASE.md](MACOS_RELEASE.md)).
  - Windows: MSI (cargo-wix, signtool, WinSparkle) and Linux: AppImage, .deb, .rpm, Arch package, Flatpak (`scripts/release-linux.sh` publishes them, unsigned: [LINUX_RELEASE.md](LINUX_RELEASE.md)); built and started for x86_64, 2026-12-16, not yet published. The MSI is written, not yet run.
- **`scripts/build.sh`** and **`scripts/install-deps.sh`**.
- **Ony's own format, `.ony`** (2026-12-12, C8, [ONY_FORMAT.md](ONY_FORMAT.md)): the same key and value tree as `confCons.xml`, as YAML, which can be read, hand-edited and reviewed in a diff. Ony saves this and only this; opening a `confCons.xml` converts it to `<stem>.ony` beside it and never writes to the XML, so mRemoteNG keeps working on its own file. `connections.ony` is the default file, falling back to an existing `confCons.xml`. Save As is new. Read by a pure-Rust YAML event parser (`granit-parser`), with no type coercion: every value stays the string it was written as, so `Port: 22` reads back as `"22"` exactly as it does from XML. A duplicate mapping key, an anchor, an alias, a tag or an unknown key is refused rather than quietly losing data. Fuzzed in both directions.
- **The compatibility suite against mRemoteNXT was removed** (2026-12-11): `scripts/compat-check.sh`, the CI job that built mRemoteNXT's `mrngprobe`, and `onyprobe --dump-resolved`. Reading mRemoteNXT files is tested by `ony-core`'s own tests on the 9 fixtures in `tests/fixtures`.
- **Quick Connect SSH sign-in:** Automatic, password, key file or agent, with Choose key file, Generate key and Copy public key, remembered for the next Quick Connect.
- **Quick Connect takes a network as well as a host** (2026-12-10, `ony-scan`): `10.0.0.0/24`, `10.0.0.5-20` or `10.0.0.5-10.0.1.9` typed into the field and Return scans it instead of connecting, on the port of the protocol beside the field (3389 for RDP, 22 for SSH) or on a port typed after the range. Every address that answers becomes a connection, as it is found, in a folder of the open file named after the range and the protocol: `10.0.0.0/24 (RDP)`, which is a change to save or discard like any other. A TCP connect that is closed at once, 16 at a time with a 3-second timeout by default (both in Settings › Advanced; 64 at once and half a second missed machines behind a VPN), so it needs no privilege and sends nothing; the toolbar says how far it has gone and stops it, as Return does again. Each host is labelled with the name it has: the resolver's reverse lookup first (`getnameinfo`, so DNS, the hosts file and whatever else that machine's resolver uses), and for RDP, where that gives nothing, the name on the certificate the server offers -- `ony_rdp::probe` reads it and refuses the connection there, before CredSSP, so no account is ever sent and no logon is recorded. The label is the name; `Hostname` stays the address that answered. IPv4 only, at most 4096 addresses at once, and a scan needs a file open to put its findings in. mRemoteNG has a port scanner of its own; this is the same idea reached from the field you were already typing in.
- **Quick Connect asks instead of a toolbar button** (2026-12-16, `quick_dialog.rs`): the protocol button and the SSH sign-in button beside the field are gone. Return asks for the protocol (skipped when the text has a scheme), then for an address asks what that protocol signs in with, with Advanced folded away, and offers Connect (kept in a document of its own, as before) or Save and Connect (put in the file's selected folder first, the password sealed with the file's key); for a network it scans in the same dialog, with a progress bar, Stop and what it came to. The toolbar's scan line went with it. The SSH jump host is not offered there: a jump host is a connection of the file, by Id, and a Quick Connect is not in the file.
- **GPUI view tests** (`crates/ony-app/src/ui_tests.rs`): unlocking, Escape in dialogs, every theme.
- **The OculiX Phase 1 suite** (`tests/gui`, `scripts/gui-tests.sh`): written, not yet run.
- **macOS package:** signed with Developer ID and the hardened runtime, notarized and stapled. Sign-off checklist: `docs/PHASE1_SIGNOFF.md`. Linux and Windows are left out of Phase 1's sign-off.
- **Databases** (2026-12-13, [ONY_DB_PLAN.md](ONY_DB_PLAN.md)): SQL Server, PostgreSQL, Oracle (beta) and SQLite in a tab of their own, with read-only connections and, ahead of that plan's phase 2, jump hosts through an SSH tunnel.
- **Security** (2026-12-14, [ONY_SEC_PLAN.md](ONY_SEC_PLAN.md)): Argon2id, ChaCha20-Poly1305, the file's signature, locking, Touch ID, expiring clipboard passwords, asking before trusting a host key, and windows kept out of screen capture.
- **Tab Tab** (2026-12-14): the switcher over open tabs and the file's connections, on two or three Tabs or off; Ctrl-W closes a tab and Ctrl-R reconnects an ended one, both rebindable.
- **Local network access** on macOS: `NSLocalNetworkUsageDescription` in the bundle, since every LAN connection and every scan needs the permission.

Found along the way and fixed in Ony; mRemoteNXT still has them:

- A connection (a non-container) that has children loses them on save: the writer closes the
  element with ` />`. `.ony` keeps them, and the XML writer still drops them, which is why
  the `.ony` tests compare the model rather than either format's text.

- U+FEFF in an attribute value undoes the save-time repairs (the lowercased `true`/`false` and the duplicate-Id fix).
- known_hosts goes to `~/Library/Application`, because ssh splits the unquoted path at the space.
- Jump hosts ignore the app's known_hosts, because ssh passes `-o` options to the target only.
- Passwords are matched to hosts by substring, so a password for `db` is also given to `db2`.

Phase 2 (RDP), in progress; macOS first, and since 2026-12-10 built on Linux as well (see [LINUX_SUPPORT.md](LINUX_SUPPORT.md)):

- **Engine:** `ony-engines-sys` builds mRemoteNXT's RDPCore.c and RDPSound.c (commit c0925dd) against Homebrew's FreeRDP 3 on macOS, and RDPCore.c against the distribution's FreeRDP 3 on Linux, where the five Darwin calls in it are `#ifdef`-guarded. Sound plays through RDPSound.c's own CoreAudio output, not cpal, on macOS; on Linux FreeRDP's own rdpsnd backend (PulseAudio, ALSA) plays it and RDPSoundNone.c registers nothing. `ony-rdp` wraps the engine: sessions, the latest-frame slot, input, resize, statistics, and the clipboard calls (not yet used by the app).
- **RDP tab** (`crates/ony-app/src/rdp_view.rs`):
  - the remote desktop as a GPUI image, letterboxed, with Fit to window (following the tab when AutomaticResize is on), a fixed resolution, and Smart size;
  - mouse, wheel, and keys from macOS key codes through the ported scancode table, with Option as Alt and Command as Ctrl as in mRemoteNXT's settings; off macOS from GPUI's key names through a table of the same scancodes (`keys::NamedKey`), which types every layout correctly and places a shortcut by its name's US position until risk 3's patch lands;
  - the keyboard layout sent as a Windows KLID from the macOS input source, with the notice for layouts that have only a close match;
  - the gateway, with its own or the same credentials, and the gateway's messages;
  - the drive share;
  - automatic reconnect with its status, and Reconnect Now;
  - Send Ctrl+Alt+Del in the View menu;
  - legacy graphics for hosts that need it, remembered;
  - the clipboard both ways, text and pictures, as mRemoteNXT does it (the pasteboard's change count, pictures through AppKit as DIB);
  - the remote pointer's shape, as an `NSCursor` while the mouse is over the desktop (GPUI has only the system's shapes);
  - **Keep remote desktops awake** (Settings ▸ General, off by default): while a session is open and nobody has used the tab for a minute, the pointer is moved a few pixels every 45 seconds or so, which puts Windows' inactivity timer back to zero. Only the pointer moves — a click or a key could land on something in the session. `ony_rdp::idle` decides when and where, so the rules are unit-tested without a session, and a UI test watches the moves reach the test server. A connection can say yes or no for itself (`OnyRdpKeepAwake`, inheritable, in the editor's Connection page beside the protocol), and says nothing by default, which leaves it to the setting; the answer reaches an open tab through `set_target` without a reconnect, so it is not part of `settings_fingerprint`. Ony has all of this where mRemoteNG and mRemoteNXT have nothing of the kind, and both notes say that it defeats a lock an organisation may have set.
- **Open tabs follow edits** to their connection: name and panel at once; a change to what the session uses (host, credentials, gateway, inherited values, jump hosts) shows "settings changed — Reconnect", and Reconnect uses the new values.
- **The Keychain is optional**, off by default on macOS (Settings ▸ Saving): off, Ony neither reads nor writes it and asks for a file's master password each time.
- **The whole window follows the theme**: the sidebar, toolbar, tab bar, lists, buttons and the terminal's status lines are painted from the theme file's colours, which name every field gpui-component paints with.
- **Certificate trust:** the port of `RDPCertificateTrust`. The system's check goes through SecTrust instead of `rustls-platform-verifier`. Ask, Strict and Accept All, with remembered fingerprints and a question when a certificate changes.
- **Tests:**
  - `ony-rdp`: 17 session tests ported from RDPSessionTests.m against RDPTestServer.c, plus unit tests for the key tables, layouts and trust;
  - a GPUI view test of the tab against the test server: the desktop size, the picture, and where a click lands;
  - `cargo run -p ony-engines-sys --features test-server --example rdp-test-server` serves the test server by hand.
- **Packaging:** `scripts/package-macos.sh` copies FreeRDP, OpenSSL, OpenSSL's legacy provider and what they link (33 dylibs, mostly FFmpeg's) into Contents/Frameworks, rewrites their install names, and signs them. The minimum macOS is now 26.0, because Homebrew builds for the macOS it runs on. `scripts/build.sh` collects dist/ before the tests run, since `cargo test` rebuilds the binary with the test server in it.
- **Not done yet:**
  - files on the clipboard;
  - the wait-for-the-server panel and the statistics window;
  - opening `.rdp` files and `rdp://` links;
  - typing through a "closest" layout (it is typed as characters);
  - Command+W sent to the session (it always closes the tab);
  - the RDP rows in Settings (the preferences are read with mRemoteNXT's keys);
  - the RDPEngine tests that need RDPProbe;
  - the OculiX Phase 2 suite;
  - a session against a real Windows computer.

## What is left (2026-12-14)

Checked against the code on 2026-12-14. The other plans keep their own lists:
[ONY_DB_PLAN.md](ONY_DB_PLAN.md), [ONY_SEC_PLAN.md](ONY_SEC_PLAN.md),
[LINUX_SUPPORT.md](LINUX_SUPPORT.md) and [PHASE1_SIGNOFF.md](PHASE1_SIGNOFF.md).

**Before the first release (macOS):**

- Run `scripts/release-macos.sh` end to end: the feed entry it writes and `--publish` have not
  been run yet. The README's download link waits for that release.
- The hand checks in PHASE1_SIGNOFF.md, among them the notarized DMG on a second Mac and the
  local network prompt on a Mac that has never run Ony.
- **No CI** (2026-12-16): the GitHub workflows, `ci.yml` and `release.yml`, were removed.
  Everything is built and checked locally (`scripts/build.sh --test`) and released from a Mac
  (`scripts/release-macos.sh`); Linux packages are built and released
  from a Linux machine (`scripts/release-linux.sh`).

**Never run:** the OculiX suites of every phase (`tests/gui`), on any system.

**Phase 1:**

- C6, the one-time import of mRemoteNXT's settings, Keychain items and known_hosts: nothing of
  it exists. Only `confCons.xml` and `~/.ssh/config` are imported.
- Royal TS import: planned in the table above, not started.

**Phase 2 (RDP):**

- files on the clipboard (text and pictures work);
- the wait-for-the-server panel and the statistics window;
- opening `.rdp` files and `rdp://` links (Quick Connect takes `rdp://host` as an address, nothing else does);
- typing through a "closest" keyboard layout (it is typed as characters);
- Command+W sent to the session (it always closes the tab);
- the RDP rows in Settings: only Keep remote desktops awake is there, the rest are read with mRemoteNXT's keys;
- the RDPEngine tests that need RDPProbe;
- risk 3's GPUI patch for native key codes, which Linux's shortcut positions wait for;
- a session against a real Windows computer.

**Phase 3 (HTTP/HTTPS):** Linux (LINUX_SUPPORT.md item 6).

**Phase 4 (VNC):** the build on Linux.

**Windows:** nothing builds it now. The web view and VNC were built and tested on Windows when
they were written; nothing since, and no package has been built or installed. A local build on
Windows comes first.

**SMB file shares** (2026-12-22, [ONY_SMB_PLAN.md](ONY_SMB_PLAN.md)): built and tested
against Samba; still to try by hand against macOS file sharing, a Windows share and a NAS, and
on Linux and Windows. Kerberos sign-in and DFS across servers come later.

**Cutover:** marking mRemoteNXT as superseded, once Ony is released.

## Feasibility: feasible, about 38 to 45 engineer-weeks across four phases

| Area | Source today | Difficulty | Notes |
|---|---|---|---|
| File format and crypto (`Sources/MRNGCore`, minus 1Password) | ~2.4k Swift | Low | **Done** (`ony-core`). RustCrypto: `aes-gcm` with a **16-byte nonce**, `pbkdf2`+`sha1`, `aes`+`cbc`, `md-5`. `quick-xml`. `zip` for Royal TS (still to do). |
| RDP engine (`App/RDP/RDPCore.c/.h`) | 1.8k C | Low | A plain C callback API, so bindgen works. Three macOS-only calls get `#ifdef`s: l.209, l.276, l.1169. Windows builds with FreeRDP 3 from vcpkg. |
| RDP sound (`RDPSound.c`) | 0.65k C | Medium | Keep the ring buffer and pacing. Output goes to **cpal** (CoreAudio, PipeWire/Pulse, WASAPI). |
| VNC (`App/VNC/VNCCore.c` + `Vendor/libvncclient`) | 0.85k + 15.8k C | Medium | libvncclient builds on Windows (winsock). `VNCCore.c`'s pthreads and `select` need a Windows path: winpthreads, or moving the thread loop into Rust. |
| ObjC glue (`RDPClient.m`, `VNCClient.m`) | 1k ObjC | Medium | Becomes Rust channels, a BGRA frame slot, the clipboard (GPUI's for text, `arboard` for images), and the system CA store. |
| UI (`App/*.swift`) | ~12k Swift | **High** | GPUI views with gpui-component (tree, tabs, dock, forms, dialogs, menus). Built up phase by phase. |
| Terminal (`TerminalView.swift`, `TerminalThemes.swift`) | ~0.8k Swift | Medium | `alacritty_terminal` for the engine and `portable-pty` for the pseudo-terminal (ConPTY on Windows). A GPUI element draws the grid. Zed's terminal is the same combination and proves it works, but its code is GPL-3.0: read it, don't copy it. |
| HTTP tab (`HTTPView.swift`) | 0.27k | Medium | The system web view plus a per-host certificate fingerprint store. The certificate hook is native code on each OS (see risk 2). macOS is done (Phase 3). |

**Risks, each checked in the first weeks of Phase 1:**

1. **GPUI is before 1.0.** Its API changes between releases, and it has little documentation outside Zed's code.
   - Pin it exactly and upgrade on purpose, in `deps/…` pull requests.
   - Keep GPUI types inside `ony-ui`, `ony-term` and `ony-web`. The core crates never depend on it.
2. **The web view inside a GPUI window.**
   - wry's `build_as_child` works on macOS, Windows and **Linux under X11 only**.
   - **Wayland:** start Ony through XWayland (GPUI uses X11 when `WAYLAND_DISPLAY` is unset), or open HTTP connections in a separate GTK window on Wayland.
   - On Linux, GTK's main loop has to run alongside GPUI's, for example `gtk::main_iteration_do` called from a GPUI timer.
   - The web view is a native child window drawn above GPUI. Popovers and menus can't cover it, so it is hidden while they are open.
   - **Certificate prompts:**
     - Windows: WebView2's `ServerCertificateErrorDetected`, on a WebView2 Ony drives itself (done, Phase 3; see there for why not wry).
     - Linux: WebKitGTK's `load-failed-with-tls-errors` plus `webkit_web_context_allow_tls_certificate_for_host`, through `WebViewExtUnix::webview()`.
     - macOS: wry's navigation delegate doesn't implement the authentication challenge (checked in wry 0.58.2), so Ony drives WKWebView itself with its own delegate (done, Phase 3). WebKit passes a `WKNSURLAuthenticationChallenge` wrapper that forwards to the Foundation challenge; objc2's debug message checks don't see forwarded methods, so Ony messages the wrapper's forwarding target.
3. **Keys for RDP.** GPUI's key events carry the key name and the typed character, but no physical scan code (checked in gpui 0.2.2 and gpui-pre 0.3.16). RDP needs scan codes, so that the Windows server applies its own keyboard layout.
   - Fix: a small GPUI patch, applied through `[patch.crates-io]`, that adds the native key code to `KeyDownEvent` and `KeyUpEvent`. That is macOS `keyCode`, Windows scan code, and the X11/Wayland keycode.
   - Fallback: platform keyboard hooks next to GPUI.
   - The patch is offered upstream to Zed.
4. **RDP and VNC frames in GPUI.** GPUI's image path (`RenderImage`) is built for still images. Re-uploading a full frame 30–60 times a second may be slow.
   - The spike measures it.
   - Fallback: a custom element that keeps one texture and updates only the changed rectangles. This needs access to GPUI's renderer, possibly through a patch.
5. **Win32-OpenSSH and `SSH_ASKPASS_REQUIRE=force`.** If they don't work together, Windows answers prompts by watching the terminal output, using the logic from `TerminalView.swift`.
6. **Accessibility.** GPUI now has AccessKit integration (present in gpui-pre 0.3.16), but it is new. Screen-reader support has to be checked per view against what mRemoteNXT's SwiftUI gives.
7. **Licence.** GPUI, gpui-component, alacritty_terminal, wry and FreeRDP are Apache-2.0. Apache-2.0 is compatible with GPLv3 but not GPLv2. So Ony's own files stay GPL-2.0-or-later, and the distributed program is **GPLv3**, which the maintainers should confirm.
8. **Build requirements.**
   - macOS needs full Xcode with the Metal toolchain, because GPUI compiles its shaders at build time.
   - Linux needs the X11, Wayland, Vulkan and WebKitGTK development packages.
   - Windows needs MSVC and the WebView2 Runtime.
   - `scripts/install-deps.sh` checks all of these.
9. **OculiX** (the visual-automation successor to SikuliX: Java 11+, Robot Framework runner) needs Screen Recording permission on macOS and a real or X11 desktop on Linux. Wayland screenshots are restricted, so the Linux suite runs in an X11 session. GPUI draws its own text, so OCR finds controls the same way on every OS.

## What Ony must keep from mRemoteNXT exactly

These come from reading the code. Some differ from what the docs claim.

- **Attribute order is rebuilt on save, not copied from the input.** It comes from the per-schema lists in `ConfConsSerializer.swift` (`order` for 2.6, `order27`, `order28`, `order29`).
  - Unknown attributes come after the known ones, sorted alphabetically.
  - From 2.7 on, Inherit flags that are not `"true"` are dropped.
  - The root attributes have a fixed order, CR, LF and TAB are written as `&#xD;` and the like, characters XML 1.0 doesn't allow and U+FEFF are removed, and indentation is 4 spaces with self-closing leaves.
- **Crypto.**
  - GCM blob `salt16|nonce16|ct|tag16`, with the salt as AAD.
  - PBKDF2-SHA1 over KdfIterations 1–50000, parsed like .NET's `int.Parse`.
  - The `Protected` marker.
  - Encrypted attributes: `Password`, `RDGatewayPassword`, `VNCProxyPassword`, `RDGatewayAccessToken`.
  - FullFileEncryption.
  - Legacy CBC/MD5 reading and the whole-file form from 1.75.
- **Repairs on read:** duplicate or missing Ids get new lowercase UUIDs, and `True`/`False` is lowercased.

## Compatibility with existing mRemoteNXT files and data

Each item below was checked in the mRemoteNXT code. Each is a requirement with its own test, and all of them are delivered in Phase 1 except where a later phase is named.

### C1. Reading `confCons.xml`, with no losses

- **Schemas** 2.5 (legacy) to 2.9. **Whole-file encryption** in both the current form and the 1.75 base64 form. Passwords sealed with `mR3m` and custom passwords. **Repairs** for duplicate or missing Ids and `True`/`False`. Tested with every fixture plus `examples/demo-config.xml`, using the port of `ConfConsParser.swift`.
- **Every attribute is kept** in a map of raw strings, as in `MRNGNode.attributes`. That covers:
  - attributes Ony doesn't use: `PuttySession`, `SSHOptions`, `OpeningCommand`, `SSHTunnelConnectionName`, `VaultOpenbao*`, and `TerminalBackend`/`Color` with values such as `ghostty`;
  - the 1Password `ExternalCredentialProvider` / `UserViaAPI` pairs, including the gateway ones;
  - `NXTJumpConnectionId`;
  - `<PluginData>` text.
- **Unknown protocols** (`Rlogin`, `RAW`, and any future value) keep their attribute unchanged and open an "unsupported" tab, as `kind(for:)` in `AppModel.swift:1256` does today. `SSH1` and `SSH2` both map to ssh, and `IntApp` maps to an external app.
- Since 2026-12-12 a `confCons.xml` is read **into `.ony`** (C8): the read itself is unchanged, and everything above still holds, but what the person works in from then on is Ony's own file. The one thing XML cannot carry is a non-container that has children, which mRemoteNG's own writer drops too; `.ony` keeps it.

### C2. Writing: byte-identical to mRemoteNXT (dropped 2026-12-11)

Ony no longer promises that its saves match mRemoteNXT's, and no test compares them. Since 2026-12-12 Ony does not save `confCons.xml` **at all** (C8): `Document::save` writes `.ony` and has no path to the XML writer. The serializer is still the port of `ConfConsSerializer.swift` described below, and `onyprobe`, the tests and the fuzzer still use it, where it is free to change:

- the `order`/`order27`/`order28`/`order29` lists, and unknown attributes after them, sorted;
- from 2.7 on, `Inherit*` flags that are not `"true"` are dropped. This also covers Ony's `InheritOnySSH*`, and is harmless because a missing flag means "false";
- the fixed root attribute order;
- the escaping rules, indentation and self-closing tags.

New files are written as schema **2.6**, like `AppModel.swift:565`, which mRemoteNG 1.76+ reads.

### C3. mRemoteNXT and Ony on the same file (dropped 2026-12-11)

Ony reads mRemoteNXT's files (C1, C4) but does not promise that mRemoteNXT or mRemoteNG can open, or save again, a file Ony has written. Nothing tests it.

Since 2026-12-12 the question does not arise: Ony writes `.ony` and leaves the `confCons.xml` where it is, so mRemoteNG keeps its own file and goes on opening it (C8). Sharing one file was the thing that was dropped; sharing a *folder* still works.

### C4. Meaning: every attribute mRemoteNXT acts on, Ony acts on the same way

- `Model.swift` accessors are ported one-for-one, with a test per accessor:
  - inheritance through `resolved(_:inheritKey:)`;
  - `defaultPort`, `Panel`, `Icon`, `Expanded`, `Descr`, `Username`, `Domain`, `Password`, `Hostname`, `Port`;
  - `jumpChain` through `NXTJumpConnectionId`, with the same stop rules for cycles, folders and missing Ids;
  - Phase 2: the RDP gateway (`RDGateway*`), `RedirectDiskDrives(Custom)`, `RedirectSound`, `Resolution`, `AutomaticResize`, `RDPAuthenticationLevel`, `UseCredSsp`;
  - Phase 4: the VNC enums in `VNC.swift`.
- `TerminalBackend` and `Color` (schema 2.9) are only ordered by mRemoteNXT's serializer, never acted on, so Ony keeps them the same way.
- **Macros** (`%Host%`, `%Username%`, `%Password%` and the rest) are substituted exactly as `substituteMacros` does. `%Password%` becomes an environment variable: the name changes from `MRNG_PASSWORD` to `ONY_PASSWORD`, which is internal, so saved tool commands don't change.
- **1Password-backed connections** (`ExternalCredentialProvider=1Password`) still open. The editor shows the reference as read-only with "not supported in Ony", and Ony asks for the password when connecting. The attributes are never removed.

### C5. Files next to the connection file

- **Backups** keep the same scheme, with the saved file's own extension: `backups/<file name>-yyyy-MM-dd_HHmmss.<ext>`, pruned by the same strict name match (`AppModel.swift:1216`) within one extension. Ony and mRemoteNXT can therefore share a folder without deleting each other's backups, and a converted document's old `.xml` backups are left alone rather than pruned by saves of the `.ony` that replaced it.
- **Legacy upgrade** works as `upgradeIfLegacy` does: re-sealed in memory, with the file changing only on the next save, after a backup.

### C6. Importing mRemoteNXT app data (macOS, once, on first run, after the user confirms)

| mRemoteNXT location | Ony |
|---|---|
| UserDefaults `ro.cremenescu.mRemoteNXT`: about 35 settings (`terminalTheme`, `terminalFontSize`, `scrollbackLines`, `optionAsMetaKey`, `rdp*`, `vncClipboard`, `autosaveMinutes`, `backupKeepCount`, `languageChoice`, …) | Mapped one-to-one into Ony's prefs JSON. Keys Ony doesn't know are skipped and logged. |
| `openDocuments`, `lastOpenedFile`, `openSessions:<path>` | Restored windows and sessions (node Ids only, as today) |
| `quickConnectHistory`, `quickConnectProtocol` | Quick Connect history |
| `externalTools` (JSON) | External tools, unchanged |
| `trustedCertificates` (HTTP), `rdpTrustedCertificates` + `rdpTrustedCertificateDetails` | Ony's fingerprint stores. HTTP is used from Phase 3 and RDP from Phase 2, but both are imported in Phase 1 so nothing is lost. |
| Keychain service `ro.cremenescu.mRemoteNXT.masterPassword`, account = file path | Copied into `Ony.masterPassword:<path>`. macOS asks the user once to allow access to each item. |
| `~/Library/Application Support/mRemoteNXT/known_hosts`, and `~/Library/Application`, where mRemoteNXT's unquoted path actually put its entries | Merged into Ony's known_hosts, so known hosts don't prompt again. The second file is read only if it parses as known_hosts. |
| `…/mRemoteNXT/keys/`, `1password-names.json` | Not imported (1Password is dropped) |

The import never changes or deletes mRemoteNXT's own data, so mRemoteNXT keeps working alongside Ony.

### C7. The compatibility rules for the "never mR3m" policy

- **Reading `mR3m` is always supported.** That is the only way to open most mRemoteNG and mRemoteNXT files.
- **Opening an `mR3m` file asks** "Protect this file with a new random password?":
  - **Yes:** after the confirmation, the new file is written under the new password. For a `confCons.xml` that is also what converts it: the save goes to the `.ony` and the XML is left as it was (C8).
  - **No:** read-only. Nothing at all is written -- not even the conversion -- so the file stays exactly as mRemoteNXT and mRemoteNG expect.

### C8. Ony never writes `confCons.xml` (added 2026-12-12)

Ony's own format is `.ony`: the same key and value tree, as YAML, specified in
[ONY_FORMAT.md](ONY_FORMAT.md). Opening a `confCons.xml` converts it to `<stem>.ony` beside
it and works in that from then on. **The XML is never written to**, so the import is
non-destructive and mRemoteNG keeps working on its own file.

Three independent defences, in the order they would have to fail:

1. **`Document::save` cannot emit XML.** An absent capability, not a policy that can be
   forgotten. `serializer::serialize` stays `pub` for `onyprobe`, the tests and the fuzzer.
2. **`format::writable_destination` refuses any change of a file's format**, in either
   direction, judged from the destination's first bytes and not from its name -- a
   `confCons.xml` someone renamed to `connections.ony` is still a `confCons.xml`. The rule is
   symmetric, which is what let the guard land before the save format changed and change
   nothing.
3. **One writer.** `ony_app::save::write_document` is the only place that writes a connection
   file, and `crates/ony-app/tests/writes.rs` holds the count at one.

The rest of the behaviour:

- **Nothing is written for a read-only file.** A file under the built-in password stays
  read-only and untouched until the person protects it (C7), which is the common case for a
  file coming from mRemoteNG.
- **An existing `<stem>.ony` is never written over.** Nothing is written, and the person
  chooses between opening that file and saving this one elsewhere.
- **The default file is `connections.ony`**, falling back to an existing `confCons.xml`,
  which is what keeps an install that predates this format working.
- **Everything stored against the old path moves with it** -- saved tabs, `openDocuments`,
  `lastOpenedFile` -- at the conversion rather than at quit. The old keychain entry is kept
  on purpose: the XML is still a valid document under that password.
- **`.ony` keeps every `Inherit*` flag.** Dropping the ones that are off is an XML
  compatibility rule (C2) and has no place here.

### Compatibility test suite (removed 2026-12-11)

Nothing compares Ony with mRemoteNXT any more: the script, the CI job and `--dump-resolved` are gone. What follows is the original plan, kept for the record.

- **Golden corpus:** the fixtures from MRNGCoreTests, `examples/demo-config.xml`, plus generated files: one per schema, both encryption modes, with and without `NXTJumpConnectionId` and 1Password and gateway attributes, unknown attributes, and `<PluginData>`.
- **Swift reference:** mRemoteNXT's `mrngprobe` is built in CI on macOS from a pinned commit.
- **Tests, run on every PR:**
  - C4 accessor results compared through a JSON dump from both probes. This adds a `--dump-resolved` flag to `mrngprobe` in a small mRemoteNXT PR, branch `test/probe-resolved-dump`.
- **Linux and Windows** run the Rust half against the stored golden outputs.
- **OculiX** (local, Phase 1 suite): import mRemoteNXT data on a Mac; open an mRemoteNXT file and decline protection (read-only); accept protection, and Ony reopens it with the shown password.

## Master password: always random

- **New files** get a random master password: 24 characters from `OsRng`, from an alphabet without look-alike characters, shown in groups of four.
  - It is stored in the OS secret store (`keyring`: Keychain, Secret Service or Windows Credential Manager) under `Ony.masterPassword:<file path>`, which ports `MasterPasswordStore`.
  - A dialog shows it **once**, with Copy and "Save to file…", so it can be typed into mRemoteNG.
  - `Protected` is always `ThisIsProtected`.
- **There is no "use default password" option**, and `mR3m` is rejected if a user types it as a new password.
- **Changing the password** offers "Generate new random password" as the main action. A password the user types is allowed only with at least 64 bits of entropy (40 until 2026-12-16), computed as Forgiva Integrator's `Entropy.java` does (`floor(log2(pool^length))`); there is no length or character-mix rule.
- **Opening a file sealed with `mR3m`**, or a legacy file:
  - Ony reads it to stay compatible, then asks right away: **"Protect this file with a new random password?"**
  - **Yes:** generate a password, store and show it, re-seal with the ported `resealSecrets` / `upgradeLegacyEncryption`, and save.
  - **No:** the file opens **read-only**. Connecting works, but editing and saving are off, and a banner offers to protect it later.
- **Tests:**
  - No code path writes `mR3m`, including a fuzz property: any saved file must fail decryption with `mR3m`.
  - A read-only file never writes.
  - Generated passwords use the whole alphabet.

## SSH key login

- **New attributes** (kept by the unknown-attribute passthrough):
  - `OnySSHAuth`: `auto` (default), `password`, `key` or `agent`;
  - `OnySSHIdentityFile`;
  - `InheritOnySSHAuth` and `InheritOnySSHIdentityFile`, through the ported inheritance (`resolved(_:inheritKey:)`).
  - Jump hosts use their own node's values through `jumpChain`.
- **Launching** (done in `ony-ssh`):
  - `key` adds `-o IdentityFile="…" -o IdentitiesOnly=yes`.
  - `password` adds `-o PubkeyAuthentication=no`.
  - `agent` adds `-o IdentityAgent=…`: `$SSH_AUTH_SOCK`, or a given socket or the Windows OpenSSH agent pipe.
  - Paths in option values are quoted, so paths with spaces work.
  - Every chain of jump hosts gets a generated `-F` configuration, because ssh passes only `-F`, not `-o`, to the jump hosts. It has a `Host` block per hop with its own login, then the app's known_hosts and `accept-new` for every machine, then includes the user's configuration.
  - `ssh` is found in the system's usual places, then on PATH. On Windows that is `%SystemRoot%\System32\OpenSSH`.
- **Prompts go through askpass.** ssh is started with `SSH_ASKPASS=<ony binary> SSH_ASKPASS_REQUIRE=force`. The binary then runs in askpass mode and asks the app over a per-session channel, with a token in the environment:
  - macOS and Linux: a Unix socket (0600) in a 0700 folder. **Done.**
  - Windows: a named pipe with a random name and a DACL that admits only this user. **Done.**

  The app answers:
  - the password for each machine, matched to the host named in the prompt;
  - `Enter passphrase for key '…'`, from the keyring or a GPUI dialog with "Remember";
  - host-key confirmations;
  - any other prompt, through a generic dialog.
- **The passphrase is never written into the connection file.**
- **UI:** an auth picker, a key chooser, **Generate key…** (`ssh-keygen -t ed25519`) and **Copy public key**, in both the editor and the Quick Connect logon. New `SSH.Auth.*` strings go into every language.

## Repository and architecture (repository `ony`)

The C engines, `Vendor/libvncclient`, the C test servers and the `.lproj` strings are copied in with attribution. mRemoteNXT stays the differential-test oracle.

```
ony/
  Cargo.toml                workspace; exact pins for gpui-kit, alacritty_terminal, wry
  rust-toolchain.toml       Rust 1.100.1
  build/deps.env            system prerequisites per OS
  scripts/build.sh          native build for this machine; --test, --install-deps
  crates/ony-core           confCons model/parser/serializer, crypto, random master password   [done]
                            later: .rdp/rdp://, Royal TS, QuickConnect
  crates/onyprobe           reads a file and reports what Ony makes of it (ONY_PASSWORD env)    [done]
  crates/ony-sftp           the SFTP protocol over `ssh -s`, places, the transfer queue. No GPUI              [done, tested]
  crates/ony-ssh            ssh command, key/agent login, jump config, askpass            [done]
  crates/ony-platform       paths (Application Support / XDG / %APPDATA%), keyring, prefs JSON, test mode (ONY_TEST_PROFILE)
  crates/ony-scan           the address ranges Quick Connect takes, and the TCP connects that find what answers. std only   [done, tested]
  crates/ony-i18n           loads resources/<lang>.lproj/Localizable.strings; %@ %d %1$d formatter; t()
  crates/ony-term           alacritty_terminal and its PTY (ConPTY on Windows); keys to bytes; screen snapshots. No GPUI   [done, tested]
  crates/ony-web            the system web view (WKWebView on macOS, WebView2 on Windows), certificate and logon handling, form fill-in (Phase 3)
  crates/ony-engines-sys    cc + bindgen: RDPCore.c (Phase 2), VNCCore.c + libvncclient (Phase 4); FreeRDP via pkg-config/vcpkg
  crates/ony-rdp, ony-sound, ony-vnc   safe engine wrappers (added in their phases)
  crates/ony-ui             GPUI views: main window, sidebar tree, tabs/panels, connection editor, settings,
                            quick connect, master-password dialogs, FrameView (RDP/VNC)
  crates/ony-update         Sparkle (macOS, through objc2) and WinSparkle (Windows) updates
  crates/ony-app            the `ony` executable: starts the UI, or runs as the askpass client with --askpass;
                            TerminalView draws ony-term's snapshots   [terminal view done]
                            feature `screenshot`: ONY_SCREENSHOT=<png> renders the window and quits (macOS)
  tests/gui/                OculiX: Robot Framework suites + images per OS (see Testing)
  tests/fixtures/           confCons/.rdp seeds extracted from MRNGCoreTests, demo-config.xml
```

## Testing approach (set up in Phase 1, extended in every phase)

1. **Unit tests**, run locally on macOS, Ubuntu and Windows (in CI until 2026-12-16): `cargo test`, clippy and `cargo-deny`. GPUI's `test-support` feature (`TestAppContext`) tests views without a window: the tree, the editor, dialogs.
2. **Integration tests**, run locally, each against a real local server:
   - SSH: `sshd` processes started by the tests as the current user on 127.0.0.1 (done), and a Windows OpenSSH server on Windows.
   - RDP: the in-process `RDPTestServer.c`.
   - HTTP: a local HTTPS server with a self-signed certificate.
   - VNC: `FakeVNCServer.c`.
3. **OculiX GUI suites, run locally on macOS, Linux (X11) and Windows before each phase sign-off.** The run report and screenshots are attached to the sign-off PR.
   - Setup: `tests/gui/` (Robot Framework + the `oculix` library) and `scripts/gui-tests.{sh,ps1}`.
   - Runs are repeatable: Ony starts with `ONY_TEST_PROFILE=<temp dir>`, a file-backed test secret store, a fixed window size, theme, font and language.
   - To keep images from breaking, controls are found by OCR text where possible, with per-OS image folders only for icons.
4. **Manual checks on real machines** for what the suites can't cover: real Windows servers, sound, Wayland.

## Phases (each ends with a release on all three operating systems)

### Phase 1: foundation + SSH (with SFTP and external tools), about 20 to 23 weeks

- **Weeks 1–2: spike gate**, on all three operating systems:
  - a GPUI window with a gpui-component tree, tabs and a dialog;
  - a `TerminalView` on alacritty_terminal running `ssh` and `vim`, including ConPTY on Windows;
  - **a wry web view inside the GPUI window** (risk 2):
    - on macOS, Windows, Linux X11, and Linux Wayland through XWayland;
    - the GTK loop running alongside GPUI's;
    - the certificate hook answering on each OS;
  - full-frame updates at 1920×1080 and 60 frames per second through GPUI (risk 4), and native key codes through the GPUI patch (risk 3). These are measured now, because Phase 2 depends on them;
  - askpass with Win32-OpenSSH (risk 5);
  - an OculiX "hello" suite.
- **`ony-core` + `onyprobe`** (done except where noted):
  - The file format and crypto, the random master-password flow and read-only mode.
  - The ported MRNGCoreTests and the SplitMix64 fuzzer (seed 20261206, `ONY_FUZZ_SEED` / `ONY_FUZZ_ROUNDS`).
  - The differential test against mRemoteNXT's `mrngprobe` was removed (2026-12-11).
  - Done: C1, C4 and C7 in `ony-core`'s own tests. Still to do: the one-time import of mRemoteNXT data on macOS (C6).
- **Shell (`ony-ui`):**
  - One window per file, with tree, search, drag and drop and multi-select.
  - Tabs and panels, with sessions kept alive.
  - Connection editor (General, Connection, Credentials, SSH, Advanced), settings, quick connect, master-password dialogs, i18n, session restore.
- **Terminal (`ony-term`):**
  - `TerminalView`: themes, selection, copy-on-select, bracketed paste, alternate-screen wheel, Option/Alt as Meta, IME, scrollback, titles, dead tab after exit.
  - **SSH key login** and askpass (`ony-ssh`), jump hosts, SFTP, external tools (`ONY_PASSWORD`).
- **Packaging v0.1:**
  - macOS: an `.app` bundle and a signed, notarized DMG, with Sparkle through `ony-update` and the codesign and notarize steps from mRemoteNXT's `build/package.sh`.
  - Windows: an MSI from WiX (`cargo-wix`), Authenticode-signed, with WinSparkle.
  - Linux: Flatpak on the GNOME runtime, which has WebKitGTK, plus AppImage and .deb.
- **Tests:**
  - Unit (done for `ony-ssh` and `ony-core`): commands, jump configuration, askpass protocol, master-password rules. GPUI view tests: done for unlocking, dialogs and themes.
  - Integration against local `sshd` (done): key with passphrase, wrong passphrase, refusal, agent, two hops with different keys, host-key change, wrong askpass token. Remembered passphrase: done (unit, `connect.rs`). The Windows pipe: done.
  - **OculiX:**
    - opening an mRemoteNG file and seeing the "protect?" prompt, then the read-only mode;
    - new file and the random password dialog;
    - creating an SSH connection with a key and connecting;
    - the passphrase dialog;
    - typing in the terminal and checking the output;
    - quick connect;
    - switching language.

### Phase 2: RDP, about 10 to 11 weeks

- **Engine:**
  - `ony-engines-sys` gets RDPCore.c, plus `ony-rdp` and `ony-sound` (cpal).
  - `FrameView`: the latest-frame slot shown as a GPUI image or a custom texture element (risk 4), with letterboxing and the remote cursor.
  - Keys: native key codes from the GPUI patch (risk 3). On macOS, kVK codes go through the ported table. On Linux, the X11/Wayland keycode minus 8. On Windows, the scan code. Layout → KLID on each OS, from `WindowsLayouts.swift`.
- **Features:**
  - Gateway, drive share, resize, auto-reconnect panel, statistics window.
  - Certificate trust: the ported `RDPCertificateTrust` with `rustls-platform-verifier`.
  - Clipboard text through GPUI, and images through `arboard`.
  - File clipboard: FUSE on Linux, the FileProvider appex on macOS, OLE delayed rendering on Windows (may move to 2.x).
  - `.rdp` and `rdp://` import and handlers. On Windows, opt-in only, so mstsc isn't taken over.
- **Tests:**
  - The RDPSession and RDPEngine tests ported to `cargo test` against `RDPTestServer.c` / `RDPProbe.c`, plus ASan and TSan on Linux.
  - **OculiX:** connect to the test server and a Windows VM, check the frame by image, type into Notepad (including a non-US layout), copy and paste, resize, reconnect, accept a certificate.

### Phase 3: HTTP/HTTPS, about 3 to 4 weeks

**Status (macOS): done.** What was built differs from the first plan below in one way: no wry.

- `ony-web` drives WKWebView with its own navigation and UI delegate (objc2), and GPUI's
  `NativeView` composites it beneath GPUI's content: dialogs and menus cover the page, it hides
  with its tab, and keys reach the page while it has focus. The tab, window and quit
  shortcuts are reserved, so a page cannot keep them.
- Certificates as mRemoteNXT: only for the connection's own host, asked once by SHA-256 and
  kept in the settings' `trustedCertificates` (mRemoteNXT's key, so an import carries over); a
  changed certificate is asked about again, with the old fingerprint shown. Every other host
  gets the system's checks alone.
- The connection's user name and password answer HTTP Basic, Digest and NTLM and fill in the
  first logon form (mRemoteNXT's script), both only on the connection's own host.
- A bar with back, forward, reload or stop, the address and "open in the default browser";
  links that open a new window open in the tab.
- Website data per connection file (a WKWebsiteDataStore by a UUID from the file's path);
  Quick Connect keeps none.
- Tests: `crates/ony-web/tests/web_view.rs` runs a real WKWebView on the main thread against
  local HTTPS (self-signed) and HTTP servers: the prompt and its fingerprint, trusted load,
  form fill-in, HTTP Basic, history, another host's certificate and credentials left alone, a
  refused certificate. The UI test checks the tab, its address and its logon following edits.
- Left: Linux (wry with WebKitGTK, as below); the OculiX suite.

**Status (Windows): done**, also without wry. wry 0.58.2 creates WebView2's environment and
controller with `webview2_com::wait_with_pump`, a message loop of its own inside the call; made
from a GPUI update, that loop runs GPUI's window procedure again while GPUI is in the middle of
it. So `ony-web/src/win.rs` creates them asynchronously through webview2-com 0.39.1 and the page
appears when WebView2 answers.

- The page is a child window of Ony's, above GPUI's content: the tab places it where its page
  element paints (physical pixels), and hides it while a dialog or sheet is open, while the tab
  switcher is up, and when its tab is not shown or the window is locked. GPUI's popovers and
  menus cannot be told from the rest, so one reaching over the page is drawn behind it.
- The tab and window shortcuts, as the window binds them, are taken from the page
  (`AcceleratorKeyPressed`) and done by the tab.
- Certificates, logon and form fill-in as on macOS: `ServerCertificateErrorDetected` (with a
  deferral while Ony asks), `BasicAuthenticationRequested` once per navigation, the same script.
- Website data per connection file: a WebView2 user data folder under
  `%LOCALAPPDATA%\Ony\WebView2\<id>`; Quick Connect's is InPrivate.
- A failed load is reported as a key of Ony's strings (`Ony.Web.Error.*`); a missing WebView2
  Runtime says so (`Ony.Web.NoRuntime`).
- Tests: the same `tests/web_view.rs`, its run loop being the thread's Win32 messages; all nine
  checks pass on Windows.

The first plan:

- `ony-web`: a wry child web view in the tab, positioned with `set_bounds` on every layout change, and hidden while GPUI popovers and menus are open.
- **The per-host certificate prompt** (from `HTTPView.swift`), through each OS's hook (risk 2), against a fingerprint store.
- Back/forward/reload.
- A separate data folder per connection file: WebView2's user data folder, the WKWebView data store, and the WebKitGTK web context.
- On Wayland: through XWayland, or in a separate window, as decided in the spike.
- **Tests:**
  - Unit: the trust store.
  - Integration: a local HTTPS server with a self-signed certificate.
  - **OculiX:** open an HTTP connection, the certificate prompt, then trusted reopen without a prompt.

### Phase 4: VNC, about 5 to 6 weeks

**Status: the engine and the tab are done (built and tested on Windows); the OculiX suite is left.**

- `ony-engines-sys` builds mRemoteNXT's `VNCCore.c` and its copy of LibVNCServer 0.9.15's
  client half (`c/libvncclient`) with `cc`, against OpenSSL, libjpeg(-turbo) and zlib:
  Homebrew's and the distribution's through pkg-config, vcpkg's static libraries on Windows
  (`vcpkg.json`). `rfbconfig.h`, written by hand in mRemoteNXT for macOS, has a branch per
  system; on Windows the build defines `WIN32`, which upstream tests before it reads it.
- The Windows port of `VNCCore.c` and `FakeVNCServer.c` is in `#ifdef`s marked "Ony:": the
  wake-up pipe is a pair of loopback sockets (Winsock's `select` and `poll` take nothing
  else), the socket options and errors are Winsock's, and the pthread calls come from
  `c/common/OnyWin32.h`, now shared with the RDP engine, which also starts Winsock.
- Found by the tests and fixed in LibVNCClient: its DES calls loaded OpenSSL's legacy and
  default providers and unloaded them after each use, which deactivated the default
  provider for the rest of the process. Random numbers and Diffie-Hellman then failed:
  MS-Logon II's secret came out as 0, Apple's logon could not make its keys. The app hid it
  only because the RDP engine holds both providers. They are now loaded once and kept.
- `ony-vnc`: the safe session (events, the latest-frame slot, pointer, keysyms, clipboard).
  VNCCore may be freed only after its `onDisconnected`, which comes on its own thread, so
  the engine is freed by the second of the two ends: the session dropped, or the
  connection ended. `ony_vnc::anchors` writes the system's trusted certificates as the PEM
  file VeNCrypt X509 servers are checked against.
- `ony_core::vnc`: the connection's settings (`VNC.swift`): logon, encoding and its list
  for LibVNCClient, scaling, 8-bit colour, view only, and whether a proxy is set (such a
  connection is refused, as in mRemoteNXT).
- Tests: `crates/ony-vnc/tests/engine.rs`, mRemoteNXT's 27 engine tests ported against
  `FakeVNCServer.c` (the servers' halves of the logons redone in Rust with RustCrypto), plus
  the provider regression, a session dropped mid-connection, and text with a NUL; the
  settings tests in `ony_core::vnc`.
- The tab (`crates/ony-app/src/vnc_view.rs`, after `VNCView.swift`): the desktop fitted into
  the tab keeping its proportions, or at one remote pixel per point with scroll bars (the
  wheel belongs to the remote desktop); the mouse, the wheel as RFB's wheel buttons, and the
  keys as X11 keysyms (`ony_vnc::keys`): Command stands in for Ctrl as in RDP, except toward a
  Mac, where it is Command; off macOS the keys come named by GPUI, and AltGr's characters go
  as themselves. Ctrl+Alt+Del, Scale to fit and View only are in the View menu and in the
  toolbar's menu (the only menu on Windows and Linux) while a VNC tab is on screen; the
  last two are for the open tab, the editor keeps the value used next time.
- The clipboard (Settings, `vncClipboard`, on by default): text both ways, sent to the
  server of the tab with the keyboard only. Through GPUI's clipboard off macOS, where
  `ony_platform::clipboard` reads nothing. The remote pointer is drawn as the system's
  pointer only on macOS (`ony_platform::cursor`); elsewhere the system's arrow shows.
- A jump host reaches a VNC server through an SSH tunnel, as for RDP and the databases.
- The editor's VNC display section: authentication, scaling, colours, encoding and view
  only, each with its Inherit flag.
- Tests: `ony_vnc::keys`' unit tests; the UI tests (`ui_tests::vnc`) against
  `FakeVNCServer.c`: the picture and where a click lands, one pixel per point, view only,
  Ctrl+Alt+Del, the clipboard both ways, the keys by name (off macOS), and a proxied
  connection that is not opened.
- Left: the OculiX suite (TigerVNC, and Screen Sharing on a Mac), which needs a real screen;
  the build on Linux, written but not yet compiled there.

The first plan:

- `VNCCore.c` and libvncclient, including the Windows threading port, wrapped as `ony-vnc`.
- Reuses `FrameView`. Keysym mapping. Auth: None, VNC, VeNCrypt/TLS with the system CA store, ARD, MS-Logon II. Clipboard.
- **Tests:**
  - The VNCEngine tests ported against `FakeVNCServer.c`.
  - **OculiX:** TigerVNC, and macOS Screen Sharing (ARD) on the Mac, checking the frame, typing and the clipboard.
- **Cutover:** at parity, mark mRemoteNXT as superseded in its README and stop releasing it.

## Verification for every phase sign-off

- `scripts/build.sh --test` passes on macOS, Ubuntu and Windows: unit tests, integration tests, clippy and the format check.
- `cargo-deny`, the translations check and `lychee` pass locally (there is no CI since
  2026-12-16).
- The OculiX run report from all three operating systems is attached to the PR.
- The phase's manual checklist has been done on real machines, and its release artifacts install and start on each OS.
