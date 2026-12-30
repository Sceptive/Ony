# Ony: the development plan

Revised on 2026-12-29. What Ony does is in the [README](../README.md); this file holds the
decisions behind it, the rules it must keep, and what is left. Security has a list of its own,
[ONY_SEC_PLAN.md](ONY_SEC_PLAN.md), and so does Linux, [LINUX_SUPPORT.md](LINUX_SUPPORT.md).

## Context

Ony is the Rust rewrite of mRemoteNXT, a macOS-only Swift client that reads mRemoteNG's
`confCons.xml`. It runs on macOS, Linux (X11 and Wayland) and Windows. Releases go to
[Sceptive/Ony](https://github.com/Sceptive/Ony/releases) for all three; 0.1.4-beta is the
latest.

## Decisions

- **Stack:**
  - **gpui-kit 0.13.0** for the interface. It bundles gpui-component 0.13.0 and GPUI as
    `gpui-pre` 0.3.16, a snapshot of Zed's GPUI at commit `344bcda06a42`, which differs from
    Zed's source only by two marked build fixes. It is published by gpui-component's
    maintainer, not by Zed.
  - **alacritty_terminal 0.26.0** for the terminal. Exact pins in the workspace `Cargo.toml`.
  - **Rust 1.100.1**, because this GPUI needs Rust 1.100.
  - **The system's own web view**, driven directly: WKWebView through objc2 on macOS,
    composited by GPUI's `NativeView`; WebView2 through webview2-com on Windows, as a child
    window. Not wry: its delegate cannot answer certificate challenges on macOS, and on
    Windows it runs a message loop inside GPUI's. Linux has no web view yet.
  - **SSH through the system's OpenSSH**, so `~/.ssh/config`, the agent and keys work as in a
    terminal; SFTP is `ssh -s … sftp` with the protocol written in Ony.
  - **RDP through FreeRDP 3** and **VNC through LibVNCClient**, both by FFI to mRemoteNXT's C
    engines.
  - **SMB through `smb2`** (pure Rust), with nothing mounted.
  - **Databases through pure-Rust drivers** (tiberius, tokio-postgres, mysql, Oracle's
    `oracledb`) and SQLite compiled in, so there is no client library to install.
  - **Git through the system's `git`**, for Git sync.
- **No built-in default password.** Ony never writes a file sealed with `mR3m`. It generates a
  random master password, and a file under `mR3m` opens read-only until it is protected.
- **Ony's own format, `.ony`** ([ONY_FORMAT.md](ONY_FORMAT.md)). A `confCons.xml` is
  converted to a `.ony` beside it; the XML is never written to.
- **The file stays `ony: 1`.** A file saved by a new release still opens in older ones: new
  data goes into `Ony*` attributes or optional preference fields, and an older release keeps
  what it does not know.
- **Telnet is dropped** (2026-12-10): cleartext, and no system ships a client any more. A
  connection that has it keeps its attribute and opens as unsupported.
- **mRemoteNXT's 1Password references** (`ExternalCredentialProvider`, `UserViaAPI`) are only
  passed through. Ony's own password managers, 1Password among them, are a separate feature.
- **Builds are native:** `scripts/build.sh` builds on the machine it runs on. No containers,
  VMs or cross-builds, except that `scripts/release-linux.sh` can build the other Linux
  architecture in a container under QEMU. Docker is for test servers only.
- **No CI** (2026-12-16). Everything is built and checked locally, and released with
  `scripts/release_all_workflow.sh` from the three machines ([RELEASE_GUIDE.md](RELEASE_GUIDE.md)).
- **Licences:** Ony's own files are GPL-2.0-or-later. No GPL-3 or LGPL-3 code is linked in;
  mRemoteNXT, Zed's terminal and other GPL-3 projects are read, never copied. Apache-2.0
  dependencies (GPUI, gpui-component, alacritty_terminal, FreeRDP) make the distributed program
  GPLv3 in practice, which NOTICE says.
- **Naming:** `ony-*` crates, `onyprobe`, `ONY_*` environment variables and `Ony*` attributes.
  The one exception is `NXTJumpConnectionId`, already in people's files, which Ony reads and
  writes unchanged.

## What is left

Checked against the code on 2026-12-29.

**Tried by hand on no system:**

- the OculiX GUI suites (`tests/gui`): written, checked with Robot's `--dryrun` only;
- SMB against macOS's file sharing, a Windows share and a NAS (it is tested against Samba);
- Git sync against a real remote, with SSH keys and credential helpers (it is tested against
  local repositories, on all three systems);
- the release notes in Sparkle's and WinSparkle's update windows;
- terminal sound (`docs/ONY_TERMINAL_SOUND_PLAN.md`): listening to each style and mood,
  `ssh`, `vim` and `htop` with sound on, Bluetooth output, and
  `cargo test -p ony-sound -- --ignored` on each system, which opens the real audio output
  (muted).

**Linux:** the web view (WebKitGTK) and the RDP clipboard are not built there; VNC and SMB are
untested there. The rest is in [LINUX_SUPPORT.md](LINUX_SUPPORT.md).

**Windows:** the MSI is not Authenticode-signed.

**Importing:**

- C6 below, the one-time import of mRemoteNXT's settings, Keychain items and known_hosts:
  nothing of it exists. Only `confCons.xml` and `~/.ssh/config` are imported.
- Royal TS files: not started.

**RDP:**

- files on the clipboard (text and pictures work);
- the wait-for-the-server panel and the statistics window;
- opening `.rdp` files and `rdp://` links (Quick Connect takes `rdp://host` as an address);
- typing through a "closest" keyboard layout (it is typed as characters);
- Command-W sent to the session (it always closes the tab);
- the RDPEngine tests that need RDPProbe;
- native key codes from GPUI, which a small patch to GPUI would give (risk 2 below): off
  macOS, shortcuts are placed by their US position until then.

**Terminal:** the tab switcher lists window tabs, not nested ones; panes do not share one ssh
connection (`ControlMaster`), so each logs in again.

**SMB:** Kerberos sign-in, and DFS referrals across servers.

**Databases:**

- other sign-ins: Windows authentication and Kerberos for SQL Server, Microsoft Entra ID for
  Azure SQL, Oracle wallets;
- the database tab's UI tests run against SQLite; tests with a fake session, for the other
  engines' paths, are not written;
- checking that restored database tabs reconnect;
- Oracle's driver is a beta (`oracledb` 26.0.0-beta.6): the editor says "Oracle (beta)" until
  it is stable, and the `oracle` feature lets a release leave it out.

**Team workspaces:** Git sync is the first. Option 2 of 2026-12-28, a single-binary server with
an HTTPS API over SQLite that stores `.ony` files and lets one be mounted as a folder in
another, is not started.

**Cutover:** marking mRemoteNXT as superseded.

## Risks still open

1. **GPUI is before 1.0.** Its API changes between releases and has little documentation
   outside Zed. It is pinned exactly and upgraded on purpose, in `deps/…` changes, and GPUI
   types stay out of the core crates.
2. **Keys for RDP.** GPUI's key events carry the key's name and character, not the physical
   scan code. The fix is a small GPUI patch through `[patch.crates-io]` that adds the native
   key code (macOS `keyCode`, the Windows scan code, the X11 and Wayland keycode), offered
   upstream to Zed.
3. **The web view on Linux.** A native child window works under X11 only; on Wayland, Ony runs
   through XWayland or opens web connections in a window of their own. GTK's main loop has to
   run alongside GPUI's.
4. **Accessibility.** GPUI's AccessKit support is new; screen readers are to be checked view by
   view.
5. **OculiX** needs Screen Recording on macOS and an X11 session on Linux, since Wayland
   restricts screenshots.

## What Ony must keep

### Reading `confCons.xml`, with no losses (C1)

- **Schemas** 2.5 (legacy) to 2.9, **whole-file encryption** in both the current form and
  1.75's base64 form, passwords sealed with `mR3m` and with custom passwords.
- **Repairs on read:** duplicate or missing Ids get new lowercase UUIDs, and `True`/`False` is
  lowercased.
- **Every attribute is kept** as a raw string, including those Ony does not use
  (`PuttySession`, `SSHOptions`, `OpeningCommand`, `VaultOpenbao*`, `TerminalBackend`,
  `Color`), the 1Password pairs, `NXTJumpConnectionId` and `<PluginData>` text.
- **Unknown protocols** (`Rlogin`, `RAW`, any future value) keep their attribute and open as
  unsupported. `SSH1` and `SSH2` are both SSH; `IntApp` is an external tool.
- **Crypto:** the GCM blob `salt16|nonce16|ct|tag16` with the salt as AAD; PBKDF2-SHA1 over
  `KdfIterations` 1 to 50000, parsed as .NET's `int.Parse` does; the `Protected` marker; the
  encrypted attributes `Password`, `RDGatewayPassword`, `VNCProxyPassword` and
  `RDGatewayAccessToken`; legacy CBC/MD5.
- Tested by `ony-core`'s own tests on the fixtures in `tests/fixtures`, and fuzzed (seed
  20261206, `ONY_FUZZ_SEED`, `ONY_FUZZ_ROUNDS`). Nothing compares Ony with mRemoteNXT any more
  (since 2026-12-11).

