# SMB file shares: the plan

Written 2026-12-21. Not started.

## What it is

- A new connection type, **SMB**, for Windows shares, Samba and NAS boxes (SMB 2 and 3).
- Opening one opens the **file manager tab** that SFTP uses: the share in the left pane, this
  computer in the right.
- Either pane can be switched to any SFTP or SMB connection of the file. So **SMB ↔ SFTP** is a
  copy between two panes, as SFTP ↔ SFTP is today, with the same queue, conflict questions,
  resume, safe writes, dragging and F5/F6.
- SMB ↔ this computer and SMB ↔ SMB come with it.
- No mounting: nothing appears in the Finder, Explorer or `/mnt`, and nothing is left behind
  when Ony quits.

## Why this fits what is there

The file manager does every copy through one interface, `ony_sftp::Place`
(`crates/ony-sftp/src/place.rs`). There are two implementations, `Local` and `Remote` (SFTP),
and `Transfers` copies between any two of them; server to server is not a separate case.

An `Smb` implementation of `Place` therefore gets every direction and every transfer rule at
once. The work is the place itself, the connection type, and making the panes accept a
connection that is not an ssh session.

## The library: `smb2`

[`smb2`](https://crates.io/crates/smb2), 0.44, MIT OR Apache-2.0, pure Rust, no C. What it
offers:

- SMB 2.x and 3.x.
- NTLM and Kerberos sign-in.
- Signing (HMAC-SHA256, AES-CMAC, AES-GMAC) and encryption (AES-128/256-CCM/GCM).
- It refuses a missing or wrong signature, and a guest session offered in place of the account
  you signed in as.
- Share listing through srvsvc.
- Streaming, pipelined reads and writes, with cancellation.
- Setting timestamps.
- It reports links (reparse points) as links.
- It maps the characters SMB forbids (`? * : < > \ | "`) the way macOS does.
- A file manager (Cmdr) uses it in production.

It is async on tokio or smol. tokio is already in Ony's build through `ony-db`, so it adds no
new runtime.

Rejected:

- **pavao**: binds Samba's `libsmbclient`, which is LGPL-3.0. That is outside the no-GPL-3 rule,
  and it is C to build on three systems.
- **`smb`** (smb-rs): also MIT and pure Rust, with QUIC and multichannel. Per the `smb2` author,
  it sends one read at a time; this is to be checked with our own measurement in step 2. It is
  kept as the fallback.
- **The system's own client** (`mount_smbfs`, `net use`, gvfs): different on each system, leaves
  mounts behind, and on Linux it needs privileges or a desktop session.

Before it is added: pin the exact version, as with GPUI. Check every transitive dependency's
licence (`cargo tree -e normal --prefix none` plus the licence fields); none may be GPL-3 or
LGPL-3. The addition is a `deps/…` pull request of its own.

## The design

### A new crate: `ony-smb`

- **`SmbPlace`** implements `Place`. Every method is blocking, as `Place` requires, and runs
  `smb2` on a small tokio runtime that the connection owns: one current-thread runtime on a
  thread of its own, with calls sent to it. The window's thread never waits on it.
- **One connection can see every share.** A path is `/<share>/<folder>/…`.
  - `roots()` lists the shares, minus the hidden ones (`IPC$`, `ADMIN$`, `C$`) unless asked for.
  - A connection with a share set starts in it (`home()`); without one it starts at the list.
  - Tree connections are opened per share as they are first used, and kept.
- **What each method maps to:**
  - `list`: streams the directory.
  - `stat`: query info.
  - `read(from)`: a streaming download starting at that offset.
  - `write`:
    - `New`: create, fail if it exists.
    - `Over`: overwrite.
    - `From(n)`: open the existing file and write on at `n`.
  - `checkpoint`: flush. `finish(sync)`: flush, then close.
  - `rename(replace)`: SMB2's rename with ReplaceIfExists.
  - `remove_file`, `remove_folder`, `make_folder`: one call each.
  - `set`: modification time only; `mode` is always `None` (no Unix permissions on SMB).
- **Errors.** NT status codes map onto `ony_sftp::Error`:
  - `OBJECT_NAME_NOT_FOUND` → `NotFound`
  - `ACCESS_DENIED` → `Denied`
  - `OBJECT_NAME_COLLISION` → `Exists`
  - a dropped connection → `Ended`
  - the rest → `Server { code, message }`
- **Names.**
  - `join` refuses what a share cannot hold, and `usable_name` offers the mapped form.
  - Shares are case-insensitive, while SFTP servers mostly are not. Copying `a.txt` and `A.txt`
    from SFTP into one SMB folder is a conflict, and is asked about like any other.
  - Links are listed as `Kind::Link` and never followed when copying, as on SFTP.
- **The same file.** `Error::Same` (the destination is the source, reached another way)
  compares server, share and path, case ignored.
- **Times.** SMB keeps 100 ns, `Entry::modified` keeps seconds. The "changed while it was
  copied" check compares at whole seconds on both sides.

### The connection file

Like the database protocols (see `ONY_FORMAT.md`), SMB is a new value of `Protocol`, `SMB`.
Released versions of Ony keep a protocol they do not know as text and show the connection as
unsupported (`ony_ssh::session::kind` → `Kind::Unsupported`). So a file with SMB connections
still opens in older releases, and saving it there keeps them; step 3 tests this against
v0.1.2-beta's code. The file stays `ony: 1`.

| Attribute | Meaning | Default |
|---|---|---|
| `Hostname`, `Port` | The server | port 445 |
| `Username`, `Domain`, `Password` | Existing mRemoteNG attributes, as RDP uses them | none |
| `OnySmbShare` | The share to start in | none: the list of shares |
| `OnySmbFolder` | The folder in it to start in | the share's top |
| `OnySmbEncrypt` | `require`, `prefer` or `off`; anything else reads as the default | `require` |

Each has its `Inherit…` partner, so a folder of NAS connections can set them once.

Password managers work unchanged: they fill `Username` and `Password`, whatever the protocol.

### Security

- **Signing is always required.** `smb2` refuses an unsigned or wrongly signed answer, and Ony
  offers no way round it.
- **Guest sessions are refused.** A server that quietly signs you in as a guest instead of your
  account is an error, not a connection.
- **Encryption is required by default** (`OnySmbEncrypt: require`). A server that cannot
  encrypt (SMB 2, many home NAS boxes, older Samba) is refused, and the pane says why, with the
  setting to change for that connection or its folder. With `prefer`, a share reached without
  encryption says so in the pane for as long as it is open.
- **What SMB cannot protect.** With NTLM, the client does not authenticate the server. Anyone
  you connect to receives an NTLMv2 response, which can be attacked offline to recover the
  password. This is a property of the protocol, not of the library:
  - The editor says it next to the password.
  - Kerberos, where there is a domain, removes it; it follows in step 7.
  - Ony never connects to an SMB server the person did not name. A link found in a share, or a
    DFS referral to another server, is not followed to a server that was not named, unless the
    connection allows it.
- Names from the server go through `Name::new`, as SFTP's do: no `..`, no `/`, no NUL.
- No SMB 1.

### In the app

- **Editor:** SMB in the protocol list, with Share (and a *List shares…* button that signs in
  and offers the list), Folder, Domain and Encryption.
- **Quick Connect:**
  - `smb://[domain;]user@host[/share[/folder]]`, and `\\host\share` as typed in Windows.
  - Port 445 points to SMB.
  - SMB is added to `quick_connect::PROTOCOLS` and to `default_port`.
- **Opening:** `open_tab` sends SMB to `Body::Files`, as `sftp && Kind::Ssh` does today.
  `ony_ssh::session::kind` gets `Kind::Smb`.
- **The panes** (`files_view.rs`, `files_work.rs`) hold an `Arc<Session>` and a `Link` from
  `ony-ssh` today. That becomes a small enum of what keeps a pane on a server: an ssh session,
  or an SMB connection. Each says whether it is alive, how to stop it, and what went wrong.
  - Signing in runs off the window's thread, as `log_on` does.
  - A missing password is asked in the pane's question bar.
  - The pane's place chooser lists the SMB connections next to the SFTP ones.
- **Locking** hides the panes, and running transfers go on, as with SFTP.
- **Network scan:** SMB is one of the protocols Quick Connect's scan asks about, on port 445,
  since the scan uses `quick_connect::PROTOCOLS` and `default_port`.
  - As with every other protocol, it opens a TCP connection and closes it; nothing is sent.
  - The connections found are named from reverse DNS, like those of every protocol but RDP.
  - The README's port list gets SMB 445.
- All new text goes through `t("Ony.Files.Smb.…")` and `t("Ony.Editor.Smb…")`, in
  `resources/en.lproj/Ony.strings` only.

## Testing

- **Unit:** path ↔ share mapping, the status-code mapping, name checks, the time rounding, and
  the same-file rule.
- **Against Samba in Docker** (test servers only; Samba is not linked or shipped).
  `scripts/smb-test-server.sh` starts:
  - a share requiring encryption,
  - one that only signs,
  - a guest-only share (to be refused),
  - a share holding hostile names, made inside the container: `..`-like names, names ending in
    a space, the mapped characters, very long names.
  The tests in `crates/ony-smb/tests/samba.rs` are skipped, with a note, when the server is not
  running. Like the Passbolt and Vaultwarden servers, it is stopped and removed when the work
  is done.
- **Transfers:** `ony-sftp`'s transfer tests run again with an SMB place on one or both sides:
  - Samba ↔ the Rust SFTP test server, both directions;
  - resume after the connection is dropped (`docker pause` / `kill` in the middle);
  - conflicts, including the case-only collision;
  - a move that keeps the original when it changed.
- **GPUI view tests** in `files_tests.rs`:
  - an in-memory `Place` that stands in for SMB: a pane switched to it, F5 to an SFTP pane,
    losing it in the middle;
  - the editor's fields;
  - Quick Connect's `smb://` and `\\host\share`.
- **Speed:** a 1 GB file and a folder of 10,000 small files, SMB → SFTP and back, measured on
  this Mac against `smb2`'s own numbers.
- **By hand, before the pull request that makes it reachable:** macOS's own file sharing, a
  Windows share, and a NAS.

## In order

Each step is a branch and pull request of its own, and leaves Ony working.

1. **`deps/smb2`**: the pinned crate and the licence check. Nothing changes on screen.
2. **`feat/smb-engine`**: `ony-smb` with `SmbPlace`, its runtime and errors, the Samba test
   server and its tests. Measure `smb2` against `smb` here.
3. **`feat/smb-connection`**: `Protocol: SMB` and its attributes in `ony-core` and
   `ONY_FORMAT.md`, the editor, default port, Quick Connect, the network scan on port 445, and
   the test that older releases keep such files. Opening one says "not yet" until step 4.
4. **`feat/smb-panes`**: the panes' link made protocol-neutral, SMB in the pane chooser, shares
   as roots. **SMB browsing, and SMB ↔ SFTP and every other direction, work from here.**
5. **`test/smb-transfers`**: the transfer suite with SMB on either side, drops and resume, and
   the speed figures.
6. **`docs/smb`**: README (protocols, the comparison table), `ONY_DEVPLAN.md`, and the Linux
   and Windows notes.
7. Later: Kerberos sign-in, DFS across servers.

## Risks

- **The NTLM response goes to whoever answers** (see Security). Said in the editor; Kerberos
  later.
- **Old servers that speak only SMB 1** cannot be reached. The pane says so rather than
  failing vaguely.
- **NAS boxes without SMB 3 encryption** are refused by default. The pane says why and names
  the setting (`prefer`), so the fix is one change, made knowingly.
- **`smb2` is young** (0.x, one main author). Pinned, wrapped behind `Place` so it can be
  replaced, with `smb` as the fallback.
- **Two runtimes' worth of threads** if each connection has its own runtime. Watched in the
  memory figure the README gives (about 70 MB with four sessions open).
- **Windows** shares from Windows itself work without any of the system's SMB client; nothing
  is mapped as a drive.

## Decided

On 2026-12-21:

1. **Encryption is required by default.** `prefer` and `off` are a setting of the connection or
   its folder, and a share reached without encryption says so.
2. **One connection browses every share of the server.** The shares are the top level of the
   pane, and `OnySmbShare` is only where it starts.
3. **Kerberos comes later** (step 7). The first release signs in with NTLM.
4. **SMB is in the network scan** from the step that adds the connection type (step 3), on
   port 445.

## As built

Steps 1 to 6 were built together, on 2026-12-22. What changed from the design above:

- **The runtime:** each connection has a Tokio runtime of its own, multi-threaded with one
  worker, so `smb2`'s background reader keeps running while a pane's thread waits on it.
- **List shares…** signs in with the connection as the editor has it, lists the shares (the
  `$` ones left out) as buttons under the field, and one pressed becomes `OnySmbShare`.
  Without a host or a password it says which to fill in, and keeps nothing.
- **An unencrypted share** opened with `prefer` is named in the pane's footer, *Not encrypted:
  share*, rather than in a bar of its own.
- **A password the file lacks** is asked in the tab's question bar, as ssh's questions are.
- **The GPUI tests run against Samba**, not an in-memory place: `files_tests.rs` opens an SMB
  tab, copies both ways with this computer, shows the shares above the start folder, and asks
  for a missing password. Like the Samba tests, they are skipped without the server. The other
  editor's fields have no view test; the `.ony` round trip and the v0.1.2-beta check cover
  the attributes, and `the_editor_lists_an_smb_servers_shares_and_one_picked_is_the_share`
  covers List shares.
- **Drops:** `a_copy_cut_off_by_the_server_goes_on_where_it_was` kills the `smbd` process of
  its own connection (a `drop` share no other test uses) after 20 of 120 MB. The job ends as
  lost with the `.ony-part` kept, and the try again on a new connection carries under 110 MB
  and gives the whole file.
- **Speed**, on this Mac against Samba 4.23 in Docker, 256 MiB and 2,000 files of 4 KB:

  | | Up | Down |
  |---|---|---|
  | Samba's default (`strict sync = yes`) | 38 MB/s, 31 files/s | 830 MB/s, 2,400 files/s |
  | `strict sync = no` | 614 MB/s, 1,100 files/s | 833 MB/s, 2,200 files/s |

  Ony flushes each file before renaming it into place, and with `strict sync` Samba turns a
  flush into an fsync, which Docker's disk on a Mac makes slow. On a NAS, uploads go as fast
  as its disk syncs. The 1 GB and 10,000-file runs of the plan were not made; these two are
  enough to show where the time goes.
- **Not yet tried by hand:** macOS's own file sharing, a Windows share and a NAS; the Linux and
  Windows builds.
