# SFTP file manager: the plan

Written and approved on 2026-12-15, with the changes under [Decided](#decided). All six steps are
written. Still to do: the checks on Linux and macOS, and a run of the OculiX suite.

## What it is

"Transfer files (SFTP)" opened OpenSSH's `sftp` command line in a terminal tab. Since step 4 it
opens a file manager in the manner of Norton Commander instead: two panes side by side, worked
from the keyboard, with copying from one pane to the other.

```
┌ [web-1 ▾] /var/www/site ───────────┬ [This computer ▾] C:\Users\me\site ─┐
│ Name ▲            Size  Modified   │ Name ▲            Size  Modified     │
│ ..                                 │ ..                                   │
│ assets           <DIR>  12-14 09:12│ assets           <DIR>  12-01 17:40  │
│ index.html       4.1 K  12-14 09:10│ index.html       3.9 K  12-01 17:38  │
│▌robots.txt         68   11-02 11:00│ notes.txt        1.2 K  12-10 08:15  │
├────────────────────────────────────┼──────────────────────────────────────┤
│ 2 of 14 selected, 4.2 K            │ 9 items                              │
├────────────────────────────────────┴──────────────────────────────────────┤
│ Copying assets/logo.png  web-1 → This computer   62%  8.1 MB/s  [Cancel]  │
├───────────────────────────────────────────────────────────────────────────┤
│ 5 Copy   6 Move   7 New folder   8 Delete   9 Menu   10 Close             │
└───────────────────────────────────────────────────────────────────────────┘
```

Each pane shows **either this computer or any SSH connection in the file**, chosen in the
pane's header. Copying therefore works in every direction: upload, download, between two
folders of one place, and **from one server to another**.

Not in this plan: viewing or editing files, changing permissions, FTP, SCP or cloud storage,
keeping folders synchronised, archives opened as folders, and Norton's command line (SFTP has no
shell to run it in; an SSH tab does).

## Keys

| Key | Does |
|---|---|
| Ctrl-Left / Ctrl-Right | the left / right pane |
| Up, Down, Page Up/Down, Home, End | move the cursor |
| Return | open a folder |
| Backspace | the parent folder |
| Insert, Space | select and move down |
| `+`, `-`, `*` | select by pattern, unselect by pattern, invert |
| letters | jump to the name that starts with them; Esc ends it |
| F5 / F6 | copy / move to the other pane (F6 within one folder renames) |
| Shift-F6 | rename, whatever the other pane shows |
| Alt-1, Alt-2, … / Alt-0 | answer a transfer's question / for all like it |
| F7 / F8, Delete | new folder / delete |
| F9 | the menu: sort, hidden files, go to a folder, copy path |
| F10 | close the tab |
| Alt-F1 / Alt-F2 | choose what the left / right pane shows |
| Ctrl-R | read the folder again, or reconnect a pane that lost its server |
| Ctrl-U | swap the panes |

Everything is also on the mouse: the bar at the bottom is made of buttons, rows have a context
menu, and column headers sort. Macs often send media keys for F1 to F12, so there the bar, the
menu and Cmd combinations do the same. macOS also uses Ctrl-Left and Ctrl-Right to change
Spaces unless that is turned off, so Cmd-Left and Cmd-Right change panes there too.

Tab is left alone: Tab twice opens the connection switcher here as everywhere else.

## How it connects

**The system's `ssh` stays.** Ony runs `ssh … -s <host> sftp` and speaks the SFTP protocol over
its standard input and output, which is how the `sftp` command itself works. So everything
`ony-ssh` already does applies unchanged: keys, the agent, jump hosts, Ony's known_hosts, the
host-key questions, and passwords answered through askpass. There is no terminal in between.

A library with its own SSH (`russh`, or `ssh2` on libssh2) would need all of that done again,
and would not follow the person's `~/.ssh/config`.

**The SFTP protocol is written in Ony**, version 3, which is what OpenSSH speaks: about 20 kinds
of message. The alternatives on crates.io are `openssh-sftp-client` 0.15.12 (MIT) and
`russh-sftp` 4.0.0 (Apache-2.0). Both are asynchronous, while `ony-ssh` uses plain threads, and
neither does the part that takes the work: the transfers, conflicts and path checks below. I
looked at their descriptions, not their code.

