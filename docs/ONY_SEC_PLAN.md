# Ony security plan

**Status (2026-12-15).** The seven changes this plan began with, and the four high-severity
fixes from the security review of 2026-12-15 (SSH logon questions, external tool macros, VNC
TLSPlain, passwords on the clipboard), are done and described in the README's Security
chapter. How the file is encrypted and signed (Argon2id, the per-value keys, the `integrity`
line) is in [ONY_FORMAT.md](ONY_FORMAT.md).

What is left:

- **The Keychain's own access rule for Touch ID.** Touch ID is a check in Ony: another program
  running as the person can still ask the Keychain for the master password, and the Keychain
  then asks the person. Putting the item in the data protection Keychain with a
  `SecAccessControl` (`.userPresence`) makes the Keychain itself require Touch ID, an Apple
  Watch or the Mac's password. That needs a signed build with a team, which Ony now has
  (Developer ID, team GBWF586RFG).
- **Locking on screen lock off macOS.** Linux and Windows do not tell Ony that the screen locked;
  only idle time and sleep lock a file there.
- **Touch ID off macOS.** Windows Hello is not planned yet.
- **Remembering a database's certificate beyond PostgreSQL.** Only PostgreSQL remembers the
  first certificate it trusts and refuses another. Doing the same elsewhere means changing the
  driver, which is not planned for now (2026-12-15):
  - **SQL Server** (tiberius 0.13). "Trust the server's certificate" turns on tiberius's own
    verifier, which accepts any certificate and does not check the handshake's signatures
    either. Ony cannot hook in its own verifier, and watching the bytes from outside would not
    help: without the signature check, an impostor can show the real server's certificate.
    It needs a verifier hook in tiberius (upstream or a vendored copy).
  - **MySQL/MariaDB** (mysql 28.0.4). The driver offers only "accept invalid certificates" and
    "skip the host name" switches, with no verifier hook; and over TLS 1.3 the certificate is
    encrypted, so it cannot be read off the connection either. It needs a hook in the driver:
    about 30 lines in `src/io/tls/rustls_io.rs`, upstream or a vendored copy (MIT/Apache-2.0).
  - **Oracle** (oracledb 26.0.0-beta.6). Nothing is accepted blindly: the driver always checks
    the certificate and its host name, against the Mozilla roots bundled with it (not the
    system's certificates), so the editor does not offer "trust" for Oracle. The flip side is
    that a server with a self-signed or private-CA certificate cannot be reached over TLS
    (only a wallet's certificates are added to the roots). Remembering a certificate there
    would mean a verifier hook in Oracle's driver, which is still a beta.

## From the security review

What the review of 2026-12-15 found that is still open, most severe first. Each is a branch of
its own with tests.

**Medium**

- **Web tabs: the scheme and port count too** (`ony-web`). `address()` takes `http` and `https`
  only. Autofill and HTTP Basic, Digest and NTLM answer only when scheme, host and port all
  match the connection's, so an `https` connection never sends its credentials over `http`.
  Autofill fills the logon form once per page load, not every later page of the host (a "new
  user" form would get the admin's password).
- **SQL Server: no redirect out of a tunnel** (`ony-db/sqlserver.rs`). A `Routing` answer makes
  Ony connect directly to the host the server names, outside the SSH tunnel. Through a tunnel
  it ends the connection, naming the host; with "trust the server's certificate" it is followed
  only to the same host.
- **Lock even when the save fails** (`ony-app/lock.rs`). A failed save leaves the window
  unlocked. It should lock over the unsaved document, serialised with its keys in memory, and
  unlocking should bring it back still unsaved, with the save error.
- **Changed host key: only for the tab's own host** (`ony-app/workspace.rs`). The host is read
  from the terminal's text, which a server can print. Offer "forget the old key" only when that
  host is the tab's target and ssh ended before logging on.

**Low**

- **ssh arguments.** `--` before the destination, and every hop's host and user checked (no
  leading `-`, white space, commas or control characters; ports 1 to 65535). OpenSSH 10.3 already
  refuses the cases tried, so this is defence in depth.
- **Small hardening.** `explicit_bzero` (`SecureZeroMemory` on Windows) for the RDP, gateway and
  VNC passwords in the C engines, and a size check in `mrng_pointer_new`; the master-password
  file set to `0600` even when it replaces an existing file; `backups/` made private; the
  engines' logs opened `0600`; on Linux, the runtime folder under `$HOME/.cache/ony/run` rather
  than `/tmp`.
- **One Argon2id run per open** (`ony-core/document.rs`). A protected file derives its key twice
  on every open and every wrong guess, once for the built-in password; try the given password
  first.
- **Databases.** An opt-in guard against spreadsheet formulas in CSV/TSV export (a `'` before
  `= + - @`, tab and CR); drop `SQLITE_OPEN_URI`; say in the docs that a SQL Server read-only
  connection cannot stop `OPENQUERY`/`OPENROWSET` to a linked server.
- **Optional:** a dictionary-aware strength warning beside the master password's entropy
  figure, which keeps Forgiva's formula.

## Known limits

Nothing is planned for these:

- **ScreenCaptureKit.** On macOS 15 and later, screen-sharing tools built on it can capture a
  window kept out of capture (`NSWindow.sharingType = .none`); screenshots and older capture
  paths still leave it out.
- **An older signed copy.** Putting back an older copy of the file, signed in its day, is not
  noticed: a signature cannot tell it from the real thing. Ony's own backups are such copies.