### Meaning: every attribute mRemoteNXT acts on, Ony acts on the same way (C4)

- `Model.swift`'s accessors, ported one for one with a test each: inheritance through
  `resolved(_:inheritKey:)`; `Panel`, `Icon`, `Expanded`, `Descr`, `Username`, `Domain`,
  `Password`, `Hostname`, `Port` and the default ports; `jumpChain` through
  `NXTJumpConnectionId`, with the same stops for cycles, folders and missing Ids; the RDP
  gateway, drive, sound, resolution and authentication attributes; the VNC enums.
- **Macros** (`%Host%`, `%Username%`, `%Password%` and the rest) are substituted as
  `substituteMacros` does. `%Password%` is passed in `ONY_PASSWORD`, never on a command line.
- **1Password-backed connections** from mRemoteNXT still open. The editor shows the reference
  as not supported, Ony asks for the password when connecting, and the attributes are never
  removed.

### Files beside the connection file (C5)

- **Backups:** `backups/<file name>-yyyy-MM-dd_HHmmss.<ext>`, pruned by the same strict name
  match within one extension, so Ony and mRemoteNXT can share a folder without deleting each
  other's backups.
- **A legacy file** is re-sealed in memory, and changes on disk only at the next save, after a
  backup.

### Importing mRemoteNXT's app data (C6, not built)

