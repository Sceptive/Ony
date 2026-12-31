<h3 align="center">English &nbsp;|&nbsp; <a href="docs/i18n/README.zh-CN.md">简体中文</a> &nbsp;|&nbsp; <a href="docs/i18n/README.ru.md">Русский</a> &nbsp;|&nbsp; <a href="docs/i18n/README.tr.md">Türkçe</a> &nbsp;|&nbsp; <a href="docs/i18n/README.es.md">Español</a></h3>

<p align="center">
  <img src="docs/media/hero-remote.gif" alt="Ony switching with Tab Tab from an RDP tab showing a Windows desktop to a VNC tab showing a macOS desktop, then to a SQL tab where a query is typed and run, and back" width="100%">
</p>

<p align="center">
  <img src="docs/media/rdp-windows.png" alt="An RDP tab showing a Windows 11 desktop (illustration)" width="32%">
  <img src="docs/media/vnc-ubuntu.png" alt="A VNC tab showing an Ubuntu 24.04 desktop (illustration)" width="32%">
  <img src="docs/media/vnc-macos.png" alt="A VNC tab showing a macOS desktop (illustration)" width="32%">
</p>

<p align="center"><sub>RDP to Windows, VNC to Ubuntu and to macOS. The remote screens are
screenshots of Windows 11, Ubuntu 24.04 and macOS placed in Ony's tabs (credits in
<a href="NOTICE">NOTICE</a>).</sub></p>

<p align="center">
  <img src="docs/media/hero-ssh.png" alt="Ony with SSH sessions in tabs and htop running on a server" width="49%">
  <img src="docs/media/hero-sql.png" alt="A SQL query and its result in Ony's database tab" width="49%">
</p>

# Ony

**Ony is a remote connection manager built with security first.** It keeps SSH, SFTP, RDP and
VNC sessions, SMB file shares, SQL databases and web consoles in one window. Every password
sits in a file encrypted with Argon2id-derived keys, and every save is signed, so a file changed
behind your back is noticed.

