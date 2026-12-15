# Ony security review: verdicts and fix plan

**Status (2026-12-15):** R1 to R4 are fixed on `fix/security-review`, each with tests (R3's
against TigerVNC from `scripts/vnc-test-server.sh`), and described in the README's Security
chapter. R5 to R14 are still to do. The review it answers (`/tmp/weaknesses.md`, a
static read of `main` at `a2c8681`) was checked claim by claim against the code. Its severities are
not all kept: one "high" does not hold with the ssh Ony runs, and some medium items are larger
than it says.

## Verdicts

| Review | Claim | Verdict | Severity here |
|---|---|---|---|
| 2.2 | Server prompts get stored key passphrases and other hops' passwords | **Holds**, and wider than the review says: a jump host can also get the target's password | **High** (R1) |
| 2.3 | Quoted macros in external tools break out of the shell quoting | **Holds**. An `IntApp` connection in a shared file names the tool to run, so the file picks both the tool and the values | **High** (R2) |
| 2.4 | VNC accepts VeNCrypt TLSPlain over anonymous TLS | **Holds**: the account password goes to whoever answers. The tunnelled X.509 check uses `127.0.0.1`, which fails closed (a bug, not a leak) | **High** (R3) |
| 2.1 | Concealed clipboard passwords reach RDP and VNC | **Holds**. RDP announces every clipboard change every 400 ms, in the background and behind the lock pane. VNC sends to a focused tab (on by default) | **High** (R4) |
| 3.1 | Web view: any URL scheme, credentials matched on the host alone, autofill on every page | **Holds**. Scheme and port are ignored for HTTP auth and autofill | Medium (R5) |
| 3.2 | SQL Server `Routing` leaves the SSH tunnel | **Holds**: the second connection is a direct TCP connection to the host the server names | Medium (R6) |
| 3.4a | The lock does nothing when the save before it fails | **Holds** (`lock.rs`, `lock_now`), and it fails open | Medium (R7) |
| 4.5 | Forged "host key changed" text makes Ony forget another host's key | **Holds**: the host is taken from the screen and never compared with the tab's own | Medium (R8) |
| 2.5 | A host or user starting with `-` becomes an ssh option | **Not exploitable** with OpenSSH 10.3 (tried: the lone destination only prints the usage text, and `user@-o…` is refused as "hostname contains invalid characters"). `--` is still cheap | Low (R9) |
| 3.5 | Unscrubbed C buffers, file modes, Linux runtime dir | **Hold**, all minor: `free(core->pass)` unzeroed, `memset` before `free` may be dropped, the password file keeps an old file's mode, `backups/` and the engine logs use the umask. The `/tmp/ony-<user>` fallback fails closed, because `set_permissions` on someone else's folder errors | Low (R10) |
| 4.1 | Argon2id runs more than once when a file opens | **Holds**: `accepts_master_password(DEFAULT_PASSWORD)` derives once more for every protected file, so each open and each wrong guess costs twice | Low (R11) |
| 3.3 | CSV formula injection, `SQLITE_OPEN_URI` | **Hold**, minor | Low (R12) |
| 3.4b | Keychain items without a biometric ACL | Already planned (ONY_SEC_PLAN, S4). Overstated: another program gets a Keychain prompt, not the item | Low (R13) |
| 4.3 | The entropy estimate rates `Password1!` at 65 bits | True, but deliberate: it is Forgiva's formula | Optional (R14) |
| 3.3 | `SHOW\t…` slips past the read-only check | **Does not hold**: the check reads the parser's printed statement, which has one space | none |
| 3.3 | SQL Server functions in a SELECT write | **Does not hold**: SQL Server functions cannot change data (as `readonly.rs` says). `OPENQUERY` to a linked server is the one way out; noted under R12 | none |
| 3.4c | `ONY_PASSWORD` gets past Touch ID | **Does not hold**: whoever sets the variable already has the password; the gate protects the store | none |
| 4.2 | Integer overflow in the pointer and the VNC update | **Does not hold**: VNC rectangles are 16-bit and checked by LibVNCClient. FreeRDP limits pointer sizes before the callback. A size check in `mrng_pointer_new` costs a line (R10) | none |
| 4.2 | LibVNCClient 0.9.15 is old | 0.9.15 is the current release. Watch its advisories | none |
| 4.4 | Screen-capture hiding, S3/S4 elsewhere than macOS | Known and documented limits | none |

## Plan, most severe first

Each item is a branch of its own (`fix/<area>-<what>`) with tests, as usual.

**R1. SSH: answer only prompts that ssh itself asks** (`ony-ssh/askpass.rs`, `ony-app/connect.rs`)
- Since OpenSSH 8.4, ssh puts `(user@host) ` in front of every keyboard-interactive prompt, which is
  the only kind a server writes. `classify` reads that prefix into a new `Prompt::Server { user, host, text }`.
- A server prompt never gets a key passphrase.
- A server prompt gets a stored password only when the prefix names the hop the password is for. A bare
  `Password:` from PAM then counts for that hop, not for "the only one owed".
- Without the prefix, `Enter passphrase for key '<path>'` comes from ssh itself. Even then it is
  answered only for an `IdentityFile` configured on the chain, or for one of ssh's default key names
  under `Auto`.