## The design

### A new crate: `ony-sftp`

No GPUI in it, so all of it is tested without a window.

- **`protocol`**: messages to bytes and back. Lengths from the server are checked before
  anything is allocated.
- **`session`**: one `ssh` process and its SFTP channel. Requests carry ids, so many are under
  way at once; without that, a transfer is limited to one block per round trip. It uses the
  OpenSSH extensions the server offers: `posix-rename` and `fsync`.
- **`place`**: one interface over this computer and a session (list, stat, read, write, make a
  folder, rename, remove, permissions). Copying is written once, between two places, so
  server to server is not a special case.
- **`transfer`**: the queue, on its own thread. It reports progress over a channel, as
  `ony-db` does with rows.

Listing uses one session per pane and transfers use another, so browsing stays quick during a
large copy. The second is opened at the first transfer and may ask for a one-time code again.

### Server to server

The data passes **through this computer's memory**: read from one server, written to the other,
with a fixed limit on what is held (a few MB). Nothing is written to this computer's disk.

- The servers do not need to reach or trust each other, and may be behind different jump hosts.
- No credentials or agent are forwarded to either server.
- The cost is speed: it is limited by this computer's connection, down and up. The status line
  says "through this computer", so the speed is no surprise.

Copying directly between the servers would need an account for one on the other, so it is left
out. A **move within one server** is a rename and moves no data. A copy within one server also
goes through this computer in this plan.

### Transfers that do not lose data

- **A file is written beside its destination** as `.<name>.<number>.ony-part` and renamed when
  complete, so an interrupted copy never leaves half a file under the real name. The number is
  made from the source, its size and its date. If the folder allows no new file but the existing
  one is writable, Ony asks before writing over it directly.
- **A name that already exists is a question**: Replace, Skip, Keep both, or Cancel, with both
  sizes and dates, and "for all".
- **A move deletes the original only** once the copy is complete and its size matches.
- **An interrupted copy can be resumed** from its `.ony-part`, when the source's size and date
  are unchanged. Every 32 MB is flushed to the disk, and a resumed copy goes back past the last
  flush and compares a piece first: after a crash, what came later can be length without
  contents. So a copy that lost the line before about 36 MB starts again.
- **One file reached by two connections is recognised** before a move would replace it with its
  own copy and then delete the original.
- One file that fails does not stop the rest; the failures are listed at the end, with Retry.
- Times and permissions are kept where the destination has them. Windows has no Unix
  permissions, so an upload from Windows gets the server's defaults.

### Names from a server are not trusted

- A name with `/` or a NUL, or that is `.` or `..`, is refused, so a server cannot make a
  download write outside the chosen folder.
- On Windows, names it cannot hold (`a\b`, `a:b`, `CON`, a trailing dot) are asked about, with a safe
  name offered.
- **Symbolic links are not followed** in a recursive copy or delete. A copy says which links it
  skipped; a delete removes the link, never what it points to.
- Names that are not UTF-8 are shown as best they can be, and their original bytes are used
  in requests.

### In the app

- **`crates/ony-app/src/files_view.rs`**: the tab, with a new `Body::Files`; what a pane lists,
  its order and its marks are in `files_list.rs`, without GPUI. The lists use GPUI's
  `uniform_list`, which draws only the rows on screen. (Not gpui-component's `DataTable`, as first
  planned: it has a selection and keys of its own, which the cursor and the marks would fight.)
- **`crates/ony-app/src/files_work.rs`**: what is under way, in a strip under the panes: progress,
  questions and failures. They are not dialogs, because they come when they come, and browsing
  goes on meanwhile; a tab that waits for an answer says so in its title. For the same reason
  they are answered with Alt and a number, not with plain keys.
- **The same entry point**: "Transfer files (SFTP)" and tabs saved as SFTP open it, so saved
  sessions still work. The left pane is the connection and the right is this computer. The last
  folders are kept in the preferences, not in the connection file.
- **Questions from ssh** use the bar that SSH tabs have. With two servers in one tab, each
  question also says which connection it is for.
