# Terminal tabs and split panes: the plan

Written 2026-12-21. Built on 2026-12-21 (branch `feat/term-split`): see
[As built](#as-built) for where the build differs from this plan.

## What it is

Inside a terminal tab (the local shell, an SSH connection, an external tool), Ony can
add:

- **New Tab**: another tab nested under that tab, in a second row of tabs below the window's.
  It runs the same thing again: another local shell, or another login to the same connection.
- **Split Left, Split Right, Split Up, Split Down**: the focused terminal gives half its space to
  a new one on that side, running the same thing. A split can be split again, in any direction,
  so any arrangement of rows and columns can be built.

Each nested tab has its own arrangement of splits. The window's tab keeps its place in the
window's tab bar and panels; the nested tabs and splits live inside it. The nested tab bar
shows once there are two nested tabs.

Only terminals split. RDP, VNC, web, database and file manager tabs are unchanged.

## How a terminal tab is built today

- A window's tab is an `OpenTab` (`crates/ony-app/src/workspace.rs`). Its `body` is
  `Body::Terminal(Entity<TerminalView>)`, which is one terminal.
- What belongs to the session sits on the `OpenTab`, so there is one of each per tab:
  - the askpass broker (`_started`), kept as long as the session is;
  - the changed host key (`host_key_changed`);
  - the settings it started with (`settings`, `stale`);
  - reconnecting.
- ssh's questions arrive as `(Ask, tab id)` on `Workspace::asks` and show in the tab's bar.
- `TerminalView` (`terminal_view.rs`) owns one `ony_term::Session` (a pseudo-terminal running
  the command), draws its grid on Alacritty's engine, and resizes the pseudo-terminal from the
  space it is given. Several can be drawn side by side as they are.
- Ony's ssh does not share connections (no `ControlMaster`). So a second terminal on an SSH
  connection is a second login: a password is asked again, or the password manager is read
  again, and a host-key question can come again.
- Open tabs are restored from the preferences (`SavedSessions` / `SavedItem` in `prefs.rs`),
  not from the `.ony` file. `SavedItem` is read without `deny_unknown_fields`, so a field that
  older releases do not know is ignored by them.

## The design

### The arrangement: a tree, without GPUI (`crates/ony-term/src/layout.rs`)

```text
Layout = Pane(id)
       | Split { axis: Row | Column, ratio: 0.0..1.0, first: Layout, second: Layout }
```

The operations:

- `split(pane, side, new)` puts `new` to the left, right, top or bottom of `pane`, at half its
  size. Left and Up put the new pane first, Right and Down put it second.
- `close(pane)`: its sibling takes its space, and a split left with one child disappears.
- `neighbour(pane, side)`: the pane next to it on that side, nearest to its middle, for moving
  the focus with the keyboard.
- `resize(divider, ratio)`, clamped so that no pane is smaller than 20 columns or 5 rows.
- Turning the tree into rectangles, for a given size, and into text for the preferences and
  back.

It is plain Rust, so all of it is tested without a window.

### The view: `TerminalDeck` (`crates/ony-app/src/terminal_deck.rs`)

`Body::Terminal` holds a `TerminalDeck` in place of a single `TerminalView`. A deck holds:

- its **nested tabs**, each a `Layout` and the pane focused in it;
- its **panes**, each a `TerminalView` plus what today sits on the `OpenTab` for its session:
  the askpass broker, the changed host key, whether it ended, and reconnecting;
- **what a new pane runs**: the tab's `Source` and `Kind`. A local shell starts
  `shell_command()`. A connection goes through `connect::start` again, after `with_vault`
  where it reads a password manager. A tool runs its command line again.

The changes this needs:

- **ssh's questions** are routed to `(tab, pane)`. A question shows in its pane's own bar, so
  it is clear which login asks. A pane waiting for an answer has a mark in its nested tab's
  label, and the window's tab says so, as it does today.
- **A changed host key, an ended session and Ctrl-R** act on the focused pane.
- **The tab's title** is the focused pane's title, and each nested tab's label is its own
  focused pane's title.
- **The focused pane** has an accent border, and clicking a pane focuses it. Keys go only to
  the focused pane.
- **Dividers** are 4 px, with a resize cursor, and can be dragged. A double-click evens out the
  split.
- **The nested tab bar** appears once there are two nested tabs, under the window's tab bar. It uses the same `TabBar`, at `xsmall` size, with a close button on each
  tab and a **+** at its end.
- **The settings fingerprint** stays per window tab: an edited connection offers to reconnect
  every pane of that tab.

### Commands and keys

| Command | Where | Default keys |
|---|---|---|
| New Tab | tab menu, terminal menu, Shell menu | ⌘T · Ctrl-Shift-T |
| Split Right | same | ⌘D · Ctrl-Shift-D |
| Split Down | same | ⌘⇧D · Ctrl-Shift-E |
| Split Left, Split Up | same | none |
| Focus the pane left, right, up or down | Shell menu | ⌥⌘ arrows · Ctrl-Alt arrows |
| Next and previous nested tab | Shell menu | ⌃Tab and ⌃⇧Tab inside a deck |
| Close Pane | terminal menu | the Close Tab shortcut |

- They go through `shortcuts.rs`, so Settings can change them, and they are seen before the
  terminal sees the key, as Ctrl-W is.
- On Linux and Windows the defaults add Shift: Ctrl-T and Ctrl-D belong to the shell
  (transposing characters, end of input).
- **The Close Tab shortcut** closes the focused pane, then the nested tab once its last pane
  is closed, then the window's tab once its last nested tab is closed. Closing asks first when
  what closes has a running session, as closing a tab does today, with the number of sessions.
- **The tab switcher** (Tab Tab) still lists window tabs. Listing nested tabs too is left for
  later.

### Restoring

- `SavedItem` gets one optional field, `layout`, written only for a tab with more than one
  pane. It holds the nested tabs, their trees with ratios, and which pane had the focus.
- Each pane starts its own session when the window comes back.
- Older releases ignore the field and restore one terminal, as they do now. The newer release
  reads older preferences, with no `layout`, as one pane.
- Nothing goes into the `.ony` file, so the file format is unchanged.

### Security and resources

- **Every pane is a session of its own.** Locking the window hides every pane, and the
  sessions go on running, as they do now.
- **Passwords read from a password manager** are let go once each pane's connection has
  started, as for a single tab.
- **Input is never sent to more than one pane.** Typing into several servers at once is not
  part of this plan.
- **Each pane keeps its own scrollback.** At most 16 panes per window tab, so that a held-down
  shortcut cannot start a hundred logins. The memory figure the README gives is measured again
  with a 2 × 2 split.

## Testing

- **Unit** (`ony-term`, `layout.rs`):
  - splitting in each of the four directions, splits inside splits, closing in every position;
  - neighbours in every direction, in uneven trees;
  - the size limits when splitting and resizing;
  - the text round trip, and text from a newer release that has kinds of node this one lacks
    (read as one pane).
- **GPUI tests** (`ui_tests.rs`, with a local shell that runs `/bin/cat`, so nothing connects
  anywhere):
  - each split direction puts the new pane on the right side, and the focus moves to it;
  - keys reach the focused pane only;
  - Close Pane gives the space back;
  - the last pane closes the nested tab, and the last nested tab closes the window's tab;
  - closing asks when sessions run, with the right count;
  - New Tab shows the nested tab bar, and ⌃Tab moves between nested tabs;
  - an askpass question goes to the pane that asked;
  - Ctrl-R reconnects only the ended pane;
  - restoring brings the same layout back, and preferences with no `layout` give one pane;
  - the pane limit.
- **Break and restore:** each new test is shown failing with the change undone.
- **By hand, on a Mac, before the pull request that makes it reachable:**
  - an SSH connection with a password, then one with a key and a jump host, split four ways;
  - resizing with `htop` or `vim` running in the panes;
  - Touch ID and the lock with several panes open.

## In order

Each step is a branch and pull request of its own, and leaves Ony working.

1. **`feat/term-layout`**: the `Layout` tree and its tests. Nothing changes on screen.
2. **`feat/term-deck`**: `Body::Terminal` holds a deck with one nested tab and one pane. The
   session's state moves from `OpenTab` to the pane, and ssh's questions are routed by pane.
   **Nothing changes on screen**, and every existing test still passes. This is the risky
   step, kept apart from new features.
3. **`feat/term-split`**: the four splits, the dividers, the focus and the keys, Close Pane,
   and the menu items.
4. **`feat/term-tabs`**: New Tab, the nested tab bar, ⌃Tab, and closing nested tabs.
5. **`feat/term-restore`**: the `layout` field in the preferences, and the compatibility tests
   in both directions.
6. **`docs/term-split`**: README (the SSH and terminal section, the shortcuts), `ONY_DEVPLAN.md`,
   and the new strings in `Ony.strings`.

## Decided

On 2026-12-21:

1. **New Tab** adds a nested row of tabs inside the shell's tab, not a window tab next to it.
2. **The nested tab bar** shows only once there are two nested tabs, so nothing changes for
   anyone who never opens a second one.
3. **A new SSH pane logs in again**, asking for the password or reading the password manager
   again. Sharing one ssh connection between panes (`ControlMaster`) may come later, as a
   setting.
4. **Typing into every pane at once** is not part of this plan.
5. **A split runs the same connection** as the pane it came from. Splitting into a different
   connection is not wanted.

## As built

What changed from the design above while it was built:

- **Closing a pane does not ask first.** Closing a terminal tab never asked (only the file
  manager asks, for transfers that would stop), so neither do Close Pane and the Close Tab
  shortcut; the "closing asks" test was not written.
- **ssh's questions stay in the tab's bar**, which names the connection, and the pane that
  asks takes the keyboard. Cancel ends only that pane (`Ask::pane`). There is no per-pane bar.
- **The commands are in View** and in the terminal's right-click menu; Ony has no Shell menu,
  and the window's tab has no menu of its own yet.
- **Keys off macOS:** Split Down is Ctrl-Shift-E, and the nested tabs are Ctrl-Alt-PageDown and
  Ctrl-Alt-PageUp (Ctrl-Tab is the switcher there). Split Left and Split Up have no key by
  default. All of them can be changed in Settings, like the other shortcuts.
- **Saved:** `SavedItem.layout`, optional, with each nested tab's tree as text (`p`,
  `r0.500(p,p)`, `c…`). Older releases skip it and reopen one terminal; this release reads
  older preferences as one terminal.