On macOS, once, on first run, after the person confirms. It never changes or deletes
mRemoteNXT's own data.

| mRemoteNXT | Ony |
|---|---|
| UserDefaults `ro.cremenescu.mRemoteNXT`: about 35 settings (`terminalTheme`, `terminalFontSize`, `scrollbackLines`, `optionAsMetaKey`, `rdp*`, `vncClipboard`, `autosaveMinutes`, `backupKeepCount`, `languageChoice`, …) | Ony's preferences, key for key; unknown keys skipped and logged |
| `openDocuments`, `lastOpenedFile`, `openSessions:<path>` | Restored windows and sessions |
| `quickConnectHistory`, `quickConnectProtocol` | Quick Connect's history |
| `externalTools` | External tools, unchanged |
| `trustedCertificates`, `rdpTrustedCertificates`, `rdpTrustedCertificateDetails` | Ony's certificate stores |
| Keychain `ro.cremenescu.mRemoteNXT.masterPassword`, account = the file's path | `Ony.masterPassword:<path>`; macOS asks once per item |
| `~/Library/Application Support/mRemoteNXT/known_hosts`, and `~/Library/Application`, where mRemoteNXT's unquoted path put its entries | Merged into Ony's known_hosts; the second only if it parses as one |

### The built-in password (C7)

- **Reading `mR3m` is always supported**: most mRemoteNG and mRemoteNXT files use it.
- **Opening such a file asks** whether to protect it with a new random password. Yes writes
  the `.ony` under the new password; no opens it read-only and writes nothing, not even the
  conversion.

### Ony never writes `confCons.xml` (C8)

Three defences, in the order they would have to fail:

1. **`Document::save` cannot emit XML**: an absent capability, not a policy. The serializer
   stays public for `onyprobe`, the tests and the fuzzer.
2. **`format::writable_destination` refuses any change of a file's format**, judged from the
   destination's first bytes, not its name.
3. **One writer:** `ony_app::save::write_document` is the only code that writes a connection
   file, and `crates/ony-app/tests/writes.rs` holds the count at one.