- **A changed host key** offers to forget the old one, per pane. Today that is read from the
  terminal's text; here it comes from ssh's error output.
- **Closing** a tab or window with a transfer running asks first, and so does connecting such a
  tab again. Deleting its connection from the file leaves the tab open.
- **Locking the file** hides the panes; running transfers continue, as other sessions do. The file
  is read anew when it is unlocked, so all tabs then find their connections again by id.
- **Deleting** always asks, with the number of items. Deletion on this computer is permanent
  too, and the question says so.
- **Dragging** (`files_drag.rs`) copies: between the panes, and from the system's file manager into
  a pane. A drop on a folder's row, or on `..`, goes into that folder, also within one pane. A drag
  from a marked row takes all that is marked, from another row only that one. There is no dialog
  as with F5; what is in the way is asked about the same. Dragging out of Ony to other programs
  is not included.
- All text goes through `t("Ony.Files.…")`: English first, other languages fall back to it.

## Testing

- **Unit**: every message both ways, cut-off and oversized messages, name checks, patterns,
  sorting, the conflict choices.
- **A small SFTP server in the tests**, written in Rust, working on a temporary folder. It can
  be told to drop the connection, fill the disk, refuse a rename or send hostile names. It runs
  on all three systems; Windows has the OpenSSH client but often no server.
- **Against real `sshd`**, in the style of `ony-ssh/tests/sshd.rs`: a key with a passphrase, a
  jump host, and a copy between two servers. Skipped, with a note, where there is no `sshd`.
- **GPUI view tests**: Ctrl-Left and Ctrl-Right, selection, F5 with a conflict, a pane
  that loses its server, closing during a copy.
- **OculiX**: one suite under `tests/gui/`: browse, upload, download, server to server.
  `AGENTS.md` asks for one with every phase.
- `scripts/build.sh --test` passes before each step is proposed.

## In order

Each step is a branch and pull request of its own, and leaves Ony working.

1. **`feat/sftp-engine`**: `ony-sftp`'s protocol, session and places, the `ssh -s` command in
   `ony-ssh`, and the test server. Nothing changes on screen.
2. **`feat/sftp-transfers`**: the queue, with conflicts, resume, safe writes and server to
   server, all tested without a window.
3. **`feat/sftp-panes`**: the tab with two panes: browsing, selecting, new folder, rename,
   delete, choosing each pane's place, and the keys. Not yet reachable from the menu.
4. **`feat/sftp-manager`**: F5 and F6 with progress and questions, then the menu entry and
   saved tabs switch over. **The request is met here**, and the `sftp` command is removed.
5. **`feat/sftp-drag`**: dragging between panes and from the system's file manager.
6. **`test/sftp-gui`**: the OculiX suite, and `ONY_DEVPLAN.md`, the README and the Linux
   packaging notes (which check for `sftp`) updated.

## Risks

- **`ssh -s` over pipes on Windows**: checked on 2026-12-15 against an OpenSSH 8.9 server, and it
  works. **Sending is slow there**: Windows' `ssh.exe` takes about 14 MB/s from a plain pipe,
  whatever writes to it, so Ony uploads at 12 MB/s on a machine where it downloads at 129 MB/s
  and `sftp.exe` uploads at 65. Server to server is an upload too. `sftp.exe` seems to pass its
  pipes in a way of Win32-OpenSSH's own, which is not documented. Left as it is.
- **The person's `~/.ssh/config`** can contain settings that break an SFTP channel
  (`RemoteCommand`, forwarded ports). Ony turns them off on its command line, as `sftp` does.
- **Servers without SFTP**, or whose login script prints text, break the protocol's first
  message. The pane then shows what the server sent instead of a protocol error.
- **Very large folders** (100,000 entries): the list fills as it is read, and can be stopped.

## Decided

On 2026-12-15:

1. **The `sftp` command line is removed**, at step 4.
2. **Ctrl-Left and Ctrl-Right change panes**, not Tab, which keeps its meaning in the rest of
   the window.
3. **Server to server goes through this computer only.**
4. **Drag and drop is included. Viewing, editing and changing permissions are not.** A copy
   still keeps a file's permissions where the destination has them.
