<p align="center">
  <img src="docs/media/hero-ssh.png" alt="Ony with SSH sessions in tabs and htop running on a server" width="100%">
</p>

<p align="center">
  <img src="docs/media/rdp-windows.png" alt="An RDP tab showing a Windows 11 desktop (illustration)" width="49%">
  <img src="docs/media/vnc-ubuntu.png" alt="A VNC tab showing an Ubuntu 24.04 desktop (illustration)" width="49%">
</p>

<p align="center"><sub>RDP to Windows and VNC to Ubuntu. The remote screens are published
screenshots of Windows 11 and Ubuntu 24.04 placed in Ony's tabs (credits in
<a href="NOTICE">NOTICE</a>).</sub></p>

<p align="center">
  <img src="docs/media/hero-sql.png" alt="A SQL query and its result in Ony's database tab" width="49%">
  <img src="docs/media/switcher.gif" alt="Tab Tab opens the connection switcher" width="49%">
</p>

# Ony

**Ony is a remote connection manager built with security first.** It keeps SSH, SFTP, RDP and
VNC sessions, SQL databases and web consoles in one window. Every password sits in a file
encrypted with Argon2id-derived keys, and every save is signed, so a file changed behind your
back is noticed.

Ony is a complete rewrite of [mRemoteNXT](https://github.com/cremenescu/mRemoteNXT) in Rust,
with security as its focus, alongside portability, speed and a low memory footprint. It draws
with the GPU through [GPUI](https://www.gpui.rs) (the framework of the Zed editor), runs its
terminal on Alacritty's engine, and uses the system's own web view. There is no Electron, and no
browser is bundled. Beyond what mRemoteNXT does, Ony connects directly to **SQL databases**
(SQL Server, PostgreSQL, MySQL, MariaDB, Oracle and SQLite) and opens **HTTP and HTTPS
interfaces** in a tab.

> **Not backwards compatible with mRemoteNXT.** Ony keeps its connections in its own `.ony`
> format, which mRemoteNG and mRemoteNXT cannot open, and Ony never writes a `confCons.xml`.
> It **imports** existing mRemoteNG and mRemoteNXT files: open a `confCons.xml` and Ony
> converts it to a `.ony` beside it, leaving the original untouched.

**[Download Ony for macOS](https://github.com/Sceptive/Ony-releases/releases/latest)**
(Apple silicon, macOS 26 or newer). It is signed with Sceptive's Developer ID, notarized by
Apple, and updates itself.

Ony follows the system's appearance, in Tokyo Night dark or light:

<p align="center">
  <img src="docs/media/light-sql.png" alt="The SQL tab in the light theme" width="49%">
  <img src="docs/media/light-encryption.png" alt="The Change encryption dialog in the light theme" width="49%">
</p>

## Contents

- [Security](#security)
- [Tab Tab: the connection switcher](#tab-tab-the-connection-switcher)
- [SQL databases](#sql-databases)
- [Network scanning](#network-scanning)
- [SSH, SFTP and the terminal](#ssh-sftp-and-the-terminal)
- [Remote desktops: RDP and VNC](#remote-desktops-rdp-and-vnc)
- [Web interfaces: HTTP and HTTPS](#web-interfaces-http-and-https)
- [Quick Connect](#quick-connect)
- [Organising connections](#organising-connections)
- [Speed and memory](#speed-and-memory)
- [Platforms](#platforms)
- [Coming from mRemoteNG or mRemoteNXT](#coming-from-mremoteng-or-mremotenxt)
- [The connection file](#the-connection-file)
- [Build and test](#build-and-test)
- [Licence](#licence)
- [About Sceptive](#about-sceptive)

## Security

Ony treats the connection file as what it is: a list of every machine you can reach and the
passwords to them. Most of what follows is set in **Settings › Security**; how the file is
encrypted and signed is in [docs/ONY_FORMAT.md](docs/ONY_FORMAT.md), and what is still to do in
[docs/ONY_SEC_PLAN.md](docs/ONY_SEC_PLAN.md).

<p align="center">
  <img src="docs/media/encryption.png" alt="Change encryption: AES-256-GCM or ChaCha20-Poly1305, Argon2id or PBKDF2-SHA1, passwords only or the whole file" width="49%">
  <img src="docs/media/tampered.png" alt="A file changed outside Ony opens read-only" width="49%">
</p>

- **A master password on every file.** A new file gets a random 24-character master password,
  shown once. The well-known built-in password of mRemoteNG (`mR3m`) is refused, and a file
  imported under it opens read-only until you give it a password of its own.
- **Argon2id key derivation.** The master password becomes the file key through Argon2id with
  64 MiB of memory, so each guess at a stolen file costs memory as well as time, above all on
  graphics cards. PBKDF2-SHA1 remains available for files that need it.
- **AES-256-GCM or ChaCha20-Poly1305.** Every stored password is sealed with an authenticated
  cipher. *File › Change encryption…* moves a file between ciphers and key derivations, sealing
  every value again, and can encrypt the whole file: names, hosts, user names and folders too,
  not only the passwords.
- **Tamper detection.** Every save is signed with an HMAC-SHA256 under the file key. If
  someone without the master password edits the file, for example to point a connection at
  another machine, Ony opens it read-only, says so, and waits for you to check and accept it.
  Removing the signature is noticed too. Putting back an older copy of the file, signed in its
  day, is not: a signature cannot tell it from the real thing.
- **Locking.** An open file locks after a time without input (1, 5, 15, 30 or 60 minutes, or
  never; 15 by default), when the screen locks or the Mac sleeps, or at once with *File › Lock*
  (⌃⌘L). Locking forgets the master password and the keys. Open sessions keep running behind a
  lock screen until you unlock, and reconnecting one asks for the master password first.
- **Touch ID.** With the master password kept in the Keychain, Ony reads it only after Touch
  ID, an Apple Watch or your Mac's password. This is Ony's own check: another program can still
  ask the Keychain for the item, and the Keychain then asks you.
- **Passwords on the clipboard.** A copied password is marked as concealed, so clipboard
  managers skip it and it stays on this Mac, and it is cleared after 30 seconds (10 to 120, or
  never) unless you copied something else since. Passwords and keys are wiped from memory once used.
- **SSH host keys.** The first time you connect to a machine, Ony shows its key's fingerprint
  and asks before trusting it. A changed key is refused and explained, and Ony offers to forget
  the old key and connect again.
- **Database certificates.** When a PostgreSQL connection trusts the server's certificate,
  Ony remembers the first certificate it sees and refuses any other. The drivers for SQL
  Server and MySQL/MariaDB do not show Ony the certificate, so there "trust" accepts any.
  Oracle's driver always checks the certificate and its host name, so Oracle has no "trust"
  setting.
- **Hidden from screen capture.** While a password may be on screen (a new master password, the
  connection editor, a question from ssh), Ony's windows are kept out of screenshots and screen
  sharing, on macOS and Windows; you can make that always or never instead. On macOS 15 and
  later, screen-sharing tools built on ScreenCaptureKit can still capture them.
- **The system's secret store.** Master passwords and key passphrases can be kept in the
  Keychain, Windows Credential Manager or Secret Service. On macOS this is off until you turn
  it on.

**Against hostile servers and shared files.** A machine you connect to, or a connection file
someone hands you, should not be able to take more than the one password meant for it:

- **SSH answers only ssh's own questions.** A server can ask its own questions during logon,
  in any words it likes, including "Enter passphrase for key '~/.ssh/id_ed25519'" or another
  machine's password prompt. ssh labels those questions with the machine that asks, and Ony
  answers a server's question with that machine's own password from the file and nothing
  else: never a key's passphrase, and never the password of a jump host or of the machine
  behind it. With an ssh older than OpenSSH 8.4, which does not label them, Ony keeps stored
  passphrases to itself and answers with a stored password only when there is no jump host.
- **External tools never run a connection's values.** A tool's `%Host%`, `%Name%` and other
  macros reach its command line as environment variables (`ONY_HOST`, `ONY_NAME`, …), written
  for the quoting around them. A host or name made to break out of the quotes, such as
  `'; rm -rf ~ #` in `echo '%Name%'`, arrives as text and is never run, whether the template
  quotes its macros or not.
- **VNC keeps the account out of unverified encryption.** VeNCrypt's TLSPlain sends the user
  name and password inside TLS that proves nothing about who answers, so anyone in between
  could take them. Ony refuses it unless the connection goes through an SSH jump host, and
  says why. A server with a certificate (X509) is checked against its own name, through a
  tunnel too.
- **Copied passwords stay on this Mac.** What is on the clipboard marked as a password, by Ony
  or by a password manager such as 1Password, is not offered to RDP and VNC sessions. While a
  window is locked, its RDP sessions are offered nothing from the clipboard at all.

<p align="center">
  <img src="docs/media/hostkey.png" alt="Ony asks before trusting a machine's first SSH host key" width="49%">
  <img src="docs/media/security.png" alt="Settings, Security page" width="40%">
</p>

## Tab Tab: the connection switcher

<p align="center">
  <img src="docs/media/switcher.gif" alt="Tab Tab, typing to filter, Enter to open" width="85%">
</p>

Press **Tab twice** quickly, anywhere, even inside a terminal or a remote desktop, and every
open tab and every connection in the file appears as a card.

- **Type to filter.** All words must match, across the name, host, user, port, protocol and
  folders. Names that start with what you typed come first, and the match is highlighted.
- **Enter** goes to the tab, or opens the connection if it is not open yet.
- **Like Alt-Tab.** The switcher opens on the tab you used before, so Tab Tab Enter goes back
  and forth between two sessions.
- **Moving around.** The arrows move between cards; Tab and Shift-Tab do too; Esc closes it.
- **Settings.** It can take three Tabs instead of two, or be turned off.

Other keys that work inside sessions: **Ctrl-W** closes the tab, even in a terminal, and
**Ctrl-R** reconnects a session that has ended, and offers to reconnect a terminal that has
not answered what you typed for a few seconds (a dropped network, a hung server); while a
terminal answers, Ctrl-R is its own (a shell's history search). Both can be changed in Settings.

## SQL databases

<p align="center">
  <img src="docs/media/sql-editor.gif" alt="Typing a query and running it with Cmd-Enter" width="85%">
</p>

A database connection opens as a tab of its own, with no other client to install.

- **Engines.**
  - SQL Server (tiberius).
  - PostgreSQL (tokio-postgres).
  - MySQL and MariaDB (the `mysql` crate).
  - Oracle (the pure-Rust thin driver, no Oracle client needed; beta).
  - SQLite (built in).
- **TLS.** Require, prefer or off, with "trust the server's certificate" when you must, and the
  certificate pinned as above.
- **Through jump hosts.** A connection with a jump host reaches its server through an SSH tunnel
  that Ony sets up and closes for you.
- **The editor.**
  - Several query tabs per connection, with SQL syntax highlighting and line numbers.
  - Opening and saving `.sql` files.
  - Your queries are kept with the connection, so they are there next time.
  - Completion of database, schema, table and column names as you type. After a dot it lists
    what is inside the name before it: `shop.` the tables of `shop`, and `o.` the columns of
    the table that `FROM orders o` calls `o`.
- **Running.**
  - **⌘↩** (or Shift-↩) runs the selection, or the whole tab when nothing is selected; **Esc**
    stops it.
  - SQL Server batches split at `GO`, and Oracle scripts split as SQL\*Plus does.
  - Rows stream into the grid as they arrive. A statement with several results gets one result
    tab each, with the time it took and the row count.
- **Copying and exporting.** Right-click a row to copy the value under the pointer, the row, or
  every row with the column names, as tab-separated text that pastes into a spreadsheet as
  columns. *Export to CSV…* writes the result to a file.
- **Schema browser.** Databases, schemas, tables and views load as you open them;
  double-click a table to see its first rows.
- **Read-only connections.** Ony reads the SQL before running it and asks before anything that
  is not plainly a query. PostgreSQL, MySQL, MariaDB, Oracle and SQLite sessions are also opened
  read-only on the server side.

## Network scanning

<p align="center">
  <img src="docs/media/scan.gif" alt="Scanning a network from Quick Connect" width="85%">
</p>

Type a network instead of a host into Quick Connect and press Return. Ony asks which protocol to
look for, then scans in a dialog with a progress bar and finds what answers and adds it to your
file.

- **Ranges.** A CIDR block (`10.0.0.0/24`), a short range (`10.0.0.5-20`) or a full one
  (`10.0.0.5-10.0.1.9`), optionally with `:port`. IPv4, up to 4,096 addresses.
- **The port.** The one you typed, or the standard port of the protocol chosen
  (RDP 3389, SSH 22, VNC 5900, HTTP 80, HTTPS 443, SQL Server 1433, PostgreSQL 5432,
  Oracle 1521, MySQL 3306).
- **Polite.** Each address gets a plain TCP connection, closed at once. Nothing is sent, no
  credentials are tried and no privileges are needed.
- **Results.**
  - Every address that answers becomes a connection at once, in a new folder named after the
    range, while the scan goes on.
  - Connections are named from reverse DNS. RDP servers without one are named from the computer
    name in their certificate, read before any logon.
  - Stop or Escape ends the scan early and keeps what was found. The dialog then says how many
    answered and which folder they are in.
  - A scan needs a file that can be changed; the dialog says so before it starts.
- **Speed.** Sixteen addresses are tried at a time with a 3-second timeout, so a /24 takes
  seconds. Both are adjustable in **Settings › Advanced**.

## SSH, SFTP and the terminal

- **OpenSSH.** Ony runs the system's own OpenSSH, so your `~/.ssh/config`, agent and keys
  work as they do in a terminal.
- **Logging on.** Per connection: automatic, a key file, or the agent. Passwords are answered
  from the file through Ony's askpass broker, matched to the machine that asks. Key passphrases
  can be remembered in the system's secret store.
- **Jump hosts.** Any connection can be chained through others, and RDP, VNC and database
  connections ride the same chain through a tunnel.
- **SFTP.** A file manager with two panes, each this computer or any SSH connection of the
  file, so files also go from one server to another, through this computer. It is
  worked from the keyboard (F5 copies, F6 moves) or by dragging, resumes what was interrupted
  and asks before replacing anything.
- **The terminal.** Alacritty's engine, with:
  - selection by word and by line, copy on select, bracketed paste, and a right-click menu
    with Copy and Paste;
  - mouse reporting and IME;
  - 10,000 lines of scrollback and zoom;
  - six colour themes.
- **SSH keys.** Ony generates ed25519 keys (passphrases never reach a command line) and copies
  public keys for you.
- **Importing SSH config.** *File › Import SSH Configuration* turns `~/.ssh/config` (with its
  `Include`s) into connections. Keys come along, and `ProxyJump` becomes a jump-host chain.

## Remote desktops: RDP and VNC

- **RDP** runs on FreeRDP 3, through the engine mRemoteNXT uses.
  - **Display.** The desktop fits the panel and follows its size, or is fixed or scaled, at
    Retina resolution. Each connection or folder sets, on its *RDP display* page, mRemoteNG's
    colour depth and visual switches (cached bitmaps, font smoothing, wallpaper, themes,
    desktop composition), which trade looks for bandwidth. 15- and 16-bit colour, mRemoteNG's
    default, connect at 32 bits unless Settings says to use them.
  - **Redirection.** On the *RDP local resources* page: a folder of this Mac shared as a drive,
    and the clipboard, which carries text and pictures both ways (except copied passwords) and
    can be turned off per connection. Sound plays locally.
  - **Network.** RD Gateway, and automatic reconnection.
  - **Certificates.** Ask, strict or accept, with fingerprints remembered.
  - **Keep remote awake.** Stops the session idling out while you are away.
- **VNC** runs on LibVNCClient.
  - **Sign-ins.** VNC password, Apple, UltraVNC MS-Logon II and VeNCrypt with TLS (TLSPlain
    only through an SSH jump host).
  - **Display and input.** Scaling or 1:1, view only, clipboard text, and Ctrl-Alt-Del.

## Web interfaces: HTTP and HTTPS

Router pages, dashboards and appliance consoles open in a tab, in the system's own web view
(WKWebView on macOS, WebView2 on Windows), with back, forward, reload and "open in browser".

- **Logging on.** The stored user and password answer HTTP Basic, Digest and NTLM, and fill in
  the first login form. Ony never submits the form for you, and only fills it on the
  connection's own host.
- **Self-signed certificates.** You decide once per host, by fingerprint, and are asked again
  if the certificate changes.
- **Cookies.** They are kept per connection file; Quick Connect pages keep none.

## Quick Connect

A new window starts with the keyboard in Quick Connect. Type
`[protocol://][user@]host[:port]` and press Return.

1. **The protocol.** Ony asks which protocol to use, starting on the one a standard port points
   to (`:5432` is PostgreSQL), the one used for that address before, or the last one. A scheme
   skips the question: `ssh`, `rdp`, `vnc`, `http`, `https`, `mssql`, `postgres`, `mysql` (or
   `mariadb`) and `oracle`. A path names the database.
2. **Signing in.** The fields that protocol signs in with: user and password; the domain for
   RDP; the database for SQL Server, PostgreSQL, Oracle and MySQL; for SSH, how it signs in
   (automatic, password, key file or agent) and the key file. **Advanced** has the port and
   the settings people change most: colours and the clipboard for RDP, view only for VNC, TLS
   and trusting the server's certificate for databases.
3. **Connect or Save and Connect.** Connect keeps the connection outside your file. Save and
   Connect puts it in the selected folder first, password included, and opens it from there;
   it needs a file that can be changed.

The last 20 addresses are remembered with their protocol. A connection made with Connect can
still be kept later: *File › Save Current Tab as Connection…*, or right-click its tab, puts it
in the selected folder and opens the editor to name it.

## Organising connections

- **One window per connection file.** Folders inherit settings down the tree; tabs can be
  grouped into panels.
- **Arranging.** Drag and drop, multi-select, copy, duplicate, and sort by name or address.
- **Icons and colours.** Each connection or folder gets one of 69 one-colour icons and a colour
  of its own, set from palettes, hex or sliders, for many rows at once.
- **The editor.** Changes reach open tabs at once; a tab whose session is affected offers to
  reconnect.
- **External tools.** Command lines with `%Host%`, `%Username%`, `%Port%` and other macros, whose
  values reach the command as environment variables, never as shell text (see Security).
  The password goes through the environment, never on a command line.
- **Restoring.** Windows and tabs come back where they were, and Ony saves automatically and
  keeps numbered backups.
- **Languages.** English, Czech, French, Polish, Portuguese (Brazil), Romanian and Turkish.

## Speed and memory

- **Native code.** Ony is native Rust apart from two C engines, FreeRDP and LibVNCClient. Its
  interface is drawn by the GPU through GPUI.
- **No browser engine bundled.** Web tabs use the system's web view.
- **Off the interface thread.** Remote desktops keep only their newest frame, so a slow network
  never queues pictures. Each database session runs on a thread of its own and streams its rows.
- **Small.** With four SSH sessions and a database tab open, Ony's release build has a physical
  memory footprint of about 70 MB on macOS.

## Platforms

| | macOS | Linux | Windows |
|---|---|---|---|
| Status | Primary: signed, notarized DMG | Builds and runs | Builds; not yet tested |
| SSH, SFTP, terminal, databases | ✓ | ✓ | Untested |
| RDP | ✓ | ✓, no clipboard yet | Untested |
| VNC | ✓ | Untested | Untested |
| HTTP/HTTPS | ✓ WKWebView | Not yet | WebView2, untested |
| Touch ID, screen-lock detection | ✓ | — | — |
| Updates | Sparkle | Package manager | WinSparkle |

The macOS build needs macOS 26 or newer on Apple silicon. On Linux, what works and what is
still missing is in [docs/LINUX_SUPPORT.md](docs/LINUX_SUPPORT.md).

## Coming from mRemoteNG or mRemoteNXT

Ony is not backwards compatible with them, but it brings your connections over:

- **Open your `confCons.xml` in Ony.** mRemoteNG and mRemoteNXT files of schemas 2.5 to 2.9
  are read, including their encrypted passwords (AES-GCM, and the AES-CBC of 1.75 and older).
- **A `.ony` is created beside it.** Ony converts the file to `<name>.ony` and works in that from
  then on. The `confCons.xml` is never written to, so mRemoteNG can keep using it.
- **Built-in passwords.** A file protected only by mRemoteNG's built-in password opens read-only
  until you give it a master password of its own.
- **Encryption.** Imported files keep mRemoteNG's PBKDF2 key derivation until you choose
  Argon2id in *File › Change encryption…*.

## The connection file

A `.ony` holds the same tree as a `confCons.xml`, written as YAML, so it can be read,
hand-edited and reviewed in a diff. Passwords inside it stay encrypted, and the last line is
its signature. The format is specified in [docs/ONY_FORMAT.md](docs/ONY_FORMAT.md).

Started without a path, Ony opens `connections.ony` in its configuration folder. Failing that
it opens a `confCons.xml` there, and otherwise it creates an empty `connections.ony` with a new
random master password:

| OS | Folder |
|---|---|
| macOS | `~/Library/Application Support/Ony` |
| Windows | `%APPDATA%\Ony` |
| Linux and others | `$XDG_CONFIG_HOME/ony`, or `~/.config/ony` |

The folder is private to you (0700) and so is the file (0600). `ONY_PASSWORD` gives the master
password without asking. `ONY_TEST_PROFILE=<folder>` moves everything, secrets included, into
that folder, for tests.

## Build and test

Builds run on the machine they are for, with `scripts/build.sh` (macOS, Linux, or Windows
under Git Bash/MSYS2). It builds for the host and puts the binaries and a `BUILDINFO` file in
`dist/<target>/`:

```bash
scripts/build.sh                 # release build
scripts/build.sh --test          # plus format check, clippy and all tests
scripts/build.sh --test-servers  # --test, with database, SFTP and VNC servers in Docker
scripts/build.sh --debug         # debug build
scripts/build.sh --package       # plus the packages for this OS, in dist/
scripts/build.sh --help          # all options
```

On Windows, `scripts\build.ps1` runs the same `build.sh` from PowerShell or cmd, with the same
options, in Git for Windows' bash (or MSYS2's, never WSL's):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 --debug --test
```

Packaging:

- `scripts/package-macos.sh`: .app and DMG; Developer ID signing, notarization, Sparkle.
- `scripts/package-windows.ps1`: MSI through cargo-wix; Authenticode, WinSparkle.
- `scripts/package-linux.sh`: .deb, AppImage and Flatpak.

They read their signing and update settings from the environment; the settings are listed at
the top of each script. A macOS release is made with `scripts/release-macos.sh`, as described in
[docs/MACOS_RELEASE.md](docs/MACOS_RELEASE.md).

Each package script first checks that `dist/` holds a release build of the code as it is now,
and builds one when it does not (`scripts/ensure-build.sh`). The app icons are made from
`packaging/icon/source.jpg` by `scripts/make-icons.sh`.

Versions are pinned: Rust in `rust-toolchain.toml`, and the libraries in the root `Cargo.toml`
and `Cargo.lock`. The system prerequisites are in [build/deps.env](build/deps.env):
- **macOS:** full Xcode with its Metal toolchain.
- **Windows:** MSVC and the WebView2 Runtime.
- **Linux:** what GPUI links (xkbcommon, Wayland, X11/xcb, the Vulkan loader, fontconfig,
  freetype).

`scripts/install-deps.sh --check` reports what is missing, and `scripts/build.sh
--install-deps` installs the Linux packages.

The fuzz test (`tests/mutation.rs`) uses a fixed seed. `ONY_FUZZ_SEED=random` tries a new
one and `ONY_FUZZ_ROUNDS` sets the number of inputs; a failure prints the seed and the input.

The development plan is [docs/ONY_DEVPLAN.md](docs/ONY_DEVPLAN.md).

## Licence

GPL-2.0-or-later; see [LICENSE](LICENSE) and [NOTICE](NOTICE).

The interface and the terminal use IBM Plex Mono, built in and under the SIL Open Font License
1.1: see [crates/ony-app/fonts](crates/ony-app/fonts/README.md). The theme is Tokyo Night, dark
or light as the system is, with colours from enkia's Tokyo Night (MIT).

## About Sceptive

<a href="https://www.sceptive.com/">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/sceptive/logo-white.png">
    <img src="docs/sceptive/logo.png" alt="Sceptive" height="41">
  </picture>
</a>

Ony is developed by [**Sceptive LLC**](https://www.sceptive.com/). Sceptive helps organizations
and businesses strengthen their cyber resiliency with a global cyberdefense grid, post-quantum
cryptography and real-world security expertise.

| | |
|---|---|
| Email | [support@sceptive.com](mailto:support@sceptive.com) |
| LinkedIn | [linkedin.com/company/sceptive](https://www.linkedin.com/company/sceptive/) |
| Web | [sceptive.com](https://www.sceptive.com/) |