And: nothing is written for a read-only file; an existing `<stem>.ony` is never written over;
the default file is `connections.ony`, falling back to an existing `confCons.xml`; what is
stored against the old path moves with the conversion; `.ony` keeps every `Inherit*` flag.

### The master password

- **New files** get 24 random characters from an alphabet without look-alikes, shown once in
  groups of four, with Copy and Save to file. The secret store keeps it, under
  `Ony.masterPassword:<path>`, only if Settings allows it (off by default on macOS).
- **A password of the person's own** needs at least 64 bits of entropy, as Forgiva
  Integrator's `Entropy.java` computes it (`floor(log2(pool^length))`). `mR3m` is refused.
- **Tests:** no code path writes `mR3m`, a fuzz property included; a read-only file never
  writes; generated passwords use the whole alphabet.

### SSH sign-in

- **Attributes:** `OnySSHAuth` (`auto`, `password`, `key` or `agent`) and
  `OnySSHIdentityFile`, each with its `Inherit…` flag. Jump hosts use their own node's values.
- **The command:** `key` adds `IdentityFile` and `IdentitiesOnly=yes`; `password` adds
  `PubkeyAuthentication=no`; `agent` adds `IdentityAgent`. Paths are quoted. A chain of jump
  hosts gets a generated `-F` configuration with a `Host` block per hop, since ssh passes `-o`
  options to the target only.
- **Prompts go through askpass:** `SSH_ASKPASS=<ony> SSH_ASKPASS_REQUIRE=force`, answered by
  the app over a per-session channel: a 0600 Unix socket in a 0700 folder, or on Windows a
  named pipe whose DACL admits only this user. The passphrase is never written into the file.

## The crates

| Crate | What it is |
|---|---|
| `ony-core` | The connection file: model, `.ony` and `confCons.xml`, crypto, inheritance, the master password, Quick Connect's addresses, the VNC settings |
| `onyprobe` | Reads a file and reports what Ony makes of it |
| `ony-platform` | Paths, the secret store, preferences, the test profile (`ONY_TEST_PROFILE`) |
| `ony-i18n` | The interface text from `resources/<language>.lproj`, and `t()` |
| `ony-ssh` | The ssh command, sign-in, jump hosts, askpass, host keys |
| `ony-term` | alacritty_terminal in a pseudo-terminal, keys, the split layout |
| `ony-sftp` | The SFTP protocol, places and the transfer queue |
| `ony-smb` | SMB shares as a place for the file manager |
| `ony-sound` | Terminal sound: the effects, the generated music and the audio output (cpal) |
| `ony-scan` | Address ranges and the TCP connects of a network scan |
| `ony-db` | The database engines |
| `ony-web` | The system web view, certificates and sign-in |
| `ony-engines-sys` | The C engines: FreeRDP's session and sound, LibVNCClient |
| `ony-rdp`, `ony-vnc` | Safe wrappers around the engines |
| `ony-vault` | Password managers: KeePass, 1Password, Bitwarden, Passbolt, Proton Pass |
| `ony-git` | Git sync through the system's `git` |
| `ony-update` | Sparkle on macOS, WinSparkle on Windows |
| `ony-app` | The `ony` program: the window, its views, and the askpass client with `--askpass` |

## Testing

1. **Unit and integration tests**, run locally on all three systems:
   `cargo test --workspace`, clippy with `-D warnings`, and the format check. GPUI view tests
   run without a window (`TestAppContext`). Integration tests run against real local servers:
   `sshd`, the in-process RDP and VNC test servers, local HTTPS, Samba, PostgreSQL, SQL Server,
   MySQL, MariaDB and Oracle in Docker (`scripts/*-test-server.sh`), Vaultwarden and Passbolt,
   and bare Git repositories. Each is skipped, with a note, when its server is not there.
2. **A change is shown to be tested** by breaking the code, seeing the test fail, and putting
   it back.
3. **OculiX GUI suites** (`tests/gui`, `scripts/gui-tests.sh`): repeatable runs with a test
   profile, a file-backed secret store, a fixed window size, theme and language.
4. **By hand on real machines**, for what the suites cannot reach: real servers, sound,
   Wayland, the packages installing and updating.

## Before a release

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace` pass on each system that is released.
- `lychee` passes on the README and `docs/`.
- The packages install and start on each system, and an installed copy offers the update.