Ony is a complete rewrite of [mRemoteNXT](https://github.com/cremenescu/mRemoteNXT) in Rust,
with security as its focus, alongside portability, speed and a low memory footprint. It draws
with the GPU through [GPUI](https://www.gpui.rs) (the framework of the Zed editor), runs its
terminal on Alacritty's engine, and uses the system's own web view. There is no Electron, and no
browser is bundled. Beyond what mRemoteNXT does, Ony connects directly to **SQL databases**
(SQL Server, PostgreSQL, MySQL, MariaDB, Oracle and SQLite), opens **HTTP and HTTPS
interfaces** in a tab, and has a **two-pane file manager** in the manner of Norton Commander
that copies over SFTP and **SMB** in every direction: between servers, Windows shares and NAS
boxes, and this computer. It reads passwords from **password managers** (KeePass, 1Password,
Bitwarden, Passbolt and Proton Pass), **scans a network** for servers to add, and keeps a
team's connection file in step through **Git sync**.

> **Not backwards compatible with mRemoteNXT.** Ony keeps its connections in its own `.ony`
> format, which mRemoteNG and mRemoteNXT cannot open, and Ony never writes a `confCons.xml`.
> It **imports** existing mRemoteNG and mRemoteNXT files: open a `confCons.xml` and Ony
> converts it to a `.ony` beside it, leaving the original untouched.

**[Download Ony](https://github.com/Sceptive/Ony/releases/latest)**: every installer is under
**Assets** on the release page, with a `.sha256` file of checksums for each system.

| System | File | Notes |
|---|---|---|
| macOS | `Ony-<version>-macos-arm64.dmg` | Apple silicon, macOS 26 or newer. Signed with Sceptive's Developer ID, notarized by Apple, and updates itself. |
| Windows | `Ony-<version>-windows-x64.msi` | x64. Updates itself. Not yet code-signed, so Windows asks before it runs the installer. |
| Linux | `.AppImage`, `.flatpak`, `.deb`, `.rpm` or `.pkg.tar.zst` | x86_64, unsigned. Updates come from the package manager, AppImageUpdate or Flatpak. Which distributions each was tried on is in [docs/LINUX_SUPPORT.md](docs/LINUX_SUPPORT.md). |

Ony follows the system's appearance, in Tokyo Night dark or light:

<p align="center">
  <img src="docs/media/light-sql.png" alt="The SQL tab in the light theme" width="49%">
  <img src="docs/media/light-encryption.png" alt="The Change encryption dialog in the light theme" width="49%">
</p>

## Contents

- [The window](#the-window)
- [Security](#security)
- [Password managers](#password-managers)
- [Tab Tab: the connection switcher](#tab-tab-the-connection-switcher)
- [SQL databases](#sql-databases)
- [Network scanning](#network-scanning)
- [SSH, SFTP and the terminal](#ssh-sftp-and-the-terminal)
- [File manager: SFTP and SMB in two panes](#file-manager-sftp-and-smb-in-two-panes)
- [SMB file shares](#smb-file-shares)
- [Remote desktops: RDP and VNC](#remote-desktops-rdp-and-vnc)
- [Web interfaces: HTTP and HTTPS](#web-interfaces-http-and-https)
- [Quick Connect](#quick-connect)
- [Organising connections](#organising-connections)
- [Team workspaces](#team-workspaces)
- [Speed and memory](#speed-and-memory)
- [Platforms](#platforms)
- [How Ony compares](#how-ony-compares)
- [Coming from mRemoteNG or mRemoteNXT](#coming-from-mremoteng-or-mremotenxt)
- [The connection file](#the-connection-file)
- [Build and test](#build-and-test)
- [Licence](#licence)
- [About Sceptive](#about-sceptive)

## The window

One window per connection file: the connections in a tree on the left, their tabs on the right,
and one toolbar across the top.

- **New connection**, with the arrow beside it for a folder or a particular protocol.
- **The tree's buttons:** new folder, save, expand and collapse all, sort, and edit the selected
  connection.
- **Sync**, after Save, when the file is in a Git working copy with a remote, with the arrow
  beside it for how often (see [Git sync](#git-sync)).
- **Folders start closed** when a file opens. *Settings › Appearance › Open folders as the file marks
  them* opens those mRemoteNG saved as open instead.
- **Quick Connect**, a single field: an address to connect to, or a network to scan. Return asks
  the rest in a dialog (see [Quick Connect](#quick-connect)); the arrow lists the addresses
  used before, and pointing at the field sums up what it takes.
- **On the right:** the file's name and folder, a local shell, Settings and the menu.

The status bar names the active tab's connection, protocol and address, and says when the file
has unsaved changes or is read-only.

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
- **Passwords can stay in a password manager.** A connection can read its password, and its
  user name, from KeePass, 1Password, Bitwarden, Passbolt or Proton Pass instead of the file,
  and lets them go once it has started (see [Password managers](#password-managers)).
- **Copied passwords stay on this Mac.** What is on the clipboard marked as a password, by Ony
  or by a password manager such as 1Password, is not offered to RDP and VNC sessions. While a
  window is locked, its RDP sessions are offered nothing from the clipboard at all.

<p align="center">
  <img src="docs/media/hostkey.png" alt="Ony asks before trusting a machine's first SSH host key" width="49%">
  <img src="docs/media/security.png" alt="Settings, Security page" width="40%">
</p>

## Password managers

A connection can take its password from a password manager instead of the file, and its user
name too when it has none of its own. It is read when the connection opens and let go once the
connection has started; the file keeps only which entry to read.

| Manager | How Ony reads it | What to install |
|---|---|---|
| <img src="https://cdn.simpleicons.org/keepassxc" alt="KeePassXC" width="40" height="40"><br>**KeePass** (`.kdbx`, as KeePassXC, KeePass and Strongbox keep it) | Opens the database itself, read-only; nothing has to be running | Nothing |
| <img src="https://cdn.simpleicons.org/1password" alt="1Password" width="40" height="40"><br>**1Password** | Through 1Password's command line tool, `op`; 1Password asks to allow Ony with Touch ID | `brew install 1password-cli`, then Settings › Developer › Integrate with 1Password CLI in the 1Password app |
| <img src="https://cdn.simpleicons.org/bitwarden" alt="Bitwarden" width="40" height="40"><br>**Bitwarden** (bitwarden.com, bitwarden.eu, your own server, Vaultwarden) | Signs in with the account's personal API key and decrypts the vault itself with the master password, as Bitwarden's apps do; organization items included | Nothing |
| <img src="https://cdn.simpleicons.org/passbolt" alt="Passbolt" width="40" height="40"><br>**Passbolt** (4 and 5) | Signs in to your server with your OpenPGP key (the recovery kit Passbolt had you download) and decrypts with its passphrase, as Passbolt's extension does; personal and shared resources | Nothing |
| <img src="https://cdn.simpleicons.org/proton" alt="Proton" width="40" height="40"><br>**Proton Pass** | Through Proton's command line tool, pass-cli, since Proton's sign-in cannot be done by another program directly | `brew install proton-pass-cli`, then `pass-cli login` once |

**Using one**

1. **Set up the account, once per file** (KeePass, Bitwarden and Passbolt): *File › Password
   Managers*, then the database and its master password, or the account and how it signs in.
   The file keeps them sealed with its own key. 1Password and Proton Pass need no setup in Ony:
   sign in to their tool, and Ony keeps nothing of theirs in the file.
2. **Pick the entry for a connection:** in the editor, *Credentials › Password from*, choose the
   manager, then *Choose…*. The list is searchable and starts with the entries that fit the
   connection's host or name, so entries need no URL that matches.
3. **Or in Quick Connect:** on the sign-in step, *Password from* picks an entry the same way,
   for Connect and for Save and Connect.
4. **Connect.** The password, and the user name when the connection has none, come from the
   entry. If the manager cannot be read, Ony says why and offers to try again or connect
   without it.

1Password references are written the way mRemoteNG writes them, so the same file works in
both. The logos above are their owners' trademarks, shown to name the managers Ony works with
([Simple Icons](https://simpleicons.org)); Ony is not affiliated with any of them.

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
- **SQL Server named instances.** Fill in the editor's *Instance* field (or type
  `server\INSTANCE` in quick connect), and Ony asks the server's SQL Server Browser (UDP 1434) for
  the instance's port. With the port left at 1433 or empty the Browser is asked; any other port
  is used as it is. Through a jump host, give the instance's port, since an SSH tunnel cannot
  carry the Browser's UDP.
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
  <img src="docs/media/scan.gif" alt="A network typed into Quick Connect, SSH2 chosen in the dialog, five servers found and added to a folder" width="85%">
</p>

Type a network instead of a host into Quick Connect and press Return. Ony asks which protocol to
look for, then scans in a dialog with a progress bar and finds what answers and adds it to your
file.

- **Ranges.** A CIDR block (`10.0.0.0/24`), a short range (`10.0.0.5-20`) or a full one
  (`10.0.0.5-10.0.1.9`), optionally with `:port`. IPv4, up to 4,096 addresses.
- **The port.** The one you typed, or the standard port of the protocol chosen
  (RDP 3389, SSH 22, VNC 5900, HTTP 80, HTTPS 443, SQL Server 1433, PostgreSQL 5432,
  Oracle 1521, MySQL 3306, SMB 445).
- **Polite.** Each address gets a plain TCP connection, closed at once. Nothing is sent, no
  credentials are tried and no privileges are needed.
- **Results.**
  - Every address that answers becomes a connection at once, in a new folder named after the
    range, at the top of the list and open, while the scan goes on.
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
- **SFTP.** A two-pane file manager, each pane this computer, any SSH connection of the file
  or an SMB share: see [File manager: SFTP and SMB in two panes](#file-manager-sftp-and-smb-in-two-panes).
- **The terminal.** Alacritty's engine, with:
  - selection by word and by line, copy on select, bracketed paste, and a right-click menu
    with Copy and Paste;
  - nested tabs and split panes (see [Terminal tabs and splits](#terminal-tabs-and-splits));
  - mouse reporting and IME;
  - 10,000 lines of scrollback and zoom;
  - six colour themes;
  - sound effects as text appears, and generated background music, both off until turned on
    (see [Terminal sound](#terminal-sound)).
- **SSH keys.** Ony generates ed25519 keys (passphrases never reach a command line) and copies
  public keys for you.
- **Importing SSH config.** *File › Import SSH Configuration* turns `~/.ssh/config` (with its
  `Include`s) into connections. Keys come along, and `ProxyJump` becomes a jump-host chain.

### Terminal tabs and splits

<p align="center">
  <img src="docs/media/terminal-split.gif" alt="A shell tab split right, then down, then given a second nested tab" width="85%">
</p>

A terminal tab (a local shell, an SSH connection or an external tool) holds more than one
terminal:

- **New Terminal Tab** adds a tab nested under it, in a second row of tabs. The row appears
  once there are two, with **+** for another.
- **Split Left, Right, Up and Down** give half of the terminal with the keyboard to a new one
  on that side. A split can be split again, in any direction.
- **Each new terminal is a session of its own,** running what the tab runs: another shell, or
  another login to the same connection, with its password or password manager read again.
  When ssh asks something, the question names the connection and the pane that asks comes to
  the front. Cancel ends only that pane.
- **Drag a divider** to resize, double-click it to share the space equally again. Click a pane,
  or move between panes with the keyboard, to give it the keyboard; it is outlined.
- **Closing.** The Close Tab shortcut closes the pane with the keyboard first, then the nested
  tab with its last pane, then the window's tab with its last terminal. Reconnect starts again
  only the pane that ended.
- **Restored.** Reopened tabs come back with their nested tabs and splits. Releases before
  this one reopen them as one terminal.
- At most 16 terminals per tab.

| | macOS | Linux and Windows |
|---|---|---|
| New Terminal Tab | ⌘T | Ctrl+Shift+T |
| Split Right | ⌘D | Ctrl+Shift+D |
| Split Down | ⇧⌘D | Ctrl+Shift+E |
| Split Left, Split Up | menu only | menu only |
| Move to the pane left, right, above, below | ⌥⌘ and the arrows | Ctrl+Alt and the arrows |
| Next and previous terminal tab | ⌃Tab, ⌃⇧Tab | Ctrl+Alt+PageDown, Ctrl+Alt+PageUp |
| Close Pane | the Close Tab shortcut | the Close Tab shortcut |

The commands are also in **View** and in the terminal's right-click menu, and every shortcut
can be changed in **Settings › General**.

<p align="center">
  <img src="docs/media/terminal-split.png" alt="A shell tab with two nested tabs: a deploy log on the left, a server list top right and a file listing bottom right" width="85%">
</p>

### Terminal sound

You can trigger terminal experience with sound themes. Both parts are off until turned on in
**Settings › Terminal › Sound**, and every sound is made by Ony as it plays: there are no sound
files, and nothing goes over the network.

<p align="center">
  <a href="docs/media/terminal-sound.mp4"><img src="docs/media/terminal-sound.png" alt="A shell tab printing start-up lines and a directory listing, first with sound effects alone, then with background music" width="85%"></a>
</p>
<p align="center"><em>Click the picture for the video, with sound. First the effects alone: start-up lines appear
a whole line at a time, each with a few ticks and a blip, and typing is silent. Then the background
music is turned on, in the Focus mood, under the same lines and a build log that floods and
ends with the bell.</em></p>

- **Sound effects.** A tick as each character appears, a blip for each new line and a chime
  for the bell. Three styles: *Chip* (square waves, the default), *Soft* and *Typewriter*.
- **What programs print, not what you type.** The keys you type make no sound, and neither does
  their echo, the characters the shell or the server shows back as you type: only what a
  program prints ticks, and only its new lines blip. Echo that does not come within a second is
  no longer waited for.
- **Floods stay pleasant.** At most 24 ticks a second are played; while a program prints more
  than that, such as `cat` of a large file, the ticks slow to 8 a second until it stops.
- **Background music,** generated while it plays, in three moods: *Calm*, *Focus* and *Night*.
  It gets busier while text pours in and thins to a pad after half a minute of quiet.
  Each piece comes from a number, its **seed**, shown in Settings: **New seed** picks another
  and the music changes at once, and **Play** lets you listen there without a terminal on
  screen. The seed is kept, so the same piece plays next time.
- **Only the terminal on screen is heard,** in the window in front (Settings can allow any of
  Ony's windows). Background tabs, locked windows and RDP, VNC and web tabs are silent, and the
  music fades out when another kind of tab is shown.
- **Silent connections.** A connection or a folder can be set to *Silent* in the editor, for
  example a folder of production servers. A file can only silence: it cannot turn sound on.
- **Mute** is in the View menu, ⇧⌘M on macOS and Ctrl+Shift+Alt+M elsewhere.

The sound plays through the system's default output: CoreAudio, WASAPI, or ALSA on Linux
(PulseAudio and PipeWire through their ALSA plugins). While both settings are off, Ony opens no
audio device at all.

## File manager: SFTP and SMB in two panes

<p align="center">
  <img src="docs/media/sftp-copy.gif" alt="Two servers side by side in the file manager; F5 copies a 180 MB backup from web-01 to web-02 through this computer" width="85%">
</p>

*Transfer files (SFTP)* on an SSH connection opens a file manager in the manner of Norton
Commander: two panes side by side, worked from the keyboard, with copying from one pane to the
other. The connection is on the left and this computer on the right, and each pane's header
changes what it shows.

- **Any place in either pane.** This computer, any SSH connection of the file, or an SMB share
  (see [SMB file shares](#smb-file-shares)), chosen in the pane's header (Alt-F1, Alt-F2). So files go up, down, between two folders of one server,
  and **from one server to another**.
- **Server to server, through this computer.** The data is read from one server and written to
  the other through this computer's memory, never its disk, with only a few megabytes held at a
  time. The servers need not reach or trust each other, may sit behind different jump hosts,
  and get no credentials or agent forwarded. The status line says *through this computer*,
  with the speed, so the time it takes is no surprise. A move within one server is a rename
  and moves no data.
- **The same SSH as a terminal.** Ony runs the system's `ssh` with the SFTP subsystem, so keys,
  the agent, jump hosts, Ony's known hosts, host-key questions and stored passwords all work as
  they do in an SSH tab. There is no separate SSH library to configure.

<p align="center">
  <img src="docs/media/sftp-conflict.png" alt="A copy that finds index.html already there asks: Replace, Skip, Keep both or Cancel all, with both sizes and dates" width="85%">
</p>

**Transfers that do not lose data**

- **Written beside, then renamed.** A file is written as `.<name>.<number>.ony-part` next to
  its destination and renamed when it is complete, so an interrupted copy never leaves half a
  file under the real name.
- **Resumed.** An interrupted copy carries on from its `.ony-part` when the source has not
  changed, after checking that what is there is really what was written.
- **Asked, not replaced.** A name that is already there is a question, in a strip under the
  panes: Replace, Skip, Keep both or Cancel all, with both sizes and dates, and *For all like
  this*. Browsing goes on meanwhile, and the tab's title says it is waiting.
- **Moves keep the original** until the copy is complete and its size matches, and one file
  reached through two connections is recognised before a move could delete it.
- **Failures are collected.** One file that fails does not stop the rest; they are listed at the
  end, with Try again. Times and permissions are kept where the destination has them.
- **Names from a server are not trusted.** A name with `/` or that is `..` is refused, so no
  server can make a download write outside its folder, and symbolic links are never followed
  in a recursive copy or delete.

**Keys**

| Key | Does |
|---|---|
| Ctrl-Left / Ctrl-Right (Cmd on a Mac) | the left / right pane |
| Return, Backspace | open a folder, go to its parent |
| Insert or Space; `+`, `-`, `*` | mark and move down; mark or unmark by pattern, invert |
| letters | jump to the name that starts with them |
| F5 / F6 (Cmd-5 / Cmd-6) | copy / move to the other pane; F6 within one folder renames |
| Shift-F6 | rename |
| F7 / F8 or Delete | new folder / delete (always asked, with the count) |
| F9 (Cmd-9) | the menu: sort, hidden files, go to a folder, copy the path, swap the panes |
| F10 | close the tab |
| Alt-F1 / Alt-F2 | what the left / right pane shows |
| Alt-1 … Alt-4, Alt-0 | answer a copy's question / for all like it |
| Ctrl-R / Ctrl-U (Cmd on a Mac) | read the folder again or reconnect / swap the panes |

Everything is on the mouse too: the bar at the bottom is made of buttons, rows have a menu,
and column headers sort. **Dragging** copies, between the panes and from Finder into a pane; a
drop on a folder's row goes into that folder. Tab keeps its meaning: Tab Tab opens the
[connection switcher](#tab-tab-the-connection-switcher) here as everywhere else.

Not included: viewing or editing files, changing permissions, FTP, SCP, and keeping folders in
sync.

## SMB file shares

<p align="center">
  <img src="docs/media/smb-copy.gif" alt="A NAS's Projects share on the left and a server over SFTP on the right; F5 copies a 46 MB release from the share to the server through this computer" width="85%">
</p>

An **SMB** connection opens Windows shares, Samba servers and NAS boxes in the same two-pane
[file manager](#file-manager-sftp-and-smb-in-two-panes), with the same keys and the same careful
transfers. Either pane can show it, next to this computer, an SSH server or another share, so a
release goes from the NAS to a server in one F5, through this computer.

- **Shares as folders.** The top of an SMB pane lists the server's shares (the hidden `$`
  ones left out) and each opens like a folder. A connection can start in a share and a folder
  in it, set in the editor, where **List shares…** asks the server for them, or typed in
  Quick Connect: `smb://nas-01/Projects/2026` or
  `\\nas-01\Projects`.
- **Encrypted, or refused.** Ony speaks SMB 2 and 3 and always signs. By default it
  **requires SMB 3 encryption** and will not open a share that is not encrypted, as many home
  NAS boxes are not. *Prefer* opens it anyway and says so in the pane's footer, *Not
  encrypted*; *Off* asks for nothing.
- **Signing in.** User name, password and domain, from the file or from a
  [password manager](#password-managers), as for any connection. A password the file lacks is
  asked in the tab. Guest and anonymous access are refused, so a server that would let anyone
  in is not mistaken for one that knows you.
- **What SMB does not prove.** It signs in with NTLM, which does not prove who the server is:
  whoever answers at the address receives a response that can be attacked offline for the
  password. The editor says so; use SMB only with servers and networks you trust.
- **Names.** Names that Windows cannot hold, such as `a:b` or `what?`, are sent in the
  private-use characters macOS uses for them, which a Mac and a Samba server set up for Macs
  show as they were.
- **No helper.** SMB is spoken in Rust, by the [smb2](https://crates.io/crates/smb2) library;
  nothing is mounted, and no `smbclient` or system share is needed.

<p align="center">
  <img src="docs/media/smb-panes.png" alt="The Projects share of nas-01 in the left pane and web-01's home folder over SFTP in the right" width="49%">
  <img src="docs/media/smb-editor.png" alt="The editor on an SMB connection: host, port, share, folder, List shares…, the Encryption picker set to Required, and the note on NTLM" width="49%">
</p>

The scanner finds SMB servers on port 445 like any other (see
[Network scanning](#network-scanning)). Not included: SMB 1, Kerberos sign-in, DFS links to
other servers, and mounting a share in the system.

## Remote desktops: RDP and VNC

- **RDP** runs on FreeRDP 3, through the engine mRemoteNXT uses.
  - **Display.** The desktop fits the panel and follows its size, or is fixed or scaled, at
    Retina resolution. Each connection or folder sets, on its *RDP display* page, mRemoteNG's
    colour depth and visual switches (cached bitmaps, font smoothing, wallpaper, themes,
    desktop composition), which trade looks for bandwidth. 15- and 16-bit colour, mRemoteNG's
    default, connect at 32 bits unless Settings says to use them.
  - **Redirection.** On the *RDP local resources* page: a folder of this Mac shared as a drive,
    and the clipboard, which carries text and pictures both ways (except copied passwords) and
    can be turned off per connection. Sound plays here, stays on the remote computer (which
    keeps its own output device), or is not sent at all, per connection.
  - **Network.** RD Gateway, and automatic reconnection.
  - **Certificates.** Ask, strict or accept, with fingerprints remembered.
  - **Keep remote awake.** Stops the session idling out while you are away.
  - **Keyboard layout.** The Windows layout a session is given when it signs in: on a Mac,
    the Mac's own by default, or one chosen in Settings, and per connection or folder.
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
  if the certificate changes. That goes for the host a page is sent on to as well, as vCenter
  sends an address to its full name; pictures and scripts from elsewhere get the system's
  checks alone.
- **Cookies.** They are kept per connection file; Quick Connect pages keep none.

## Quick Connect

A window with no tabs to reopen starts with the keyboard in Quick Connect, also once its
file's password has been typed. Type `[protocol://][user@]host[:port]` and press Return; a
network instead scans it (see [Network scanning](#network-scanning)). Pointing at the field
sums this up, with the number of Tabs that opens the connection switcher.

1. **The protocol.** Ony asks which protocol to use, starting on the one a standard port points
   to (`:5432` is PostgreSQL), the one used for that address before, or the last one. A scheme
   skips the question: `ssh`, `rdp`, `vnc`, `http`, `https`, `mssql`, `postgres`, `mysql` (or
   `mariadb`), `oracle` and `smb` (or `cifs`). A path names the database, or for SMB the share
   and folder; a Windows path, `\\nas-01\Projects`, is SMB as it stands.
2. **Signing in.** The fields that protocol signs in with: user and password; the domain for
   RDP and SMB, and the share for SMB; the database for SQL Server, PostgreSQL, Oracle and
   MySQL; for SSH, how it signs in (automatic, password, key file or agent) and the key file.
   **Advanced** has the port and the settings people change most: colours and the clipboard for RDP, view only for VNC, TLS
   and trusting the server's certificate for databases. **Password from** takes the password
   from a [password manager](#password-managers) entry instead of typing it.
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

## Team workspaces

A team can share its connection files and keep them in step. Git sync is the first way to do
it, with nothing new to run; more ways to work together are on the way.

### Git sync

A connection file kept in a Git working copy with a remote gets a **Sync** button in the
toolbar.

<p align="center">
  <img src="docs/media/git-sync-menu.png" alt="The Sync button in the toolbar and its menu: Sync now, Sync by hand, or every 5, 15 or 30 minutes" width="49%">
  <img src="docs/media/git-sync-conflict.png" alt="The file was changed here and on the remote: Ony asks to keep yours or take theirs" width="49%">
</p>

- **When.** By hand, or every 5, 15 or 30 minutes, from the menu beside the button. That is
  this computer's choice for that file; the file itself does not change.
- **What a sync does.** It saves, commits the file and nothing else (other changes in the
  working copy stay yours), pulls and pushes. What came from the remote is read in at once, and
  the open tabs and folders stay as they were.
- **When both sides changed it.** Ony asks: keep yours or take theirs. The other version stays
  in the Git history. Ony never mixes the two, since a `.ony` file is signed as a whole.
- **Logging in.** Through your own `git` and its setup: SSH keys and agent, credential
  helpers. Nothing asks on a terminal; a failed sync says why in the window.
- **Passwords.** Everyone needs the file's master password, or the team uses
  [password managers](#password-managers) instead of passwords stored in the file.
- **Backups.** Ony keeps its backups in `backups/` beside the file: add it to `.gitignore`.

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
| Status | Primary: signed, notarized DMG | Builds and runs | Builds and runs, tested; MSI not yet code-signed |
| SSH, SFTP, terminal, databases | ✓ | ✓ | ✓ |
| RDP | ✓ | ✓, no clipboard yet | ✓ |
| VNC | ✓ | Untested | ✓ |
| HTTP/HTTPS | ✓ WKWebView | Not yet | ✓ WebView2 |
| SMB file shares | ✓ | Untested | Untested |
| Team workspaces: Git sync | ✓ | ✓ | ✓ |
| Touch ID, screen-lock detection | ✓ | — | — |
| Updates | Sparkle | Package manager | WinSparkle |

The macOS build needs macOS 26 or newer on Apple silicon. On Linux, what works and what is
still missing is in [docs/LINUX_SUPPORT.md](docs/LINUX_SUPPORT.md).

## How Ony compares

Ony's vault is Argon2id with AES-256-GCM or ChaCha20-Poly1305, with whole-file encryption and
signed saves; it opens SQL Server, PostgreSQL, MySQL, MariaDB, Oracle and SQLite; and against
hostile servers it pins host keys and certificates, never runs macros as shell text, hides the
clipboard and screen captures, and locks itself.

**Security**

| App | Documented vault | Databases | Defence against hostile servers |
|---|---|---|---|
| **Ony** | **Yes** | **Yes:** 6 engines | **Yes** |
| Remote Desktop Manager | Yes | No | Not stated |
| Royal TS / TSX | Partly | No | Not stated |
| Termius | Yes | No | Not stated |
| mRemoteNG | No | No | Not stated |
| MobaXterm | No | No | Not stated |
| SecureCRT | No | No | Not stated |
| XPipe | Yes | No | Not stated |
| Electerm | No | No | Not stated |
| Remmina | No | No | SSH host-key checks |
| 1Remote | No: passwords only obfuscated | No | Not stated |
| Tabby | No | No | Not stated |
| Apache Guacamole | Server-side | No | Not stated |
| Teleport | Stores no secrets | Yes, as an access platform | Short-lived certificates |

**Reach**

| App | Systems | Protocols | Licence | Corporate support | Team workspaces |
|---|---|---|---|---|---|
| **Ony** | Win, Mac, Linux | SSH, SFTP, SMB, RDP, VNC, SQL, HTTP | GPL-2.0-or-later | **Yes** (Sceptive) | **Yes:** Git sync, through your own Git |
| Remote Desktop Manager | Win, Mac, Linux, Phone | RDP, SSH, VNC, HTTP, SFTP, K8s | Closed | Yes (Devolutions) | Paid: Devolutions Server, Hub or SQL Server |
| Royal TS / TSX | Win, Mac, Phone | RDP, SSH, Telnet, VNC, HTTP, SFTP | Closed | Yes (Royal Apps) | A shared file, merged; or Royal Server |
| Termius | Win, Mac, Linux, Phone | SSH, SFTP, Telnet | Closed | Yes (Termius Corporation) | Paid: team vaults in Termius's cloud |
| mRemoteNG | Win | RDP, VNC, SSH, Telnet, HTTP | GPL-2.0 | No (community) | A shared SQL database, in beta |
| MobaXterm | Win | SSH, SFTP, Telnet, RDP, VNC | Closed | Yes (Mobatek) | A shared sessions file |
| SecureCRT | Win, Mac, Linux | SSH, Telnet, SFTP, RDP | Closed | Yes (VanDyke Software) | Not built in: a shared configuration folder |
| XPipe | Win, Mac, Linux | SSH, RDP, VNC, K8s | Open core, Apache-2.0 | Yes (XPipe UG) | Paid: team vaults in your own Git |
| Electerm | Win, Mac, Linux, Phone, Web | SSH, SFTP, Telnet, RDP, VNC, HTTP | MIT | No (community) | No: sync for one person |
| Remmina | Linux | RDP, VNC, SSH, SFTP, HTTP | GPL-2.0-or-later | No (community) | No |
| 1Remote | Win | RDP, SSH, VNC, Telnet, SFTP | GPL-3.0 | No (community) | A shared MySQL or PostgreSQL database |
| Tabby | Win, Mac, Linux, Web | SSH, SFTP, Telnet | MIT | No (community) | No: sync for one person |
| Apache Guacamole | Web (self-hosted) | RDP, VNC, SSH, Telnet, K8s, SFTP | Apache-2.0 | No (community) | Server-side, by user and group |
| Teleport | Win, Mac, Linux, Web | SSH, RDP, K8s, SQL, HTTP | AGPL-3.0 source, commercial binaries | Yes (Gravitational) | Yes: roles grant access |

Each rival's row comes from its own site, documentation, pricing page or repository, read on
18 December 2026, and their *Team workspaces* on 29 December 2026. *Not stated* means those
pages say nothing about it, not that the app has no such defence. *Corporate support* means a
company makes and sells the app. *Team workspaces* means several people sharing one set of
connections; *Paid* means only a paid plan has it. Where Ony trails: there is no phone app, no
team vault with access by role, and no Telnet or serial.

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
- `scripts/package-linux.sh`: AppImage, .deb, .rpm, Arch package and Flatpak.

They read their signing and update settings from the environment; the settings are listed at
the top of each script. A macOS release is made with `scripts/release-macos.sh`, as described in
[docs/MACOS_RELEASE.md](docs/MACOS_RELEASE.md), a Windows one with
`scripts/release_windows.ps1`, as described in [docs/WINDOWS_RELEASE.md](docs/WINDOWS_RELEASE.md),
and a Linux one, unsigned, with `scripts/release-linux.sh`, as described in
[docs/LINUX_RELEASE.md](docs/LINUX_RELEASE.md).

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
  <img src="docs/sceptive/logo-on-white.png" alt="Sceptive" height="61">
</a>

Ony is developed by [**Sceptive LLC**](https://www.sceptive.com/). Sceptive helps organizations
and businesses strengthen their cyber resiliency with a global cyberdefense grid, post-quantum
cryptography and real-world security expertise.

| | |
|---|---|
| Email | [support@sceptive.com](mailto:support@sceptive.com) |
| LinkedIn | [linkedin.com/company/sceptive](https://www.linkedin.com/company/sceptive/) |
| Web | [sceptive.com](https://www.sceptive.com/) |