- Tests: the prompts as OpenSSH 10.3 writes them, captured from a test sshd with
  keyboard-interactive on; a forged passphrase prompt, a jump host asking for the target's password,
  and a target asking for a jump host's.

**R2. External tools: values never become shell text** (`ony-app/tools.rs`)
- Each macro becomes an environment variable (`ONY_HOST`, `ONY_USERNAME`, …), as `%Password%`
  already is.
- `substitute` follows the template's quoting and writes the reference the place needs:
  - on Unix, `"$ONY_HOST"` outside quotes, `$ONY_HOST` inside `"…"`, and `'"$ONY_HOST"'` inside `'…'`;
  - on Windows, `"!ONY_HOST!"` / `!ONY_HOST!`, read after cmd has parsed the line.
- Existing templates, quoted or not, keep working.
- Tests: the review's cases (`echo '%Name%'`, `"%Host%"` with `$(…)`, a line break on Windows),
  through the real shell like `a_tool_line_runs_with_its_values_as_text`.

**R3. VNC: no account password inside anonymous TLS** (`VNCCore.c`, `vnc_view.rs`)
- In `cb_get_credential`, refuse `rfbVeNCryptTLSPlain` the way `rfbVeNCryptPlain` already is, unless
  the connection goes through an SSH tunnel. The reason shown names the server's choice.
- The VNC password challenge (`TLSVNC`, `VncAuth`) stays allowed, as in every VNC client.
- Through a tunnel, keep the real host for the certificate check: a `verify_host` next to `host` in
  the engine config.
- Tests: an EngineTests-style server offering only TLSPlain is refused; X.509 through a tunnel is
  accepted for the right name.

**R4. Clipboard: concealed passwords stay on this Mac** (`ony-platform/clipboard.rs`, `rdp_view.rs`, `vnc_view.rs`)
- `kinds()` reports `concealed` when `org.nspasteboard.ConcealedType` or `TransientType` is present,
  as Ony's own copies and 1Password's are.
- RDP neither announces nor provides concealed contents; VNC skips them.
- RDP stops announcing while the window is locked, and announces again on unlock.
- Tests: the platform marker read, and the views' skip, with the test clipboard.

**R5. Web: the scheme and port count too** (`ony-web/lib.rs`, `mac.rs`, `win.rs`)
- `address()` takes `http` and `https` only.
- `Logon` keeps the scheme and port. Autofill and HTTP Basic, Digest and NTLM need
  `(scheme, host, port)` to match, and an `https` connection never sends credentials over `http`.
- Autofill runs until it has filled a form once per tab load, not on every later page of the host.
- Tests: `address` and the matching in `lib.rs`; the macOS view by hand.

**R6. SQL Server: no routing out of a tunnel** (`ony-db/sqlserver.rs`)
- Through a tunnel, `Error::Routing` ends the connection with a message that names the host.
- With "trust server certificate" on, routing is followed only to the same host.
- Test: unit-level, on the decision.

**R7. Lock: locks even when the save fails** (`ony-app/lock.rs`)
- When `save_now` fails, the document is serialised with its keys into memory and the window locks
  over those bytes, marked unsaved.
- Unlocking opens those bytes and shows the save error again, so nothing is lost and the file stays
  locked.
- Test: a read-only file with an unsaved change locks, unlocks, and is still dirty.

**R8. Changed host key: only for the tab's own host** (`ony-app/workspace.rs`)
- The host read from the screen must be the tab's target (`host`, or `[host]:port`). Otherwise the
  "forget" button is not offered.
- It is only offered when ssh ended before logging on (exit status 255, nothing typed yet).

**R9. ssh hardening** (`ony-ssh/command.rs`, `tunnel.rs`): `--` before the destination. Hosts and users
are checked on every hop, `Auto` included: no leading `-`, white space, commas or control
characters, and ports within 1–65535.

**R10. Small hardening**
- C: `explicit_bzero` (`SecureZeroMemory` on Windows) for `core->pass`, the VNC password and the
  gateway password; a size check in `mrng_pointer_new`.
- `save_password_file`: `set_permissions(0o600)` after opening.
- `backups/` with `create_private_dir`; the engine logs opened `0600`.
- Linux: the runtime fallback under `$HOME/.cache/ony/run` rather than `/tmp`.

**R11. One Argon2id run per open** (`ony-core/document.rs`): try the given password first, and
`DEFAULT_PASSWORD` only when none was given or it fails. The full-file encryption path passes on
the keys it derived.

**R12. Database odds and ends**
- An opt-in "Protect against spreadsheet formulas" for CSV/TSV export: a `'` before `= + - @`,
  tab and CR.
- Drop `SQLITE_OPEN_URI`.
- Note `OPENQUERY`/`OPENROWSET` under SQL Server in the read-only section of the docs.

**R13. Keychain access control** (S4's remaining item): data protection Keychain with
`SecAccessControl` (`.userPresence`), now that builds are signed with a team.

**R14. Optional:** a dictionary-aware strength warning shown beside the Forgiva figure, which stays
as it is.

R1–R4 are the ones a hostile server or a shared file can use without the person doing anything
unusual; they come first and are independent of each other. R5–R8 follow. R9–R14 can go in any order.
