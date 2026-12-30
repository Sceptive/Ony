// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! One window per connection file: the toolbar across the top, the connection tree on the
//! left (`sidebar.rs`), the panels and their tabs on the right. A double-click on a
//! connection opens it in a new tab; tabs keep running while hidden.
//!
//! The toolbar is mRemoteNXT's (`ContentView.swift`): New connection (a click makes an RDP
//! connection, the arrow has the other types), New folder, Save, Expand all, Collapse all,
//! Sort alphabetically, Edit, then Quick Connect. Panels are mRemoteNXT's too: a tab goes
//! into the panel its connection's `Panel` attribute names, "General" when it names none.

use ony_core::ReadOnlyReason;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use futures::StreamExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tree::{TreeEvent, TreeState};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_core::model::{default_port, make_connection, make_container};
use ony_core::quick_connect::{self, Address, HistoryEntry, HISTORY_LIMIT};
use ony_core::{ConfCons, Document, Format, NodeId};
use ony_platform::{paths, secrets};
use ony_scan::{Event as ScanEvent, Range, Scan};
use ony_ssh::askpass::classify;
use ony_ssh::Prompt;

use crate::app::{self, *};
use crate::assets::Lucide;
use crate::connect::{self, Ask, Paths, Started};
use crate::dialogs::{self, Choice, Style};
use crate::editor::Editor;
use crate::prefs::{Prefs, SavedItem, SavedSessions};
use crate::startup::{self, Created, Loaded};
use crate::strings::{t, tf};
use crate::theme::ui;
use crate::tools;

/// The types offered for a new connection: the ones that open. The editor's own list is
/// longer, for files that already have the others.
pub(crate) const NEW_CONNECTION_TYPES: [&str; 13] = [
    "RDP",
    "VNC",
    "SSH2",
    "Telnet",
    "HTTP",
    "HTTPS",
    "SMB",
    "IntApp",
    "SQLServer",
    "PostgreSQL",
    "Oracle",
    "MySQL",
    "SQLite",
];

/// A protocol as menus name it: Oracle marked beta while its driver is one
/// (docs/ONY_DEVPLAN.md); the others as they are written.
/// The version and the commit this build is from, as the status bar's corner shows them.
pub(crate) fn version_label() -> String {
    format!("{} · {}", env!("CARGO_PKG_VERSION"), env!("ONY_COMMIT"))
}

pub(crate) fn protocol_label(protocol: &str) -> String {
    match protocol {
        "Oracle" => t("Ony.Protocol.OracleBeta").to_owned(),
        "MySQL" => t("Ony.Protocol.MySql").to_owned(),
        other => other.to_owned(),
    }
}

/// The panel of a connection that names none.
pub(crate) const DEFAULT_PANEL: &str = "General";

pub(crate) enum Body {
    /// Terminals: nested tabs of split panes, one session each.
    Terminal(crate::terminal_deck::Deck),
    Rdp(Entity<crate::rdp_view::RdpView>),
    Vnc(Entity<crate::vnc_view::VncView>),
    /// An HTTP or HTTPS page.
    Web(Entity<crate::web_view::WebTab>),
    /// A database: its objects, a query and its results.
    Database(Entity<crate::db_view::DbView>),
    /// The file manager: two panes, each this computer or a server.
    Files(Entity<crate::files_view::FilesView>),
    /// A connection that could not start, with the reason.
    Message(String),
}

/// What a tunnelled tab opens once its tunnel is up.
enum Tunnelled {
    Rdp(Box<crate::rdp_view::Target>),
    Vnc(Box<crate::vnc_view::Target>),
    Database(ony_db::Target),
}

/// Where a tab's connection lives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    File(NodeId),
    /// Made by Quick Connect: not in the file.
    Quick(NodeId),
    Local,
}

/// What a tab runs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Connection {
        sftp: bool,
    },
    /// An external tool's command line, its macros already references to the variables
    /// `values` fills in (see `tools::substitute`).
    Tool {
        line: String,
        values: tools::Macros,
    },
    Shell,
}

pub(crate) struct OpenTab {
    pub id: u64,
    /// The connection's name, made unique among the tabs.
    pub name: SharedString,
    pub panel: String,
    pub source: Source,
    pub kind: Kind,
    pub body: Body,
    /// The askpass broker of this tab's ssh: kept as long as the tab is.
    pub _started: Option<Started>,
    /// The connection's settings when the tab started ([`settings_fingerprint`]).
    pub settings: u64,
    /// They changed since: the tab offers to connect again with the new ones.
    pub stale: bool,
    /// ssh refused the machine because its key is not the one known for it (see
    /// `ony_ssh::host_keys`): the tab says so and offers to forget the old key.
    pub host_key_changed: Option<ony_ssh::host_keys::Changed>,
}

impl OpenTab {
    /// The host key ssh refused for this tab: its pane's, the focused pane first.
    pub(crate) fn host_key(&self, _cx: &App) -> Option<(Option<u64>, ony_ssh::host_keys::Changed)> {
        if let Body::Terminal(deck) = &self.body {
            let focused = deck.focused();
            let found = std::iter::once(focused).chain(deck.panes.iter()).find(|p| p.host_key_changed.is_some())?;
            return Some((Some(found.id), found.host_key_changed.clone()?));
        }
        self.host_key_changed.clone().map(|c| (None, c))
    }

    fn files(&self) -> Option<&Entity<crate::files_view::FilesView>> {
        match &self.body {
            Body::Files(view) => Some(view),
            _ => None,
        }
    }

    /// Whether this is a file manager with work under way, which closing it would stop.
    pub fn files_busy(&self, cx: &App) -> bool {
        self.files().is_some_and(|v| v.read(cx).busy())
    }
}

/// A question from ssh the stored passwords could not answer, waiting for the person.
pub(crate) struct Pending {
    pub ask: Ask,
    /// The tab whose ssh is asking.
    pub tab: u64,
}

/// How long an RDP server is given to offer its certificate, which is a TCP connection and
/// a TLS handshake to a machine that has already answered once.
const CERTIFICATE_WAIT: Duration = Duration::from_secs(10);

/// How much room the tabs keep however wide the connections list is dragged.
const MIN_TABS_WIDTH: f32 = 320.;

/// A scan under way, from Quick Connect. Dropping it cancels the scan, so letting go of
/// this is all that stopping takes.
struct Scanning {
    scan: Scan,
    /// The protocol the connections are made with, and the port that was tried.
    protocol: String,
    port: u16,
    found: u32,
    done: u32,
    total: u32,
    /// The folder the connections go in, made when the first address answers.
    folder: Option<NodeId>,
    _events: Task<()>,
}

pub struct Workspace {
    pub(crate) path: Option<PathBuf>,
    pub(crate) doc: Option<Document>,
    /// The bytes of a file whose master password Ony does not have yet.
    pub(crate) locked: Option<Vec<u8>>,
    /// Why the file could not be opened, shown instead of the tree.
    pub(crate) problem: Option<String>,
    /// Changed since the last save.
    pub(crate) dirty: bool,
    /// How many times the file was saved, so Discard can tell whether its edits were written.
    pub(crate) save_count: u64,
    /// The last save's error, until the next save.
    pub(crate) save_error: Option<String>,
    last_save: Instant,

    // The tree (sidebar.rs).
    pub(crate) nodes: HashMap<SharedString, NodeId>,
    /// The rows in the order shown, for Shift-click.
    pub(crate) order: Vec<NodeId>,
    /// The folders open in the tree, by node Id. In memory, as mRemoteNXT keeps them out of
    /// the file.
    pub(crate) expanded: HashSet<String>,
    pub(crate) tree: Entity<TreeState>,
    /// The rows selected together (Cmd- and Shift-clicks), in the order they were picked.
    pub(crate) marked: Vec<NodeId>,
    pub(crate) anchor: Option<NodeId>,
    pub(crate) sidebar_focus: FocusHandle,

    pub(crate) editor_open: bool,
    pub(crate) editor: Option<WeakEntity<Editor>>,

    pub(crate) tabs: Vec<OpenTab>,
    pub(crate) active: Option<u64>,
    next_tab: u64,
    /// Terminal panes' ids, apart from the tabs' so that those stay as they were.
    pub(crate) next_pane: std::cell::Cell<u64>,
    /// Saved layouts of tabs being reopened, by connection: applied as each opens.
    pub(crate) restoring: HashMap<NodeId, crate::prefs::SavedLayout>,
    /// The tab each panel was last showing.
    last_in_panel: HashMap<String, u64>,
    /// The tabs by when they were last shown, the latest first, for the switcher.
    pub(crate) recent: Vec<u64>,
    /// The connection switcher, while it is up (see `switcher`).
    pub(crate) switcher: Option<crate::switcher::Switcher>,
    /// The run of quick plain Tabs so far: when the last came, and how many.
    pub(crate) tab_run: Option<(Instant, u32)>,
    /// The window was locked over open sessions (see `lock`): unlocking shows them again.
    pub(crate) relocked: bool,
    /// The ids of the nodes when the window was locked: unlocking reads the file anew, which
    /// may number them otherwise, and a tab must not become another connection's.
    pub(crate) before_lock: Vec<(NodeId, String)>,
    /// The last key pressed in this window, for idle time where the system does not tell.
    pub(crate) last_input: Instant,
    pub(crate) lock_watch: Option<Task<()>>,

    pub(crate) paths: Arc<Paths>,
    pub(crate) asks: mpsc::UnboundedSender<(Ask, u64)>,
    pub(crate) pending: Vec<Pending>,
    pub(crate) answer: Entity<InputState>,
    answer_masked: bool,
    pub(crate) remember_answer: bool,

    /// A master password to show once: a file just created or protected anew.
    pub(crate) shown_password: Option<(PathBuf, Created)>,
    /// Whether the window was last kept out of screen capture; None before the first frame.
    capture_hidden: Option<bool>,
    /// A conversion that just happened, as (the confCons.xml, the .ony): said once in a strip
    /// the person dismisses. Not state that outlives the window, so there is no banner.
    pub(crate) converted: Option<(PathBuf, PathBuf)>,
    /// A new file waiting for its master password; nothing is written yet.
    pub(crate) to_create: bool,

    pub(crate) quick_field: Entity<InputState>,
    /// The protocol of the last Quick Connect or scan, which the next one's question starts on.
    pub(crate) quick_protocol: String,
    /// How a Quick Connect over SSH signed in last, and its key file (see `Prefs`).
    pub(crate) quick_auth: String,
    pub(crate) quick_identity: String,
    pub(crate) quick_history: Vec<HistoryEntry>,
    /// What the last scan came to, for the scan dialog: how many answered, and whether it
    /// was stopped.
    pub(crate) scan_outcome: Option<(u32, bool)>,
    /// The Quick Connect questions last opened, while they are. For tests.
    #[allow(dead_code)]
    pub(crate) quick_dialog: Option<WeakEntity<crate::quick_dialog::QuickDialog>>,
    /// Holds Quick Connect's connections, which are in no file.
    pub(crate) quick_doc: Option<Document>,
    /// A Quick Connect tab whose connection is in the editor to be saved: the tab, its
    /// Quick Connect node, and the new connection.
    saving_quick: Option<(u64, NodeId, NodeId)>,
    /// A network typed into Quick Connect, being scanned for the protocol's port.
    scan: Option<Scanning>,
    /// Certificates being asked for the names of what a scan found; dropped with the window.
    certificate_names: Vec<Task<()>>,

    title_shown: String,
    pub(crate) _subscriptions: Vec<Subscription>,
    /// Where the active tab's terminals were last drawn, for moving between them.
    pub(crate) deck_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// Writes where the window is once it has stopped moving; replaced by each move.
    frame_save: Option<Task<()>>,
    /// How wide the connections list is: dragged by its edge, and kept for the next window.
    pub(crate) sidebar_width: Pixels,
    /// Writes the width once the edge has stopped moving; replaced by each move.
    sidebar_save: Option<Task<()>>,
    /// The Git working copy the file is in, for Sync (git_sync.rs).
    pub(crate) git: Option<crate::git_sync::GitSync>,
}

/// What is dragged when the connections list's edge is: nothing but the drag itself.
#[derive(Clone, Copy)]
pub(crate) struct SidebarEdge;

/// The widest a tab's title is shown, in points; a longer one ends in an ellipsis.
const TAB_TITLE_MAX_WIDTH: f32 = 240.;

impl Workspace {
    pub fn new(started: startup::Startup, window: &mut Window, cx: &mut Context<Self>) -> Workspace {
        let created = started.path.clone().zip(started.created);
        let to_create = matches!(started.loaded, Loaded::ToCreate);
        let (doc, locked, problem) = match started.loaded {
            Loaded::Ready(d) => (Some(d), None, None),
            Loaded::Locked(data) => (None, Some(data), None),
            Loaded::Failed(e) => (None, None, Some(e)),
            Loaded::Empty | Loaded::ToCreate => (None, None, None),
        };
        let expanded: HashSet<String> =
            doc.as_ref().map(|d| crate::sidebar::opened_folders(d.cons(), cx)).unwrap_or_default();
        let mut subs = Vec::new();
        let tree = cx.new(|cx| TreeState::new(cx));
        subs.push(cx.subscribe(&tree, |this, _, event: &TreeEvent, _| match event {
            TreeEvent::Expanded(id) => {
                this.expanded.insert(id.to_string());
            }
            TreeEvent::Collapsed(id) => {
                this.expanded.remove(id.as_ref());
            }
        }));

        let (asks, mut rx) = mpsc::unbounded::<(Ask, u64)>();
        cx.spawn_in(window, async move |this, cx| {
            while let Some((ask, tab)) = rx.next().await {
                if this.update_in(cx, |w, window, cx| w.on_ask(ask, tab, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let answer = cx.new(|cx| InputState::new(window, cx));
        subs.push(cx.subscribe_in(&answer, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.reply(true, window, cx);
            }
        }));

        let quick_field = cx.new(|cx| InputState::new(window, cx).placeholder(t("QuickConnect.Placeholder")));
        subs.push(cx.subscribe_in(&quick_field, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.quick_ask(window, cx);
            }
        }));
        subs.push(cx.observe_global::<Prefs>(|this, cx| this.refresh_tree(cx)));
        // The switcher's Tabs and the shortcuts Settings can change, in this window: seen
        // before anything else sees the key -- a terminal, a remote desktop, a text field --
        // so they work wherever the keyboard is (see `shortcuts`).
        let me = cx.entity().downgrade();
        let this_window = window.window_handle();
        subs.push(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != this_window {
                return;
            }
            let _ = me.update(cx, |w, cx| {
                if w.key_intercepted(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            });
        }));
        // The window's place on the screen, for the next one Ony opens.
        subs.push(cx.observe_window_bounds(window, |this, window, cx| {
            let Some(frame) = crate::app::remember_window_frame(window, cx) else { return };
            this.frame_save = Some(cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                cx.update(|cx| Prefs::update_quietly(cx, |p| p.set_main_window_frame(&frame)));
            }));
        }));
        // Tokyo Night or Tokyo Night Light, as the system's light or dark mode changes.
        subs.push(cx.observe_window_appearance(window, |_, window, cx| crate::theme::follow_system(window, cx)));
        // In front or not: the terminal sound follows the window in front.
        subs.push(cx.observe_window_activation(window, |_, _, cx| cx.notify()));
        let window_id = window.window_handle().window_id();
        subs.push(cx.on_release(move |_, cx| crate::term_sound::music_here(window_id, false, cx)));

        // Autosave, mRemoteNXT's: every so many minutes, when there are changes.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(30)).await;
            let alive = this.update(cx, |w, cx| {
                let minutes = Prefs::global(cx).autosave_minutes();
                if minutes > 0 && w.last_save.elapsed() >= Duration::from_secs(minutes * 60) {
                    w.keep_all_queries(cx);
                }
                if minutes > 0 && w.dirty && w.last_save.elapsed() >= Duration::from_secs(minutes * 60) {
                    w.save_now(cx);
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();

        let handle = window.window_handle();
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(ws) = weak.upgrade() else { return true };
            ws.update(cx, |w, cx| w.request_close(handle, window, cx))
        });

        let (quick_protocol, quick_history, quick_auth, quick_identity) = {
            let p = Prefs::global(cx);
            (
                p.quick_connect_protocol(),
                p.quick_connect_history(),
                p.quick_connect_ssh_auth(),
                p.quick_connect_identity(),
            )
        };
        let mut w = Workspace {
            path: started.path,
            doc,
            locked,
            problem,
            dirty: false,
            save_count: 0,
            save_error: None,
            last_save: Instant::now(),
            nodes: HashMap::new(),
            order: Vec::new(),
            expanded,
            tree,
            marked: Vec::new(),
            anchor: None,
            sidebar_focus: cx.focus_handle(),
            editor_open: false,
            editor: None,
            tabs: Vec::new(),
            active: None,
            next_tab: 1,
            next_pane: std::cell::Cell::new(1 << 32),
            restoring: HashMap::new(),
            last_in_panel: HashMap::new(),
            recent: Vec::new(),
            switcher: None,
            tab_run: None,
            relocked: false,
            before_lock: Vec::new(),
            last_input: Instant::now(),
            lock_watch: None,
            paths: Arc::new(Paths::detect()),
            asks,
            pending: Vec::new(),
            answer,
            answer_masked: false,
            remember_answer: false,
            shown_password: created,
            capture_hidden: None,
            converted: None,
            to_create,
            quick_field,
            scan: None,
            certificate_names: Vec::new(),
            quick_protocol,
            quick_auth,
            quick_identity,
            quick_history,
            scan_outcome: None,
            quick_dialog: None,
            quick_doc: None,
            saving_quick: None,
            title_shown: String::new(),
            _subscriptions: subs,
            deck_bounds: Default::default(),
            frame_save: None,
            sidebar_width: px(Prefs::global(cx).sidebar_width()),
            sidebar_save: None,
            git: None,
        };
        w.refresh_tree(cx);
        w.start_lock_watch(window, cx);
        // What needs the window's dialogs waits until the window is up.
        cx.defer_in(window, |w, window, cx| w.after_open(window, cx));
        w
    }

    /// Asks for the master password, offers protection, or reopens the last tabs. A file that
    /// came from a `confCons.xml` is converted first.
    fn after_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_git_repo(window, cx);
        if self.to_create {
            self.ask_create(window, cx);
        } else if self.locked.is_some() {
            self.ask_unlock(window, cx);
        } else if self.convert_if_imported(window, cx) {
            // A collision is being asked about; what happens next waits on the answer.
        } else if self.read_only_because() == Some(ReadOnlyReason::Tampered) {
            self.ask_tampered(window, cx);
        } else if self.doc.as_ref().is_some_and(|d| d.read_only().is_some()) {
            self.ask_protect(window, cx);
        } else {
            self.restore_sessions(window, cx);
            self.focus_quick_connect(window, cx);
        }
    }

    /// With nothing restored, the window is there to connect somewhere: Quick Connect gets
    /// the keyboard, whether the file opened at once or after its password. A restored tab
    /// keeps it, as before, and so does a dialog still waiting on the person.
    pub(crate) fn focus_quick_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() && !window.has_active_dialog(cx) {
            self.quick_field.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// Points a document read from a `confCons.xml` at `<stem>.ony` and writes it there, so
    /// the XML is left exactly as it was. Returns whether a dialog is now waiting on the
    /// person, in which case the caller does nothing more.
    ///
    /// Nothing is written for a document that cannot be written: a file under mRemoteNG's
    /// built-in password stays read-only and untouched, and if the person goes on to protect
    /// it, the save that follows lands on the `.ony` path this already set.
    pub(crate) fn convert_if_imported(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(doc) = &self.doc else { return false };
        if doc.opened_as() != Format::Xml {
            return false;
        }
        let Some(old) = self.path.clone() else { return false };
        let new = crate::save::destination(&old, Format::Xml);
        if new == old {
            // Already where a conversion would put it, so there is nothing to convert. Only
            // reachable if the provenance outlived the file it described; the guard is here
            // so that it cannot be read as a collision with the file itself.
            return false;
        }

        if new.exists() {
            self.ask_collision(old, new, window, cx);
            return true;
        }
        self.retarget(&old, &new, cx);
        if self.editable() {
            self.dirty = true;
            if self.save_now(cx) {
                self.converted = Some((old, new));
            }
        }
        cx.notify();
        false
    }

    /// Moves everything that names the file to the new path. The old keychain entry is left
    /// alone on purpose: the `confCons.xml` is still there and still a valid document with
    /// that password, and deleting the entry would lock it for good.
    fn retarget(&mut self, old: &Path, new: &Path, cx: &mut Context<Self>) {
        // Another file now: its working copy, if any, is looked for when it next opens.
        self.git = None;
        // Before the file, as in startup::create_with: a file whose password went nowhere
        // would be locked for good. A read-only document's "password" is the built-in one,
        // which is never stored.
        if let Some(doc) = self.doc.as_ref().filter(|d| d.read_only().is_none()) {
            if let Err(e) = secrets::set_master_password(new, doc.master_password()) {
                if secrets::enabled() {
                    self.save_error = Some(e.to_string());
                }
            }
        }
        // Now rather than at quit: a crash in between would otherwise leave the preferences
        // naming the confCons.xml, and the next launch would try to convert it again and
        // find the file this one made in the way.
        Prefs::update(cx, |p| p.rename_document(old, new));
        self.path = Some(new.to_path_buf());
    }

    /// A `<stem>.ony` is already there. Nothing is written: open that file instead, or choose
    /// where this one should go.
    /// Whichever answer is given, the window must not be left on the `confCons.xml`: its
    /// destination would be a file of another format, so every save would be refused and the
    /// window could be edited but never written. Escape therefore gives the first answer
    /// rather than closing the dialog on a window in that state.
    fn ask_collision(&mut self, old: PathBuf, new: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (xml, ony) = (name(&old), name(&new));
        let this = cx.entity().downgrade();
        let open_instead = {
            let (this, new) = (this.clone(), new.clone());
            Choice::new(tf("Ony.Import.OpenExisting", &[&ony]), Style::Primary, move |window, cx| {
                let new = new.clone();
                let _ = this.update(cx, |w, cx| w.open_instead(new, window, cx));
            })
            .on_escape()
        };
        dialogs::ask(
            window,
            cx,
            t("Ony.Import.Collision.Title"),
            tf("Ony.Import.Collision.Body", &[&xml, &ony]),
            vec![
                open_instead,
                // Called on the workspace and not dispatched as an action: the dialog has
                // closed, so nothing inside the window holds the focus an action is routed
                // through, and the SaveAs handler would never run.
                Choice::new(t("Ony.Menu.SaveAs"), Style::Plain, move |_, cx| {
                    let _ = this.update(cx, |w, cx| w.save_as_now(cx));
                }),
            ],
        );
    }

    /// Opens the file that was already there and closes this window, so the `confCons.xml`
    /// is not left open where it cannot be saved.
    fn open_instead(&mut self, new: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            // The other file is opened first: closing the last window quits Ony when the
            // preferences say to, and that would take the new window with it.
            let opened = cx.update(|cx| {
                let already =
                    crate::app::workspaces(cx).into_iter().find(|(_, ws)| ws.read(cx).path() == Some(new.as_path()));
                match already {
                    Some((h, _)) => {
                        let _ = h.update(cx, |_, window, _| window.activate_window());
                        None
                    }
                    None => Some(crate::app::open_window(crate::startup::open(&new), cx)),
                }
            });
            if let Some(task) = opened {
                let _ = task.await;
            }
            cx.update(|cx| {
                crate::app::window_closed(handle, cx);
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        })
        .detach();
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// A window with no file, which a file opened next replaces.
    pub fn is_empty_window(&self) -> bool {
        self.path.is_none() && self.tabs.is_empty()
    }

    /// The connections open (tabs still running).
    pub fn session_count(&self, cx: &App) -> usize {
        let counts = |t: &&OpenTab| match &t.body {
            Body::Terminal(_) | Body::Rdp(_) | Body::Vnc(_) => true,
            Body::Files(v) => v.read(cx).connected() || v.read(cx).busy(),
            _ => false,
        };
        self.tabs.iter().filter(counts).count()
    }

    /// Whether a file manager has work under way, which closing the window would stop.
    pub fn files_busy(&self, cx: &App) -> bool {
        self.tabs.iter().any(|t| t.files_busy(cx))
    }

    pub(crate) fn doc(&self) -> Option<&Document> {
        self.doc.as_ref()
    }

    /// Why the open file is read-only, if it is.
    pub(crate) fn read_only_because(&self) -> Option<ReadOnlyReason> {
        self.doc.as_ref().and_then(|d| d.read_only())
    }

    pub(crate) fn editable(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.read_only().is_none())
    }

    /// Changes the document with `f`, and marks it changed if `f` did; `false` when it did
    /// not (the file is read-only, or `f` refused).
    pub(crate) fn change_document<E>(&mut self, f: impl FnOnce(&mut Document) -> Result<(), E>) -> bool {
        let Some(doc) = self.doc.as_mut().filter(|d| d.read_only().is_none()) else { return false };
        let done = f(doc).is_ok();
        self.dirty |= done;
        done
    }

    /// Changes the file's tree, marks it changed and redraws it. Refused while read-only.
    pub(crate) fn change(&mut self, f: impl FnOnce(&mut ConfCons), cx: &mut Context<Self>) {
        let Some(cons) = self.doc.as_mut().and_then(|d| d.cons_mut().ok()) else { return };
        f(cons);
        self.dirty = true;
        self.refresh_tree(cx);
        self.refresh_tabs(cx);
        cx.notify();
    }

    pub(crate) fn find_named(&self, name: &str) -> Option<NodeId> {
        let cons = self.doc.as_ref()?.cons();
        cons.all_nodes().into_iter().find(|&n| cons.get(n).is_some_and(|x| x.name() == name))
    }

    // MARK: saving and closing

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        self.save_now(cx);
    }

    /// Save As: a destination the person chooses, always with Ony's extension, and never one
    /// that would write over a file of another format.
    fn save_as(&mut self, _: &SaveAs, _: &mut Window, cx: &mut Context<Self>) {
        self.save_as_now(cx);
    }

    /// Save As, reachable without an action: the collision dialog offers it, and by then
    /// nothing in the window holds the focus an action would be routed through.
    ///
    /// Only the chooser lives here. What a chosen destination does is [`save_to`](Self::save_to),
    /// so it can be tested without an OS file chooser, which a test cannot drive.
    pub(crate) fn save_as_now(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        // Asked before the chooser: a read-only file has nothing to write anywhere, and
        // asking the person where to put it first would be a waste of their time.
        if let Err(e) = doc.save() {
            self.save_error = Some(tf("Error.SaveFailed", &[&e.to_string()]));
            cx.notify();
            return;
        }
        let here = self.path.clone();
        let dir = here
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(|| paths::Places::detect().map(|p| p.config))
            .unwrap_or_else(std::env::temp_dir);
        let suggested = here
            .as_ref()
            .map(|p| crate::save::ony_destination(p))
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| paths::CONNECTIONS_FILE.to_owned());
        let chosen = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(chosen))) = chosen.await else { return };
            let _ = this.update(cx, |w, cx| w.save_to(&chosen, cx));
        })
        .detach();
    }

    /// Writes the document into `chosen`, always with Ony's extension, and moves the window
    /// to it: the path it came from is given up, so a `confCons.xml` it was converted from
    /// stays on disk exactly as it was and is no longer what a save would aim at. Returns
    /// whether it was written.
    pub(crate) fn save_to(&mut self, chosen: &Path, cx: &mut Context<Self>) -> bool {
        let Some(doc) = &self.doc else { return false };
        let to = crate::save::ony_destination(chosen);
        // Whether this is still an import, and so whether saving it elsewhere is also the
        // conversion and should be announced as one.
        let converting = doc.opened_as() == Format::Xml;
        let keep = Prefs::global(cx).backup_keep_count();
        let written =
            doc.save().map_err(|e| e.to_string()).and_then(|text| crate::save::write_document(&to, &text, keep));
        match written {
            Ok(()) => {
                if let Some(old) = self.path.clone().filter(|o| o != &to) {
                    self.retarget(&old, &to, cx);
                    if converting {
                        self.converted = Some((old, to.clone()));
                    }
                }
                self.written();
                self.dirty = false;
                self.save_count += 1;
                self.save_error = None;
                self.last_save = Instant::now();
                cx.notify();
                true
            }
            // Refused, which for Save As means the chosen file holds another format.
            Err(e) => {
                self.save_error = Some(tf("Ony.SaveAs.Refused.Body", &[&to.display().to_string(), &e]));
                cx.notify();
                false
            }
        }
    }

    /// Backs the file up and writes it, as mRemoteNXT's Save does. Returns whether the file
    /// is saved (or had nothing to save).
    pub fn save_now(&mut self, cx: &mut Context<Self>) -> bool {
        self.keep_all_queries(cx);
        let (Some(doc), Some(path)) = (&self.doc, &self.path) else { return true };
        if !self.dirty {
            return true;
        }
        let keep = Prefs::global(cx).backup_keep_count();
        let result =
            doc.save().map_err(|e| e.to_string()).and_then(|text| crate::save::write_document(path, &text, keep));
        let ok = result.is_ok();
        match result {
            Ok(()) => {
                self.written();
                self.dirty = false;
                self.save_count += 1;
                self.save_error = None;
                self.last_save = Instant::now();
            }
            Err(e) => self.save_error = Some(tf("Error.SaveFailed", &[&e])),
        }
        cx.notify();
        ok
    }

    /// The document's text has been written, so it now lives in a `.ony` whatever it was read
    /// from. Recorded in one place, reached from every successful write, because a document
    /// that still called itself an import would be converted a second time.
    fn written(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            doc.mark_written();
        }
    }

    /// Says once that a `confCons.xml` was converted, and that it was left alone. The error
    /// bar stays for real failures; this is news, not a problem.
    fn render_converted(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (xml, ony) = self.converted.as_ref()?;
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .child(Label::new(tf("Ony.Import.Converted", &[&name(ony), &name(xml)])))
                .child(div().flex_1())
                .child(Button::new("converted-done").small().primary().label(t("Ony.Password.Done")).on_click(
                    cx.listener(|w, _, _, cx| {
                        w.converted = None;
                        cx.notify()
                    }),
                )),
        )
    }

    /// Writes down the open tabs, to reopen them next time (when the setting is on).
    pub fn persist_sessions(&mut self, cx: &mut Context<Self>) {
        let folders: Vec<_> = self.tabs.iter().filter_map(|t| t.files()).flat_map(|v| v.read(cx).folders()).collect();
        self.keep_folders(&folders, cx);
        let Some(path) = self.path.clone() else { return };
        if !Prefs::global(cx).restore_sessions() || self.doc.is_none() {
            Prefs::update(cx, |p| p.set_saved_sessions(&path, None));
            return;
        }
        let Some(doc) = &self.doc else { return };
        let id = |n: NodeId| doc.cons().get(n).map(|x| x.id().to_owned());
        let items: Vec<SavedItem> = self
            .tabs
            .iter()
            .filter_map(|t| match (t.source, &t.kind) {
                (Source::File(n), Kind::Connection { sftp }) => {
                    let layout = match &t.body {
                        Body::Terminal(deck) => deck.saved(),
                        _ => None,
                    };
                    Some(SavedItem { node_id: id(n)?, sftp: *sftp, panel: t.panel.clone(), layout })
                }
                _ => None,
            })
            .collect();
        let selected = self.active_tab();
        let state = SavedSessions {
            file: path.display().to_string(),
            items,
            selected_node_id: selected.and_then(|t| match t.source {
                Source::File(n) => id(n),
                _ => None,
            }),
            selected_sftp: selected.is_some_and(|t| t.kind == Kind::Connection { sftp: true }),
            selected_panel: selected.map(|t| t.panel.clone()),
        };
        Prefs::update(cx, |p| p.set_saved_sessions(&path, Some(&state)));
    }

    /// Reopens the tabs open when the file was last closed. Connections no longer in the
    /// file are skipped.
    pub(crate) fn restore_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else { return };
        if !Prefs::global(cx).restore_sessions() {
            return;
        }
        let Some(state) = Prefs::global(cx).saved_sessions(&path) else { return };
        let Some(doc) = &self.doc else { return };
        let wanted: Vec<(NodeId, bool, Option<crate::prefs::SavedLayout>)> = state
            .items
            .iter()
            .filter_map(|i| Some((doc.cons().find_by_id(&i.node_id)?, i.sftp, i.layout.clone())))
            .filter(|(n, ..)| doc.cons().get(*n).is_some_and(|x| !x.is_container()))
            .collect();
        let mut selected = None;
        for (node, sftp, layout) in wanted {
            if let Some(layout) = layout.filter(|_| !sftp) {
                self.restoring.insert(node, layout);
            }
            self.open(node, sftp, window, cx);
            let is_selected = state.selected_node_id.as_deref() == doc_id(self.doc.as_ref(), node).as_deref()
                && sftp == state.selected_sftp;
            if is_selected {
                selected = self.active;
            }
        }
        if let Some(id) = selected {
            self.activate(id, window, cx);
        }
    }

    /// Closing the window: asks first when connections are open or there are unsaved
    /// changes. Returns whether the window may close now.
    pub(crate) fn request_close(
        &mut self,
        handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.persist_sessions(cx);
        self.keep_all_queries(cx);
        let sessions = self.session_count(cx);
        if sessions == 0 && !self.dirty {
            app::window_closed(handle, cx);
            return true;
        }
        let mut body = match (sessions > 0, self.dirty) {
            (true, true) => tf("CloseWindow.BodyBoth", &[&sessions.to_string()]),
            (true, false) => tf("CloseWindow.BodySessions", &[&sessions.to_string()]),
            _ => t("CloseWindow.BodyUnsaved").to_owned(),
        };
        if self.files_busy(cx) {
            body = format!("{body}\n\n{}", t("Ony.Files.Stop.Body"));
        }
        let this = cx.entity().downgrade();
        let mut choices = Vec::new();
        if self.dirty {
            let this = this.clone();
            choices.push(Choice::new(t("CloseWindow.SaveAndClose"), Style::Primary, move |window, cx| {
                if this.update(cx, |w, cx| w.save_now(cx)).unwrap_or(false) {
                    app::window_closed(handle, cx);
                    window.remove_window();
                }
            }));
        }
        choices.push(Choice::new(
            t("CloseWindow.Confirm"),
            if self.dirty { Style::Danger } else { Style::Primary },
            move |window, cx| {
                app::window_closed(handle, cx);
                window.remove_window();
            },
        ));
        choices.push(Choice::cancel(t("Delete.Cancel")));
        dialogs::ask(window, cx, t("CloseWindow.Title"), body, choices);
        false
    }

    fn close_window(&mut self, _: &CloseWindow, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        if self.request_close(handle, window, cx) {
            window.remove_window();
        }
    }

    // MARK: editor

    pub(crate) fn open_editor(&mut self, node: NodeId, is_new: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable() || self.editor_open || self.doc.as_ref().and_then(|d| d.cons().get(node)).is_none() {
            return;
        }
        self.editor_open = true;
        let ws = cx.entity().downgrade();
        let Some(doc) = &self.doc else { return };
        let (dirty, saves) = (self.dirty, self.save_count);
        let editor = cx.new(|cx| Editor::new(ws, doc, node, is_new, dirty, saves, window, cx));
        self.editor = Some(editor.downgrade());
        window.open_dialog(cx, move |dialog, _, _| {
            let on_escape = editor.downgrade();
            dialog
                .w(px(760.))
                .overlay_closable(false)
                .close_button(false)
                // Escape is Discard: the edits, which went into the file as they were typed,
                // are taken back. Discard closes the dialog itself.
                .on_cancel(move |_, window, cx| {
                    let _ = on_escape.update(cx, |e, cx| e.discard(window, cx));
                    false
                })
                .child(editor.clone())
        });
    }

    pub(crate) fn editor_closed(&mut self, cx: &mut Context<Self>) {
        self.editor_open = false;
        self.saving_quick = None;
        cx.notify();
    }

    /// Before connections are removed: a Quick Connect tab being saved as one of them is a
    /// Quick Connect tab again, and so stays open (Discard in the editor removes the new
    /// connection, and removing a connection closes its tabs).
    pub(crate) fn unsave_quick_tab(&mut self, gone: &[NodeId]) {
        let Some((tab, quick, node)) = self.saving_quick else { return };
        if !gone.contains(&node) {
            return;
        }
        self.saving_quick = None;
        let settings = self.quick_doc.as_ref().map_or(0, |d| settings_fingerprint(d, quick));
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab && t.source == Source::File(node)) {
            t.source = Source::Quick(quick);
            t.settings = settings;
            t.stale = false;
        }
    }

    /// Whether tab `id` came from Quick Connect, and so can be saved as a connection.
    pub(crate) fn can_save_tab(&self, id: u64) -> bool {
        self.editable() && self.tabs.iter().any(|t| t.id == id && matches!(t.source, Source::Quick(_)))
    }

    /// Save Current Tab as Connection…: a Quick Connect tab's connection goes into the file,
    /// in the selected folder, with the user and database its sign-in form was given (not
    /// the password, which that form keeps for the tab), and the editor opens on it to name
    /// it. The tab is the new connection's from then on; Discard makes it a Quick Connect
    /// tab again.
    pub(crate) fn save_tab_as_connection(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_save_tab(id) || self.editor_open {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return };
        let Source::Quick(quick) = tab.source else { return };
        let Some(made) = self.quick_doc.as_ref().and_then(|d| d.cons().get(quick)) else { return };
        let mut node = ony_core::model::make_connection(made.name(), "", "");
        for (k, v) in &made.attributes {
            if k != "Id" {
                node.set_attr(k, v);
            }
        }
        if let Body::Database(view) = &tab.body {
            let target = view.read(cx).current_target();
            node.set_attr("Username", &target.user);
            node.set_attr(ony_core::model::DB_NAME_ATTRIBUTE, &target.database);
            if target.trust_server_certificate {
                node.set_attr(ony_core::model::DB_TRUST_CERT_ATTRIBUTE, "true");
                if let Some(pin) = &target.pinned_certificate {
                    node.set_attr(ony_core::model::DB_CERTIFICATE_ATTRIBUTE, pin);
                }
            }
        }
        let Some(n) = self.insert_new(node, cx) else { return };
        let settings = self.doc.as_ref().map_or(0, |d| settings_fingerprint(d, n));
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            t.source = Source::File(n);
            t.settings = settings;
            t.stale = false;
        }
        self.saving_quick = Some((id, quick, n));
        self.open_editor(n, true, window, cx);
    }

    /// For the screenshot tool and tests: opens the editor on the first connection called
    /// `name`, or a new SSH connection for "+".
    #[allow(dead_code)]
    pub fn edit_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if name == "+" {
            return self.add_connection("SSH2", window, cx);
        }
        if let Some(n) = self.find_named(name) {
            self.select(n, cx);
            self.open_editor(n, false, window, cx);
        }
    }

    /// For the screenshot tool and tests: Generate key… in the open editor.
    #[allow(dead_code)]
    pub fn editor_keygen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor.as_ref().and_then(WeakEntity::upgrade) {
            e.update(cx, |e, cx| e.ask_keygen(window, cx));
        }
    }

    /// For the screenshot tool and tests: shows a page of the open editor.
    #[allow(dead_code)]
    pub fn editor_page(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(e) = self.editor.as_ref().and_then(WeakEntity::upgrade) {
            e.update(cx, |e, cx| e.set_page(index, cx));
        }
    }

    /// Adds a connection to the selected folder and opens its editor.
    pub(crate) fn add_connection(&mut self, protocol: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable() {
            return;
        }
        let node = make_connection(t("Connection.NewConnectionName"), protocol, "");
        if let Some(n) = self.insert_new(node, cx) {
            self.open_editor(n, true, window, cx);
        }
    }

    pub(crate) fn add_folder(&mut self, cx: &mut Context<Self>) {
        if self.editable() {
            self.insert_new(make_container(t("Connection.NewFolderName")), cx);
        }
    }

    // MARK: connecting

    /// Opens a connection of the file in a new tab. An IntApp connection runs the external
    /// tool it names.
    pub fn open(&mut self, node: NodeId, sftp: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        let c = doc.cons();
        if c.get(node).is_none_or(|n| n.is_container()) {
            return;
        }
        // Reopening a connection already open shows its tab, when the setting says so.
        if Prefs::global(cx).reopen_switches_to_tab() {
            let open = self.tabs.iter().find(|t| t.source == Source::File(node) && t.kind == Kind::Connection { sftp });
            if let Some(id) = open.map(|t| t.id) {
                return self.activate(id, window, cx);
            }
        }
        if c.protocol_type(node) == "IntApp" {
            let name = c.external_app(node).to_owned();
            let message = match Prefs::global(cx).external_tool(&name) {
                Some(tool) => {
                    return self.run_tool(
                        &tool,
                        node,
                        Some(c.get(node).map(|n| n.name().to_owned()).unwrap_or_default()),
                        window,
                        cx,
                    )
                }
                None if name.trim().is_empty() => t("Error.ExternalAppNone").to_owned(),
                None => tf("Error.ExternalAppMissing", &[&name]),
            };
            let title = c.get(node).map(|n| n.name().to_owned()).unwrap_or_default();
            let panel = panel_of(c, node);
            self.push_tab(
                title,
                panel,
                Source::File(node),
                Kind::Connection { sftp },
                Body::Message(message),
                None,
                window,
                cx,
            );
            return;
        }
        self.open_source(Source::File(node), sftp, window, cx);
    }

    /// The document and the node a source is, while both are there.
    pub(crate) fn document_of(&self, source: Source) -> Option<(&Document, NodeId)> {
        let (doc, node) = match source {
            Source::File(n) => (self.doc.as_ref()?, n),
            Source::Quick(n) => (self.quick_doc.as_ref()?, n),
            Source::Local => return None,
        };
        doc.cons().get(node).map(|_| (doc, node))
    }

    fn open_source(&mut self, source: Source, sftp: bool, window: &mut Window, cx: &mut Context<Self>) {
        let then: crate::vault::Then =
            std::rc::Rc::new(move |w, window, cx| w.open_source_now(source, sftp, window, cx));
        self.with_vault(source, then, window, cx);
    }

    fn open_source_now(&mut self, source: Source, sftp: bool, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.next_tab;
        let Some((name, panel, body, started)) = self.start(source, sftp, tab, window, cx) else { return };
        let id = self.next_tab;
        self.push_tab(name, panel, source, Kind::Connection { sftp }, body, started, window, cx);
        // A tab reopened with its splits: the other panes start now, while the passwords
        // from managers are still at hand.
        if let Source::File(node) = source {
            if let Some(layout) = self.restoring.remove(&node).filter(|_| !sftp) {
                self.apply_layout(id, &layout, window, cx);
            }
        }
        self.watch_tab(id, window, cx);
    }

    /// Starts what a tab runs: (name, panel, body, broker).
    /// What a tab `tab` (its id, new or reused) shows for `source`, and what it keeps.
    fn start(
        &mut self,
        source: Source,
        sftp: bool,
        tab: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, String, Body, Option<Started>)> {
        let (doc, node) = match source {
            Source::File(n) => (self.doc.as_ref()?, n),
            Source::Quick(n) => (self.quick_doc.as_ref()?, n),
            Source::Local => return None,
        };
        let c = doc.cons();
        let name = c.get(node).map(|n| n.name().to_owned()).unwrap_or_default();
        let name = if sftp { format!("{name} (SFTP)") } else { name };
        let panel = panel_of(c, node);
        if !sftp && connect::tunnelled(c, node) {
            let (body, started) = self.start_tunnelled(source, node, tab, window, cx);
            return Some((name, panel, body, started));
        }
        if !sftp && ony_ssh::session::kind(c, node) == ony_ssh::session::Kind::Rdp {
            let target = crate::rdp_view::target(doc, node, &crate::rdp_view::Local::of(Prefs::global(cx)));
            let store = crate::rdp_view::trust_store(&self.paths.data);
            let view = cx.new(|cx| crate::rdp_view::RdpView::new(target, store, window, cx));
            return Some((name, panel, Body::Rdp(view), None));
        }
        if !sftp && ony_ssh::session::kind(c, node) == ony_ssh::session::Kind::Vnc {
            let target = crate::vnc_view::target(doc, node, &self.paths.data);
            let view = cx.new(|cx| crate::vnc_view::VncView::new(target, window, cx));
            return Some((name, panel, Body::Vnc(view), None));
        }
        if !sftp && ony_db::Engine::from_protocol(c.protocol_type(node)).is_some() {
            let target = crate::db_view::target(doc, node);
            let saved = self.saved_queries(source, cx);
            let view = cx.new(|cx| crate::db_view::DbView::new(target, &saved, window, cx));
            return Some((name, panel, Body::Database(view), None));
        }
        if !sftp && ony_ssh::session::kind(c, node) == ony_ssh::session::Kind::Http {
            // The file's pages share its website data; Quick Connect's keep none.
            let file = if matches!(source, Source::File(_)) { self.path.as_deref() } else { None };
            let target = crate::web_view::target(doc, node, file);
            let view = cx.new(|cx| crate::web_view::WebTab::new(target, window, cx));
            return Some((name, panel, Body::Web(view), None));
        }
        // SMB has no terminal: its files are what it opens.
        if (sftp && ony_ssh::session::kind(c, node) == ony_ssh::session::Kind::Ssh) || connect::is_smb(c, node) {
            let title = c.get(node).map(|n| n.name().to_owned()).unwrap_or_default();
            let here = Prefs::global(cx).last_folder(None);
            let view = cx.new(|cx| crate::files_view::FilesView::new(source, title, here, window, cx));
            return Some((name, panel, Body::Files(view), None));
        }
        Some(match self.start_terminal(tab, source, &Kind::Connection { sftp }, cx) {
            Ok(pane) => (name, panel, Body::Terminal(crate::terminal_deck::Deck::new(pane)), None),
            Err(e) => (name, panel, Body::Message(e), None),
        })
    }

    /// An RDP or database connection with a jump host: the tab says the tunnel is opening
    /// (ssh's questions come up as usual meanwhile), and becomes the connection once it is up.
    fn start_tunnelled(
        &mut self,
        source: Source,
        node: NodeId,
        tab: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Body, Option<Started>) {
        let doc = match source {
            Source::File(_) => self.doc.as_ref(),
            Source::Quick(_) => self.quick_doc.as_ref(),
            Source::Local => None,
        };
        let Some(doc) = doc else { return (Body::Message(String::new()), None) };
        let c = doc.cons();
        // What to open once the tunnel is up, with everything read from the file now.
        let pending = if ony_ssh::session::kind(c, node) == ony_ssh::session::Kind::Rdp {
            Tunnelled::Rdp(Box::new(crate::rdp_view::target(doc, node, &crate::rdp_view::Local::of(Prefs::global(cx)))))
        } else if ony_ssh::session::kind(c, node) == ony_ssh::session::Kind::Vnc {
            Tunnelled::Vnc(Box::new(crate::vnc_view::target(doc, node, &self.paths.data)))
        } else {
            Tunnelled::Database(crate::db_view::target(doc, node))
        };
        let asks = self.asks.clone();
        let opened = connect::tunnel(doc, node, &self.paths, move |ask| {
            let _ = asks.unbounded_send((ask, tab));
        });
        let (tunnel, broker, via) = match opened {
            Ok(o) => o,
            Err(e) => return (Body::Message(tf("Ony.Tunnel.Failed", &[&e.to_string()])), None),
        };
        let (waiter, port) = (tunnel.waiter(), tunnel.port());
        cx.spawn_in(window, async move |this, cx| {
            // The wait includes the person answering ssh's questions.
            let (tx, rx) = futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                let _ = tx.send(waiter.wait(std::time::Duration::from_secs(300)));
            });
            let result = rx.await.unwrap_or_else(|_| Err(String::new()));
            let _ = this.update_in(cx, |w, window, cx| w.tunnel_opened(tab, port, result, pending, window, cx));
        })
        .detach();
        let started = Started { command: Default::default(), broker: Some(broker), tunnel: Some(tunnel) };
        (Body::Message(tf("Ony.Tunnel.Opening", &[&via])), Some(started))
    }

    /// The tunnel of tab `tab` opened (or did not): the tab becomes its connection. Nothing
    /// happens when the tab is gone, or now has another tunnel (it was reconnected meanwhile).
    fn tunnel_opened(
        &mut self,
        tab: u64,
        port: u16,
        result: Result<(), String>,
        pending: Tunnelled,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else { return };
        if t._started.as_ref().and_then(|s| s.tunnel.as_ref()).map(|t| t.port()) != Some(port) {
            return;
        }
        let saved = self.saved_queries(t.source, cx);
        let body = match result {
            Err(e) => Body::Message(tf("Ony.Tunnel.Failed", &[&e])),
            Ok(()) => match pending {
                Tunnelled::Rdp(mut target) => {
                    target.local_port = Some(port);
                    let store = crate::rdp_view::trust_store(&self.paths.data);
                    Body::Rdp(cx.new(|cx| crate::rdp_view::RdpView::new(*target, store, window, cx)))
                }
                Tunnelled::Vnc(mut target) => {
                    target.local_port = Some(port);
                    Body::Vnc(cx.new(|cx| crate::vnc_view::VncView::new(*target, window, cx)))
                }
                Tunnelled::Database(mut target) => {
                    target.local_port = Some(port);
                    Body::Database(cx.new(|cx| crate::db_view::DbView::new(target, &saved, window, cx)))
                }
            },
        };
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
            t.body = body;
        }
        self.watch_tab(tab, window, cx);
        if self.active == Some(tab) {
            self.activate(tab, window, cx);
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn push_tab(
        &mut self,
        name: String,
        panel: String,
        source: Source,
        kind: Kind,
        body: Body,
        started: Option<Started>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_tab;
        self.next_tab += 1;
        let name = self.unique_title(&name).into();
        let settings = self.fingerprint(source);
        self.tabs.push(OpenTab {
            id,
            name,
            panel,
            source,
            kind,
            body,
            _started: started,
            settings,
            stale: false,
            host_key_changed: None,
        });
        self.activate(id, window, cx);
        self.persist_sessions(cx);
    }

    /// Follows a terminal tab's title and end, an RDP tab's end, or a database tab's Esc.
    fn watch_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Body::Database(view)) = self.tabs.iter().find(|t| t.id == id).map(|t| &t.body) {
            let view = view.clone();
            self._subscriptions.push(cx.subscribe_in(
                &view,
                window,
                move |w, _, event: &crate::db_view::DbEvent, window, cx| match event {
                    crate::db_view::DbEvent::Queries => w.keep_queries(id, cx),
                    crate::db_view::DbEvent::Certificate(sha) => w.keep_certificate(id, sha, cx),
                    crate::db_view::DbEvent::Close => {
                        w.close_id(id, cx);
                        if let Some(next) = w.active {
                            w.activate(next, window, cx);
                        }
                        cx.notify();
                    }
                },
            ));
            return;
        }
        if let Some(Body::Files(view)) = self.tabs.iter().find(|t| t.id == id).map(|t| &t.body) {
            let view = view.clone();
            self._subscriptions.push(cx.subscribe_in(
                &view,
                window,
                move |w, v, event: &crate::files_view::FilesEvent, window, cx| w.on_files(id, v, event, window, cx),
            ));
            // Only now is there someone to ask for the connection.
            view.update(cx, |v, cx| v.start(window, cx));
            return;
        }
        if let Some(Body::Vnc(view)) = self.tabs.iter().find(|t| t.id == id).map(|t| &t.body) {
            let view = view.clone();
            self._subscriptions.push(cx.subscribe_in(
                &view,
                window,
                move |w, v, event: &crate::vnc_view::VncEvent, window, cx| {
                    match event {
                        // A session that never came up stays, to say why.
                        crate::vnc_view::VncEvent::Ended => {
                            if v.read(cx).connected_once() && Prefs::global(cx).close_tab_on_disconnect() {
                                w.close_id(id, cx);
                            }
                        }
                        crate::vnc_view::VncEvent::AccountWanted { user } => w.ask_account(id, *user, window, cx),
                    }
                    cx.notify();
                },
            ));
            return;
        }
        if let Some(Body::Rdp(view)) = self.tabs.iter().find(|t| t.id == id).map(|t| &t.body) {
            let view = view.clone();
            self._subscriptions.push(cx.subscribe_in(
                &view,
                window,
                move |w, v, event: &crate::rdp_view::RdpEvent, window, cx| {
                    match event {
                        // A session that never came up stays, to say why.
                        crate::rdp_view::RdpEvent::Ended => {
                            if v.read(cx).connected_once() && Prefs::global(cx).close_tab_on_disconnect() {
                                w.close_id(id, cx);
                            }
                        }
                        crate::rdp_view::RdpEvent::AccountWanted { user } => w.ask_account(id, *user, window, cx),
                    }
                    cx.notify();
                },
            ));
            return;
        }
        let Some(Body::Terminal(deck)) = self.tabs.iter().find(|t| t.id == id).map(|t| &t.body) else { return };
        let panes: Vec<_> = deck.panes.iter().map(|p| (p.id, p.view.clone())).collect();
        for (pane, view) in panes {
            self.watch_pane(id, pane, &view, window, cx);
        }
    }

    /// What a file manager's tab cannot do itself, for want of the connection file: say which
    /// connections there are, and start ssh to one.
    fn on_files(
        &mut self,
        tab: u64,
        view: &Entity<crate::files_view::FilesView>,
        event: &crate::files_view::FilesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::files_view::FilesEvent;
        // A tab connected again has another view; this one's questions are nobody's.
        let current =
            self.tabs.iter().find(|t| t.id == tab).is_some_and(|t| matches!(&t.body, Body::Files(v) if v == view));
        if !current {
            return;
        }
        // Whatever a pane's ssh asked is void once the pane starts another or none.
        let mut void = |pane: u64| {
            self.pending.retain(|p| p.tab != tab || p.ask.pane.as_ref().map(|(id, _)| *id) != Some(pane));
        };
        match event {
            FilesEvent::Choose(pane) => {
                let places = self.ssh_connections();
                view.update(cx, |v, cx| v.show_places(*pane, places, window, cx));
            }
            FilesEvent::Left(pane) => void(*pane),
            FilesEvent::Forget { host, pane, to } => {
                match ony_ssh::host_keys::forget(&self.paths.data.join("known_hosts"), host) {
                    Ok(()) => self.start_pane(tab, view, *pane, *to, window, cx),
                    Err(e) => self.save_error = Some(e),
                }
            }
            FilesEvent::Connect { pane, to } => {
                void(*pane);
                self.start_pane(tab, view, *pane, *to, window, cx);
            }
            FilesEvent::Close => self.close_asking(tab, window, cx),
            FilesEvent::Went(folders) => self.keep_folders(folders, cx),
            // For the tab to say so, when another one is shown.
            FilesEvent::Asks => {}
        }
        cx.notify();
    }

    /// After unlocking: the open tabs follow their connections to the nodes of the file as read
    /// anew. One that is not in it any more belongs to none.
    pub(crate) fn follow_nodes(&mut self, cx: &mut Context<Self>) {
        let before = std::mem::take(&mut self.before_lock);
        let Some(doc) = &self.doc else { return };
        if before.is_empty() {
            return;
        }
        let now: std::collections::HashMap<NodeId, NodeId> =
            before.iter().filter_map(|(n, id)| Some((*n, doc.cons().find_by_id(id)?))).collect();
        let follow = |s: Source| match s {
            Source::File(n) => now.get(&n).map_or(Source::Local, |n| Source::File(*n)),
            other => other,
        };
        for tab in &mut self.tabs {
            tab.source = follow(tab.source);
            if let Body::Files(view) = &tab.body {
                view.update(cx, |v, _| v.follow(follow));
            }
        }
        // The rows selected together, too: the file read again numbers its nodes afresh, so
        // an old number is another connection now, and Move, Copy or Delete of the selection
        // would have acted on it.
        self.marked = self.marked.iter().filter_map(|n| now.get(n).copied()).collect();
        self.anchor = self.anchor.and_then(|n| now.get(&n).copied());
        self.saving_quick = self.saving_quick.and_then(|(tab, quick, n)| Some((tab, quick, *now.get(&n)?)));
    }

    /// Remembers the folders a file manager showed, in the preferences: the connection file is
    /// not changed by looking around. Quick Connect leaves nothing.
    fn keep_folders(&self, folders: &[(Option<Source>, String)], cx: &mut Context<Self>) {
        let mut kept = Vec::new();
        for (place, folder) in folders {
            match place {
                None => kept.push((None, folder)),
                Some(Source::File(n)) => kept.extend(doc_id(self.doc.as_ref(), *n).map(|id| (Some(id), folder))),
                Some(_) => {}
            }
        }
        if !kept.is_empty() {
            Prefs::update_quietly(cx, |p| {
                for (id, folder) in kept {
                    p.set_last_folder(id.as_deref(), folder);
                }
            });
        }
    }

    fn start_pane(
        &mut self,
        tab: u64,
        view: &Entity<crate::files_view::FilesView>,
        pane: u64,
        to: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = view.clone();
        let then: crate::vault::Then =
            std::rc::Rc::new(move |w, window, cx| w.start_pane_now(tab, &view, pane, to, window, cx));
        self.with_vault(to, then, window, cx);
    }

    fn start_pane_now(
        &mut self,
        tab: u64,
        view: &Entity<crate::files_view::FilesView>,
        pane: u64,
        to: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = match to {
            Source::File(n) => self.doc.as_ref().map(|d| (d, n)),
            Source::Quick(n) => self.quick_doc.as_ref().map(|d| (d, n)),
            Source::Local => None,
        };
        let found = found.and_then(|(d, n)| Some((d, n, d.cons().get(n)?.name().to_owned())));
        let opened = match found {
            // Removed from the file, or the file is locked.
            None => Err(t("Ony.Files.NoConnection").to_owned()),
            Some((doc, node, name)) => {
                let asks = self.asks.clone();
                let folder = match to {
                    Source::File(_) => doc_id(Some(doc), node).and_then(|id| Prefs::global(cx).last_folder(Some(&id))),
                    _ => None,
                };
                connect::files(doc, node, &self.paths, move |ask| {
                    let _ = asks.unbounded_send((Ask { pane: Some((pane, name.clone())), ..ask }, tab));
                })
                .map(|opened| crate::files_view::Opened { folder, ..opened })
                .map_err(|e| e.to_string())
            }
        };
        view.update(cx, |v, cx| v.connecting(pane, opened, window, cx));
    }

    /// The file's SSH and SMB connections, the ones a file manager's pane can show, in the
    /// tree's order: the folders each is in, its name, and where it is.
    fn ssh_connections(&self) -> Vec<(String, String, Source)> {
        let Some(c) = self.doc.as_ref().map(|d| d.cons()) else { return Vec::new() };
        let ssh = |n: &NodeId| {
            c.get(*n).is_some_and(|x| !x.is_container())
                && (ony_ssh::session::kind(c, *n) == ony_ssh::session::Kind::Ssh || connect::is_smb(c, *n))
        };
        c.all_nodes()
            .into_iter()
            .filter(ssh)
            .map(|n| {
                let name = c.get(n).map(|x| x.name().to_owned()).unwrap_or_default();
                let mut folders = String::new();
                let mut at = c.parent(n);
                while let Some(f) = at {
                    if let Some(x) = c.get(f) {
                        folders = format!("{} / {folders}", x.name());
                    }
                    at = c.parent(f);
                }
                (folders, name, Source::File(n))
            })
            .collect()
    }

    /// Starts a tab's connection again, in the same tab.
    pub(crate) fn reconnect(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked.is_some() {
            return self.ask_unlock(window, cx);
        }
        if self.tabs.iter().any(|t| t.id == id && t.files_busy(cx)) {
            return self.ask_to_stop(window, cx, move |w, window, cx| w.reconnect_gated(id, window, cx));
        }
        self.reconnect_gated(id, window, cx);
    }

    /// Reconnects once the passwords from managers are read.
    fn reconnect_gated(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.tabs.iter().find(|t| t.id == id).map(|t| t.source) else { return };
        let then: crate::vault::Then = std::rc::Rc::new(move |w, window, cx| w.reconnect_now(id, window, cx));
        self.with_vault(source, then, window, cx);
    }

    fn reconnect_now(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return };
        // Several terminals, with the same settings: only the one with the keyboard, in its
        // place. Changed settings start all of them again, as a new tab would.
        if let (Body::Terminal(deck), false) = (&tab.body, tab.stale) {
            if deck.panes.len() > 1 {
                let pane = deck.focused().id;
                return self.restart_panes(id, &[pane], window, cx);
            }
        }
        let (source, kind) = (tab.source, tab.kind.clone());
        let fresh = match &kind {
            Kind::Connection { sftp } => self.start(source, *sftp, id, window, cx).map(|(_, _, b, s)| (b, s)),
            other => Some((
                match self.start_terminal(id, source, other, cx) {
                    Ok(pane) => Body::Terminal(crate::terminal_deck::Deck::new(pane)),
                    Err(e) => Body::Message(e),
                },
                None,
            )),
        };
        let Some((body, started)) = fresh else { return };
        self.pending.retain(|p| p.tab != id);
        let settings = self.fingerprint(source);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.body = body;
            tab._started = started;
            tab.settings = settings;
            tab.stale = false;
            tab.host_key_changed = None;
        }
        self.watch_tab(id, window, cx);
        self.activate(id, window, cx);
    }

    /// Takes the key ssh refused out of Ony's known_hosts and connects again, so that ssh asks
    /// about the key the machine offers now.
    pub(crate) fn forget_host_key(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pane, changed)) = self.tabs.iter().find(|t| t.id == id).and_then(|t| t.host_key(cx)) else {
            return;
        };
        if let Err(e) = ony_ssh::host_keys::forget(&self.paths.data.join("known_hosts"), &changed.host) {
            self.save_error = Some(e);
            cx.notify();
            return;
        }
        match pane {
            Some(pane) => self.restart_panes_gated(id, vec![pane], window, cx),
            None => self.reconnect(id, window, cx),
        }
    }

    /// Whether a password may be on screen: the new master password's notice, a dialog (the
    /// connection editor and the master-password dialogs are), or a question from ssh.
    pub(crate) fn may_show_password(&self, window: &mut Window, cx: &mut App) -> bool {
        self.shown_password.is_some() || !self.pending.is_empty() || window.has_active_dialog(cx)
    }

    /// Keeps the window out of screen capture as Settings › Security says, telling the system only when that changes.
    fn keep_from_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hidden = match Prefs::global(cx).hide_from_capture().as_str() {
            "always" => true,
            "never" => false,
            _ => self.may_show_password(window, cx),
        };
        if self.capture_hidden == Some(hidden) {
            return;
        }
        use raw_window_handle::HasWindowHandle;
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            ony_platform::capture::set_hidden(handle.as_raw(), hidden);
        }
        self.capture_hidden = Some(hidden);
    }

    /// Opens a local shell, for trying the terminal without a file.
    pub fn open_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_tab;
        let Ok(pane) = self.start_terminal(id, Source::Local, &Kind::Shell, cx) else { return };
        self.push_tab(
            "Shell".into(),
            DEFAULT_PANEL.into(),
            Source::Local,
            Kind::Shell,
            Body::Terminal(crate::terminal_deck::Deck::new(pane)),
            None,
            window,
            cx,
        );
        self.watch_tab(id, window, cx);
    }

    pub(crate) fn password_of(&self, source: Source) -> String {
        let (doc, node) = match source {
            Source::File(n) => (self.doc.as_ref(), n),
            Source::Quick(n) => (self.quick_doc.as_ref(), n),
            Source::Local => return String::new(),
        };
        doc.map(|d| crate::vault::password(d, node)).unwrap_or_default()
    }

    /// Runs an external tool for a connection, in a terminal tab named "<tool>: <name>",
    /// or `title` (an IntApp connection's own name).
    pub(crate) fn run_tool(
        &mut self,
        tool: &crate::prefs::ExternalTool,
        node: NodeId,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (tool, title) = (tool.clone(), title.clone());
        let then: crate::vault::Then =
            std::rc::Rc::new(move |w, window, cx| w.run_tool_now(&tool, node, title.clone(), window, cx));
        self.with_vault(Source::File(node), then, window, cx);
    }

    fn run_tool_now(
        &mut self,
        tool: &crate::prefs::ExternalTool,
        node: NodeId,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = &self.doc else { return };
        let line = tools::substitute(&tool.command_line);
        let values = tools::Macros::of(doc, node);
        let name =
            title.unwrap_or_else(|| format!("{}: {}", tool.name, doc.cons().get(node).map(|n| n.name()).unwrap_or("")));
        let panel = panel_of(doc.cons(), node);
        let id = self.next_tab;
        let kind = Kind::Tool { line, values };
        let body = match self.start_terminal(id, Source::File(node), &kind, cx) {
            Ok(pane) => Body::Terminal(crate::terminal_deck::Deck::new(pane)),
            Err(e) => Body::Message(e),
        };
        self.push_tab(name, panel, Source::File(node), kind, body, None, window, cx);
        self.watch_tab(id, window, cx);
    }

    /// For the screenshots: signs in on the active database tab's form.
    #[cfg(feature = "screenshot")]
    pub fn sign_in_for_screenshot(&mut self, password: &str, trust: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Body::Database(view)) = self.active_tab().map(|t| &t.body) {
            view.clone().update(cx, |v, cx| v.sign_in_for_screenshot(password, trust, window, cx));
        }
    }

    /// For the screenshots: runs `sql` in the active database tab once it has connected.
    #[cfg(feature = "screenshot")]
    pub fn run_sql_for_screenshot(
        &mut self,
        sql: &str,
        select: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.active_tab().map(|t| &t.body) {
            Some(Body::Database(view)) => {
                view.clone().update(cx, |v, cx| v.run_for_screenshot(sql, select, window, cx))
            }
            _ => false,
        }
    }

    /// Opens the first connection called `name`, or a local shell for "Shell", or its SFTP
    /// tab for "name (SFTP)". For the
    /// screenshot tool and tests.
    #[allow(dead_code)]
    pub fn open_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if name == "Shell" {
            return self.open_shell(window, cx);
        }
        let (name, sftp) = name.strip_suffix(" (SFTP)").map_or((name, false), |n| (n, true));
        if let Some(node) = self.find_named(name) {
            self.open(node, sftp, window, cx);
        }
    }

    // MARK: Quick Connect

    /// Return in Quick Connect: a question for the protocol, then the sign-in or the scan
    /// (see `quick_dialog`). Text that is neither an address nor a network is left alone.
    pub(crate) fn quick_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.quick_field.read(cx).value().trim().to_owned();
        if self.editor_open || text.is_empty() {
            return;
        }
        self.quick_dialog = crate::quick_dialog::open(cx.entity().downgrade(), &text, self, window, cx);
    }

    /// The Quick Connect dialog's connection: opened as it is, kept out of the file
    /// (Connect), or put in the file first, in the selected folder, and opened from there
    /// (Save and Connect). The password is sealed with the key of the document it goes in.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn quick_connect_made(
        &mut self,
        made: ony_core::model::Node,
        password: &str,
        save: bool,
        entry: HistoryEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let protocol = made.attr("Protocol").unwrap_or_default().to_owned();
        let mut made = made;
        // A password manager Ony opens itself reads with the file's account: the connection
        // keeps it, sealed with the key of the document it goes in, as one tagged in the
        // editor does, so that it opens outside the file too.
        let provider = made.attr(ony_vault::PROVIDER_ATTRIBUTE).and_then(ony_vault::Provider::from_attribute);
        let account = provider.and_then(|p| {
            let attribute = crate::vault::kept_in(p)?;
            Some((attribute, crate::vault::account_text(self.doc.as_ref()?, p)?))
        });
        if save {
            let Some(doc) = self.doc.as_ref().filter(|_| self.editable()) else {
                return Err(t("Ony.QuickAsk.CannotSave").to_owned());
            };
            if !password.is_empty() {
                made.set_attr("Password", doc.encrypt_secret(password).map_err(|e| e.to_string())?);
            }
            if let Some((attribute, text)) = &account {
                made.set_attr(*attribute, doc.encrypt_secret(text).map_err(|e| e.to_string())?);
            }
            let Some(n) = self.insert_new(made, cx) else { return Err(t("Ony.QuickAsk.CannotSave").to_owned()) };
            self.quick_remember(entry, &protocol, cx);
            self.open(n, false, window, cx);
        } else {
            if self.quick_doc.is_none() {
                self.quick_doc = Document::new_empty().ok().map(|(d, _)| d);
            }
            let Some(doc) = self.quick_doc.as_mut() else { return Err(String::new()) };
            if !password.is_empty() {
                made.set_attr("Password", doc.encrypt_secret(password).map_err(|e| e.to_string())?);
            }
            if let Some((attribute, text)) = &account {
                made.set_attr(*attribute, doc.encrypt_secret(text).map_err(|e| e.to_string())?);
            }
            let Ok(cons) = doc.cons_mut() else { return Err(String::new()) };
            let node = cons.insert(made);
            cons.place(node, None, None);
            self.quick_remember(entry, &protocol, cx);
            self.open_source(Source::Quick(node), false, window, cx);
        }
        self.quick_field.update(cx, |s, cx| s.set_value("", window, cx));
        Ok(())
    }

    /// The protocol and the address, for the next Quick Connect and its history.
    fn quick_remember(&mut self, entry: HistoryEntry, protocol: &str, cx: &mut Context<Self>) {
        self.quick_protocol = protocol.to_owned();
        self.quick_history = HistoryEntry::adding(entry, &self.quick_history, HISTORY_LIMIT);
        let (history, protocol) = (self.quick_history.clone(), protocol.to_owned());
        Prefs::update(cx, |p| {
            p.set_quick_connect_protocol(&protocol);
            p.set_quick_connect_history(&history);
        });
    }

    /// Types `text` into Quick Connect and presses Return, which asks. For the screenshot
    /// tool and tests.
    #[allow(dead_code)]
    pub fn quick_ask_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_field.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        self.quick_ask(window, cx);
    }

    /// An address connected to at once, with the protocol the address, the history or the
    /// last one decides on, and without the dialog; a network scanned. For the screenshot
    /// tool and tests.
    fn quick_connect_direct(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.quick_field.read(cx).value().to_string();
        if let Some(Ok(range)) = Range::parse(&text) {
            let protocol = self.quick_protocol.clone();
            self.start_scan(range, &text, &protocol, window, cx);
            return;
        }
        let Some(protocol) = quick_connect::protocol_to_connect(&text, &self.quick_history, &self.quick_protocol)
        else {
            return;
        };
        let Some(address) = Address::parse(&text) else { return };
        let mut made = address.make_connection(&protocol);
        if protocol.starts_with("SSH") {
            quick_connect_sign_in(&mut made, &self.quick_auth, &self.quick_identity);
        }
        if ony_db::Engine::from_protocol(&protocol).is_some() {
            if let Some(database) = quick_connect::database_in(&text) {
                made.set_attr(ony_core::model::DB_NAME_ATTRIBUTE, database);
            }
        }
        if protocol == "SMB" {
            let (share, folder) = quick_connect::smb_path_in(&text);
            if !share.is_empty() {
                made.set_attr(ony_core::model::SMB_SHARE_ATTRIBUTE, share);
                made.set_attr(ony_core::model::SMB_FOLDER_ATTRIBUTE, folder);
            }
        }
        let entry = HistoryEntry::new(&address.without_protocol(), &protocol);
        let _ = self.quick_connect_made(made, "", false, entry, window, cx);
    }

    /// Types `text` into Quick Connect and presses Return. For the screenshot tool and tests.
    #[allow(dead_code)]
    pub fn quick_connect_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_field.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        self.quick_connect_direct(window, cx);
    }

    /// A network typed into Quick Connect, its protocol chosen: every address is tried on
    /// one port, and what answers becomes a connection in a folder of the open file. The
    /// scan dialog has checked that the range is not too wide and the file can be changed.
    ///
    /// The port is the one typed after the range, or the protocol's standard port -- 3389
    /// for RDP, 22 for SSH, and so on. Returns the port, or None when there is none.
    pub(crate) fn start_scan(
        &mut self,
        range: Range,
        text: &str,
        protocol: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u16> {
        // Dropping a scan cancels it; the folder keeps what was found by then.
        self.scan = None;
        self.scan_outcome = None;
        let protocol = protocol.to_owned();
        // A port typed after the range wins over the protocol's own. Read through
        // ony_scan, because Address::parse drops everything from the "/" of a network on.
        let port =
            ony_scan::split_port(text).1.or_else(|| u16::try_from(default_port(&protocol)).ok().filter(|p| *p != 0));
        let port = port?;
        let (tx, mut rx) = mpsc::unbounded::<ScanEvent>();
        let pace = Prefs::global(cx).scan_pace();
        let scan = Scan::start(range, port, pace, move |event| {
            let _ = tx.unbounded_send(event);
        });
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = rx.next().await {
                if this.update_in(cx, |w, window, cx| w.scan_said(event, window, cx)).is_err() {
                    break;
                }
            }
        });
        self.scan = Some(Scanning {
            scan,
            protocol,
            port,
            found: 0,
            done: 0,
            total: range.count(),
            folder: None,
            _events: events,
        });
        cx.notify();
        Some(port)
    }

    /// How the scan is going: addresses tried, of how many, and how many answered.
    pub(crate) fn scan_progress(&self) -> Option<(u32, u32, u32)> {
        self.scan.as_ref().map(|s| (s.done, s.total, s.found))
    }

    /// Stops the scan; what it found stays in the file.
    pub(crate) fn stop_scan(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.scan.take() {
            self.scan_outcome = Some((s.found, true));
        }
        cx.notify();
    }

    /// What the scan has to say: an address that answered becomes a connection at once, so
    /// a long scan is of use before it ends.
    fn scan_said(&mut self, event: ScanEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(scanning) = &mut self.scan else { return };
        match event {
            ScanEvent::Progress { done, total } => {
                // The workers report as they count, so two can arrive the other way round.
                scanning.done = scanning.done.max(done);
                scanning.total = total;
            }
            ScanEvent::Found { address, name } => {
                let (protocol, port) = (scanning.protocol.clone(), scanning.port);
                let host = address.to_string();
                let folder = scanning.folder;
                let title = format!("{} ({})", scanning.scan.range(), protocol);
                let standard = default_port(&protocol);
                // The label is the name the resolver gave, and the address it answered on
                // is what the connection connects to: a name can go stale, this one just
                // answered.
                let mut made = make_connection(name.as_deref().unwrap_or(&host), &protocol, &host);
                if i64::from(port) != standard {
                    made.set_attr("Port", port.to_string());
                }
                let mut placed = None;
                let mut added = None;
                self.change(
                    |cons| {
                        // At the top of the list, as new items go, and open below.
                        let folder = folder.unwrap_or_else(|| {
                            let f = cons.insert(make_container(&title));
                            cons.place(f, None, Some(0));
                            placed = Some(f);
                            f
                        });
                        let node = cons.insert(made);
                        cons.place(node, Some(folder), None);
                        added = Some(node);
                    },
                    cx,
                );
                if let Some(f) = placed {
                    if let Some(id) = self.doc.as_ref().and_then(|d| Some(d.cons().get(f)?.id().to_owned())) {
                        self.expanded.insert(id);
                        self.refresh_tree(cx);
                    }
                }
                if let Some(scanning) = &mut self.scan {
                    scanning.folder = scanning.folder.or(placed);
                    scanning.found += 1;
                }
                // No name from the resolver, and an RDP server has one of its own: the
                // certificate it offers before anything is logged on carries the computer's
                // name, which plenty of networks have nowhere else. Off this thread: it is
                // a connection to a machine that may answer slowly or not at all.
                if name.is_none() && protocol == "RDP" {
                    if let Some(node) = added {
                        self.name_from_certificate(node, host, port, cx);
                    }
                }
            }
            ScanEvent::Ended { cancelled } => {
                // The scan dialog says what it came to.
                let Some(scanning) = self.scan.take() else { return };
                self.scan_outcome = Some((scanning.found, cancelled));
            }
        }
        cx.notify();
    }

    /// Asks an RDP server what it calls itself and labels `node` with the answer. The
    /// certificate is read on a background thread and refused there, so nothing is logged
    /// on and the interface waits for nothing; see `ony_rdp::probe`.
    pub(crate) fn name_from_certificate(&mut self, node: NodeId, host: String, port: u16, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { ony_rdp::probe::certificate_name(&host, port, CERTIFICATE_WAIT) })
                .await;
            let Some(name) = found else { return };
            let _ = this.update(cx, |w, cx| {
                // The node may be gone by now: the file can be closed, or the scan's folder
                // deleted, while the certificate was being asked for.
                let there = w.doc.as_ref().is_some_and(|d| d.cons().get(node).is_some());
                if there {
                    w.change(
                        |cons| {
                            if let Some(n) = cons.get_mut(node) {
                                n.set_attr("Name", name);
                            }
                        },
                        cx,
                    );
                }
            });
        });
        self.certificate_names.push(task);
    }

    /// The protocol the next Quick Connect question starts on. For the screenshot tool and
    /// tests.
    #[allow(dead_code)]
    pub(crate) fn quick_choose_protocol(&mut self, protocol: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.quick_protocol = protocol.to_owned();
        let p = protocol.to_owned();
        Prefs::update(cx, |prefs| prefs.set_quick_connect_protocol(&p));
        cx.notify();
    }

    /// An entry from the list of the Quick Connects made before: into the field, and its
    /// protocol the one the question starts on. Return asks.
    fn quick_choose_entry(&mut self, entry: HistoryEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_protocol = entry.protocol.clone();
        self.quick_field.update(cx, |s, cx| s.set_value(entry.address.clone(), window, cx));
        cx.notify();
    }

    /// How an SSH Quick Connect signed in, kept for the next one.
    pub(crate) fn quick_set_auth(&mut self, auth: &str, identity: &str, cx: &mut Context<Self>) {
        self.quick_auth = auth.to_owned();
        self.quick_identity = identity.to_owned();
        let (auth, identity) = (auth.to_owned(), identity.to_owned());
        Prefs::update(cx, |p| {
            p.set("onyQuickConnectSSHAuth", auth);
            p.set("onyQuickConnectIdentityFile", identity);
        });
    }

    fn quick_clear_history(&mut self, cx: &mut Context<Self>) {
        self.quick_history.clear();
        Prefs::update(cx, |p| p.set_quick_connect_history(&[]));
        cx.notify();
    }

    // MARK: the connections list's width

    /// The connections list made `width` wide, within its limits and leaving the tabs room
    /// in a window `room` wide; written down once the edge stops moving.
    pub(crate) fn set_sidebar_width(&mut self, width: Pixels, room: Pixels, cx: &mut Context<Self>) {
        let most = px(crate::prefs::MAX_SIDEBAR).min(room - px(MIN_TABS_WIDTH)).max(px(crate::prefs::MIN_SIDEBAR));
        let width = width.clamp(px(crate::prefs::MIN_SIDEBAR), most);
        if width == self.sidebar_width {
            return;
        }
        self.sidebar_width = width;
        let stored = f32::from(width);
        self.sidebar_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            cx.update(|cx| Prefs::update_quietly(cx, |p| p.set_sidebar_width(stored)));
        }));
        cx.notify();
    }

    /// The edge of the connections list: drag it to resize, double-click it for the width
    /// it started with.
    fn render_sidebar_edge(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sidebar-edge")
            .absolute()
            .top_0()
            .right(px(-3.))
            .w(px(6.))
            .h_full()
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|d| d.bg(cx.theme().drag_border))
            .on_drag(SidebarEdge, |_, _, _, cx| cx.new(|_| EmptyView))
            .on_click(cx.listener(|w, e: &ClickEvent, window, cx| {
                if e.click_count() == 2 {
                    let room = window.viewport_size().width;
                    w.set_sidebar_width(px(crate::prefs::SIDEBAR_WIDTH), room, cx);
                }
            }))
    }

    // MARK: tabs and panels

    /// The music plays while a terminal tab is shown in a window that may be heard: not
    /// locked, not silenced by its connection, and in front unless Settings allow any window.
    fn say_whether_music_plays(&self, window: &Window, cx: &mut Context<Self>) {
        let terminal = match self.active_tab().map(|t| &t.body) {
            Some(Body::Terminal(deck)) => !deck.focused().view.read(cx).silent(),
            _ => false,
        };
        let audible = window.is_window_active() || !Prefs::global(cx).sound_only_while_active();
        let here = terminal && audible && !self.locked_over_sessions();
        crate::term_sound::music_here(window.window_handle().window_id(), here, cx);
    }

    pub(crate) fn active_tab(&self) -> Option<&OpenTab> {
        self.tabs.iter().find(|t| Some(t.id) == self.active)
    }

    /// The panels with tabs, in the order their first tab was opened.
    pub(crate) fn panels(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in &self.tabs {
            if !out.contains(&t.panel) {
                out.push(t.panel.clone());
            }
        }
        out
    }

    pub(crate) fn activate(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return };
        self.active = Some(id);
        self.last_in_panel.insert(tab.panel.clone(), id);
        self.recent.retain(|r| *r != id);
        self.recent.insert(0, id);
        match &tab.body {
            Body::Terminal(deck) => {
                let focus = deck.focused().view.read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            }
            Body::Rdp(view) => {
                let focus = view.read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            }
            Body::Vnc(view) => {
                let focus = view.read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            }
            Body::Web(view) => {
                let focus = view.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
            Body::Database(view) => {
                let focus = view.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
            Body::Files(view) => {
                let focus = view.read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            }
            Body::Message(_) => {}
        }
        cx.notify();
    }

    /// Shows a panel, on the tab it last showed.
    fn select_panel(&mut self, panel: &str, window: &mut Window, cx: &mut Context<Self>) {
        let remembered = self
            .last_in_panel
            .get(panel)
            .copied()
            .filter(|id| self.tabs.iter().any(|t| t.id == *id && t.panel == panel));
        let first = self.tabs.iter().find(|t| t.panel == panel).map(|t| t.id);
        if let Some(id) = remembered.or(first) {
            self.activate(id, window, cx);
        }
    }

    /// What a tab's connection is set to now, as [`settings_fingerprint`]; 0 for a shell.
    fn fingerprint(&self, source: Source) -> u64 {
        match source {
            Source::File(n) => self.doc.as_ref().map_or(0, |d| settings_fingerprint(d, n)),
            Source::Quick(n) => self.quick_doc.as_ref().map_or(0, |d| settings_fingerprint(d, n)),
            Source::Local => 0,
        }
    }

    /// The query tabs a database connection kept, for its new tab: none when the setting is
    /// off or the connection is not in the file.
    fn saved_queries(&self, source: Source, cx: &App) -> String {
        match (source, &self.doc) {
            (Source::File(n), Some(doc)) if Prefs::global(cx).save_db_queries() => doc.cons().db_queries(n).to_owned(),
            _ => String::new(),
        }
    }

    /// Writes a database tab's query tabs into its connection, when they changed: the file
    /// then has unsaved changes, saved as any other. Not for Quick Connect's connections,
    /// a file that cannot be changed, or with the setting off.
    pub(crate) fn keep_queries(&mut self, id: u64, cx: &mut Context<Self>) {
        if !Prefs::global(cx).save_db_queries() {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return };
        let (Source::File(n), Body::Database(view)) = (tab.source, &tab.body) else { return };
        let json = view.read(cx).saved_queries(cx);
        let Some(doc) = &self.doc else { return };
        if doc.read_only().is_some() || doc.cons().get(n).is_none() || doc.cons().db_queries(n) == json {
            return;
        }
        self.change(
            |c| {
                if let Some(node) = c.get_mut(n) {
                    if json.is_empty() {
                        node.attributes.remove(ony_core::model::DB_QUERIES_ATTRIBUTE);
                    } else {
                        node.set_attr(ony_core::model::DB_QUERIES_ATTRIBUTE, json);
                    }
                }
            },
            cx,
        );
    }

    /// Remembers the certificate a trusted PostgreSQL server first showed, in its connection,
    /// so that a different one is refused next time. Saved with the file, as any change.
    pub(crate) fn keep_certificate(&mut self, id: u64, sha: &str, cx: &mut Context<Self>) {
        let Some(Source::File(n)) = self.tabs.iter().find(|t| t.id == id).map(|t| t.source) else { return };
        let Some(doc) = &self.doc else { return };
        if doc.read_only().is_some() || doc.cons().get(n).is_none() || doc.cons().db_certificate(n) == sha {
            return;
        }
        let sha = sha.to_owned();
        self.change(
            |c| {
                if let Some(node) = c.get_mut(n) {
                    node.set_attr(ony_core::model::DB_CERTIFICATE_ATTRIBUTE, sha);
                }
            },
            cx,
        );
    }

    /// Every database tab's queries, before the file is saved or the window closes.
    fn keep_all_queries(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.tabs.iter().filter(|t| matches!(t.body, Body::Database(_))).map(|t| t.id).collect();
        for id in ids {
            self.keep_queries(id, cx);
        }
    }

    /// After an edit to the file: each tab of it takes its connection's name and panel, an
    /// RDP tab its settings for its own Reconnect, and a tab whose connection now differs
    /// from what it started with says so and offers to connect again.
    pub(crate) fn refresh_tabs(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        let local = crate::rdp_view::Local::of(Prefs::global(cx));
        let file = self.path.clone();
        let data = self.paths.data.clone();
        let c = doc.cons();
        let mut renames = Vec::new();
        for tab in &mut self.tabs {
            let Source::File(n) = tab.source else { continue };
            let Some(node) = c.get(n) else { continue };
            tab.stale = settings_fingerprint(doc, n) != tab.settings;
            if let Kind::Connection { sftp } = tab.kind {
                tab.panel = panel_of(c, n);
                let name = if sftp { format!("{} (SFTP)", node.name()) } else { node.name().to_owned() };
                renames.push((tab.id, name));
                if let Body::Rdp(view) = &tab.body {
                    let target = crate::rdp_view::target(doc, n, &local);
                    view.update(cx, |v, _| v.set_target(target));
                }
                if let Body::Vnc(view) = &tab.body {
                    let target = crate::vnc_view::target(doc, n, &data);
                    view.update(cx, |v, _| v.set_target(target));
                }
                if let Body::Web(view) = &tab.body {
                    let target = crate::web_view::target(doc, n, file.as_deref());
                    view.update(cx, |v, _| v.set_target(target));
                }
            }
        }
        for (id, name) in renames {
            let current = self.tabs.iter().find(|t| t.id == id).map(|t| t.name.to_string()).unwrap_or_default();
            // A tab keeps the "(2)" it was given while its connection's name stays.
            if current != name && !current.starts_with(&format!("{name} (")) {
                let unique = self.unique_title_except(&name, Some(id));
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.name = unique.into();
                }
            }
        }
    }

    fn unique_title(&self, name: &str) -> String {
        self.unique_title_except(name, None)
    }

    fn unique_title_except(&self, name: &str, except: Option<u64>) -> String {
        let taken = |t: &str| self.tabs.iter().any(|x| Some(x.id) != except && x.name.as_ref() == t);
        if !taken(name) {
            return name.to_owned();
        }
        (2..).map(|i| format!("{name} ({i})")).find(|t| !taken(t)).unwrap_or_default()
    }

    /// What a tab shows: its name, or the terminal's own title with it when the setting is on.
    pub(crate) fn tab_label(&self, tab: &OpenTab, cx: &App) -> SharedString {
        if Prefs::global(cx).update_tab_title_from_terminal() {
            if let Body::Terminal(deck) = &tab.body {
                if let Some(title) = deck.focused().view.read(cx).title().filter(|t| !t.trim().is_empty()) {
                    if title.contains(tab.name.as_ref()) {
                        return title.to_owned().into();
                    }
                    return format!("{} — {title}", tab.name).into();
                }
            }
        }
        if tab.files().is_some_and(|v| v.read(cx).asks()) {
            return tf("Ony.Files.TabAsks", &[&tab.name]).into();
        }
        tab.name.clone()
    }

    /// The person closes a tab: asks first when its file manager has work under way.
    pub(crate) fn close_asking(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let close = move |w: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            w.close_id(id, cx);
            if let Some(next) = w.active {
                w.activate(next, window, cx);
            }
            cx.notify();
        };
        if self.tabs.iter().any(|t| t.id == id && t.files_busy(cx)) {
            return self.ask_to_stop(window, cx, close);
        }
        close(self, window, cx);
    }

    fn ask_to_stop(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        let this = cx.entity().downgrade();
        let choices = vec![
            Choice::new(t("Ony.Files.Stop.Action"), Style::Danger, move |window, cx| {
                let _ = this.update(cx, |w, cx| then(w, window, cx));
            }),
            Choice::cancel(t("Ony.Files.Stop.Keep")),
        ];
        dialogs::ask(window, cx, t("Ony.Files.Stop.Title"), t("Ony.Files.Stop.Body"), choices);
    }

    pub(crate) fn close_id(&mut self, id: u64, cx: &mut Context<Self>) {
        // What was typed in the last moment, before the tab and its text go.
        self.keep_queries(id, cx);
        if let Some(view) = self.tabs.iter().find(|t| t.id == id).and_then(|t| t.files()) {
            let folders = view.read(cx).folders();
            self.keep_folders(&folders, cx);
        }
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else { return };
        let tab = self.tabs.remove(index);
        self.recent.retain(|r| *r != tab.id);
        // Questions from a closed tab's ssh are refused (dropping them does that).
        self.pending.retain(|p| p.tab != tab.id);
        if self.active == Some(id) {
            // The next tab of the same panel, or the one before, or any.
            let same: Vec<u64> = self.tabs.iter().filter(|t| t.panel == tab.panel).map(|t| t.id).collect();
            let before =
                self.tabs[..index.min(self.tabs.len())].iter().rev().find(|t| t.panel == tab.panel).map(|t| t.id);
            let after = self.tabs[index.min(self.tabs.len())..].iter().find(|t| t.panel == tab.panel).map(|t| t.id);
            self.active = after.or(before).or(same.first().copied()).or(self.tabs.first().map(|t| t.id));
        }
        self.persist_sessions(cx);
        cx.notify();
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        // With the setting off, Cmd+W closes the window, as on other Mac apps.
        if !Prefs::global(cx).command_w_closes_tab() || self.active.is_none() {
            return self.close_window(&CloseWindow, window, cx);
        }
        if let Some(id) = self.active {
            self.close_focused(id, window, cx);
        }
    }

    fn step_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let i = self.tabs.iter().position(|t| Some(t.id) == self.active).unwrap_or(0);
        let n = self.tabs.len();
        let next = if forward { (i + 1) % n } else { (i + n - 1) % n };
        let id = self.tabs[next].id;
        self.activate(id, window, cx);
    }

    fn zoom(&mut self, by: f64, cx: &mut Context<Self>) {
        Prefs::update(cx, |p| {
            let size = if by == 0.0 { 13.0 } else { p.terminal_font_size() as f64 + by };
            p.set("terminalFontSize", size.clamp(crate::prefs::MIN_FONT, crate::prefs::MAX_FONT));
        });
    }

    fn on_ask(&mut self, ask: Ask, tab: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.iter().any(|t| t.id == tab) {
            self.active = Some(tab);
        }
        // Several terminals in the tab: the one whose ssh asks is shown.
        if let Some((pane, _)) = &ask.pane {
            if let Some(Body::Terminal(deck)) = self.tabs.iter_mut().find(|t| t.id == tab).map(|t| &mut t.body) {
                deck.focus(*pane);
            }
        }
        self.remember_answer = false;
        self.pending.push(Pending { ask, tab });
        // Typing goes straight into the answer, not into the terminal behind it. A dialog
        // that is open (the editor, say) keeps the keyboard until it closes.
        if !window.has_active_dialog(cx) {
            self.answer.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    /// A VNC or RDP tab that ended for want of an account: its password, and its user name
    /// first when `user`, asked in the question bar as ssh's are, and the tab connected again
    /// with the answers. Cancelling either closes the tab, as it does for ssh.
    pub(crate) fn ask_account(&mut self, tab: u64, user: bool, window: &mut Window, cx: &mut Context<Self>) {
        let host = match self.tabs.iter().find(|t| t.id == tab).map(|t| &t.body) {
            Some(Body::Vnc(v)) => v.read(cx).host(),
            Some(Body::Rdp(v)) => v.read(cx).host(),
            _ => return,
        };
        let (user_tx, user_rx) = std::sync::mpsc::channel();
        if user {
            let prompt = tf("Ony.Prompt.UserFor", &[&host]);
            self.on_ask(Ask { prompt, reply: user_tx, visible: true, pane: None }, tab, window, cx);
        }
        let (password_tx, password_rx) = std::sync::mpsc::channel();
        let prompt = tf("Ony.Prompt.PasswordFor", &[&host]);
        self.on_ask(Ask { prompt, reply: password_tx, visible: false, pane: None }, tab, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            // The bar answers on its own clock: looked at until both are in or refused.
            let answer = async |rx: &std::sync::mpsc::Receiver<Option<String>>| loop {
                match rx.try_recv() {
                    Ok(a) => return a,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        cx.background_executor().timer(std::time::Duration::from_millis(50)).await
                    }
                }
            };
            let name = if user {
                match answer(&user_rx).await {
                    Some(name) => Some(name),
                    None => return,
                }
            } else {
                None
            };
            let Some(password) = answer(&password_rx).await else { return };
            let _ = this.update_in(cx, |w, window, cx| match w.tabs.iter().find(|t| t.id == tab).map(|t| &t.body) {
                Some(Body::Vnc(v)) => v.update(cx, |v, cx| v.sign_in(name, password, window, cx)),
                Some(Body::Rdp(v)) => v.update(cx, |v, cx| v.sign_in(name, password, window, cx)),
                _ => {}
            });
        })
        .detach();
    }

    /// For the screenshot tool: a question as ssh would ask it, on the active tab. Prints
    /// whether the answer box then has the keyboard.
    #[allow(dead_code)]
    pub fn simulate_ask(&mut self, prompt: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active else { return };
        let (reply, _) = std::sync::mpsc::channel();
        self.on_ask(Ask { prompt: prompt.to_owned(), reply, visible: false, pane: None }, tab, window, cx);
        let focused = self.answer.read(cx).focus_handle(cx).is_focused(window);
        eprintln!("answer box focused: {focused}");
    }

    /// Answers the first question waiting, with what was typed, or refuses it. A key's
    /// passphrase is remembered in the secret store when the box is ticked.
    pub(crate) fn reply(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_empty() {
            return;
        }
        let p = self.pending.remove(0);
        let value = self.answer.read(cx).value().to_string();
        if accept && self.remember_answer {
            if let Prompt::Passphrase { key } = classify(&p.ask.prompt) {
                if !key.is_empty() {
                    if let Err(e) = ony_platform::secrets::set_key_passphrase(Path::new(&key), &value) {
                        self.save_error = Some(e.to_string());
                    }
                }
            }
        }
        let _ = p.ask.reply.send(accept.then_some(value));
        self.remember_answer = false;
        self.answer.update(cx, |s, cx| s.set_value("", window, cx));
        // Cancel gives up the connection. Refusing only the question would not: ssh goes on
        // to its next way of logging on and asks again, until the server ends it with "Too
        // many authentication failures". Closing the tab stops ssh (and a tunnel's).
        if !accept {
            // In the file manager only the pane: the other one may be at work.
            if let Some((pane, _)) = p.ask.pane {
                self.pending.retain(|q| q.tab != p.tab || q.ask.pane.as_ref().map(|(id, _)| *id) != Some(pane));
                match self.tabs.iter().find(|t| t.id == p.tab).map(|t| &t.body) {
                    Some(Body::Files(view)) => view.clone().update(cx, |v, cx| v.give_up(pane, cx)),
                    // A terminal's: that pane goes, and the tab with its last one.
                    Some(Body::Terminal(_)) => self.close_pane(p.tab, pane, window, cx),
                    _ => {}
                }
            } else {
                self.close_id(p.tab, cx);
            }
            if let Some(next) = self.active {
                self.activate(next, window, cx);
            }
            if !self.pending.is_empty() {
                self.answer.update(cx, |s, cx| s.focus(window, cx));
            }
            cx.notify();
            return;
        }
        if !self.pending.is_empty() {
            // Another question waits (the next hop's password, say): it gets the keyboard.
            self.answer.update(cx, |s, cx| s.focus(window, cx));
        } else if let Some(Body::Terminal(deck)) = self.active_tab().map(|t| &t.body) {
            let focus = deck.focused().view.read(cx).focus_handle().clone();
            window.focus(&focus, cx);
        } else if let Some(Body::Files(view)) = self.active_tab().map(|t| &t.body) {
            let focus = view.read(cx).focus_handle().clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Answers the waiting question as if typed into the prompt bar. For the screenshot tool
    /// and tests. Returns whether a question was waiting.
    #[allow(dead_code)]
    pub fn answer_pending(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        self.answer.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        self.reply(true, window, cx);
        true
    }

    /// Types into the active tab's terminal. For the screenshot tool and tests.
    #[allow(dead_code)]
    pub fn type_into_active(&self, text: &str, cx: &mut Context<Self>) {
        if let Some(OpenTab { body: Body::Terminal(deck), .. }) = self.active_tab() {
            deck.focused().view.read(cx).type_text(text);
        }
    }

    // MARK: drawing

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editable = self.editable();
        let has_selection = self.selected(cx).is_some();
        let this = cx.entity().downgrade();
        let new_types = {
            let this = this.clone();
            move |mut menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                for ty in NEW_CONNECTION_TYPES {
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(protocol_label(ty)).on_click(move |_, window, cx| {
                        let _ = this.update(cx, |w, cx| w.add_connection(ty, window, cx));
                    }));
                }
                menu
            }
        };
        let history = {
            let this = this.clone();
            let entries = self.quick_history.clone();
            move |mut menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                for e in &entries {
                    let (this, e) = (this.clone(), e.clone());
                    menu = menu.item(PopupMenuItem::new(e.text()).on_click(move |_, window, cx| {
                        let _ = this.update(cx, |w, cx| w.quick_choose_entry(e.clone(), window, cx));
                    }));
                }
                if !entries.is_empty() {
                    let this = this.clone();
                    menu = menu.separator().item(PopupMenuItem::new(t("QuickConnect.ClearHistory")).on_click(
                        move |_, _, cx| {
                            let _ = this.update(cx, |w, cx| w.quick_clear_history(cx));
                        },
                    ));
                }
                menu
            }
        };
        // The application's commands, for Windows and Linux, where there is no menu bar at
        // the top of the screen; on a Mac they are in both places.
        let app_menu = {
            let this = this.clone();
            let can_change = self.doc.is_some() && editable;
            let can_protect = self.read_only_because() == Some(ReadOnlyReason::BuiltInPassword);
            let can_lock = self.doc.is_some() && !can_protect;
            let tab_savable = self.active.is_some_and(|id| self.can_save_tab(id));
            // The tab on screen's own commands, which the menu bar has under View.
            let session = match self.active_tab().map(|t| &t.body) {
                Some(Body::Rdp(v)) => Some((Some(v.clone()), None)),
                Some(Body::Vnc(v)) => Some((None, Some(v.clone()))),
                _ => None,
            };
            move |menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>| {
                let (a, b, c, d, e) = (this.clone(), this.clone(), this.clone(), this.clone(), this.clone());
                let managers = this.clone();
                let (save, save_as, save_tab) = (this.clone(), this.clone(), this.clone());
                let menu = match session.clone() {
                    None => menu,
                    Some((rdp, vnc)) => {
                        let (fits, view_only) =
                            vnc.as_ref().map_or((false, false), |v| (v.read(cx).fits(), v.read(cx).view_only()));
                        let (v1, v2, v3) = (vnc.clone(), vnc.clone(), vnc.clone());
                        let menu =
                            menu.item(PopupMenuItem::new(t("Context.SendCtrlAltDel")).on_click(move |_, _, cx| {
                                if let Some(r) = &rdp {
                                    r.update(cx, |r, _| r.send_ctrl_alt_del());
                                }
                                if let Some(v) = &v1 {
                                    v.update(cx, |v, _| v.send_ctrl_alt_del());
                                }
                            }));
                        let menu = match (v2, v3) {
                            (Some(v2), Some(v3)) => menu
                                .item(PopupMenuItem::new(t("Context.VNCScale")).checked(fits).on_click(
                                    move |_, _, cx| {
                                        v2.update(cx, |v, cx| v.set_fits(!fits, cx));
                                    },
                                ))
                                .item(PopupMenuItem::new(t("Context.VNCViewOnly")).checked(view_only).on_click(
                                    move |_, _, cx| {
                                        v3.update(cx, |v, cx| v.set_view_only(!view_only, cx));
                                    },
                                )),
                            _ => menu,
                        };
                        menu.separator()
                    }
                };
                menu.item(PopupMenuItem::new(t("Menu.NewWindow")).on_click(|_, _, cx| cx.dispatch_action(&NewWindow)))
                    .item(PopupMenuItem::new(t("Menu.NewFile")).on_click(|_, _, cx| app::new_file(cx)))
                    .item(PopupMenuItem::new(t("Menu.OpenFile")).on_click(|_, _, cx| app::open_file(cx)))
                    .item(PopupMenuItem::new(t("Ony.Menu.ImportSshConfig")).disabled(!can_change).on_click(
                        move |_, window, cx| {
                            let _ = c.update(cx, |w, cx| w.ask_import_ssh_config(window, cx));
                        },
                    ))
                    .separator()
                    // As the Mac's File menu has them.
                    .item(PopupMenuItem::new(t("Menu.Save")).disabled(!can_change).on_click(move |_, _, cx| {
                        let _ = save.update(cx, |w, cx| w.save_now(cx));
                    }))
                    .item(PopupMenuItem::new(t("Ony.Menu.SaveAs")).disabled(!can_change).on_click(move |_, _, cx| {
                        let _ = save_as.update(cx, |w, cx| w.save_as_now(cx));
                    }))
                    .item(PopupMenuItem::new(t("Ony.Menu.SaveTabAsConnection")).disabled(!tab_savable).on_click(
                        move |_, window, cx| {
                            let _ = save_tab.update(cx, |w, cx| {
                                if let Some(id) = w.active {
                                    w.save_tab_as_connection(id, window, cx);
                                }
                            });
                        },
                    ))
                    .item(PopupMenuItem::new(t("Ony.Menu.ChangeMasterPassword")).disabled(!can_change).on_click(
                        move |_, window, cx| {
                            let _ = a.update(cx, |w, cx| w.ask_change_password(window, cx));
                        },
                    ))
                    .item(PopupMenuItem::new(t("Ony.Menu.ChangeEncryption")).disabled(!can_change).on_click(
                        move |_, window, cx| {
                            let _ = d.update(cx, |w, cx| w.ask_change_encryption(window, cx));
                        },
                    ))
                    .item(PopupMenuItem::new(t("Ony.Menu.PasswordManagers")).disabled(!can_change).on_click(
                        move |_, window, cx| {
                            let _ = managers.update(cx, |w, cx| w.ask_password_managers(window, cx));
                        },
                    ))
                    .item(PopupMenuItem::new(t("Ony.Menu.Lock")).disabled(!can_lock).on_click(move |_, window, cx| {
                        let _ = e.update(cx, |w, cx| w.lock_now(window, cx));
                    }))
                    .item(PopupMenuItem::new(t("Ony.Protect.Action")).disabled(!can_protect).on_click(
                        move |_, window, cx| {
                            let _ = b.update(cx, |w, cx| w.ask_protect(window, cx));
                        },
                    ))
                    .separator()
                    .item(PopupMenuItem::new(t("Ony.Menu.Settings")).on_click(|_, _, cx| crate::settings::show(cx)))
                    // Only in a package made with an update feed; see ony-update.
                    .when(ony_update::available(), |menu| {
                        menu.item(
                            PopupMenuItem::new(t("Ony.Menu.CheckForUpdates"))
                                .on_click(|_, _, _| ony_update::check_now()),
                        )
                    })
                    .item(PopupMenuItem::new(t("Ony.Menu.About")).on_click(|_, _, cx| cx.dispatch_action(&About)))
                    .separator()
                    .item(PopupMenuItem::new(t("Ony.Menu.Quit")).on_click(|_, _, cx| app::quit(cx)))
            }
        };

        // A flat bar, as OpenMango's: small ghost buttons in groups split by a thin line (the
        // names of the icon-only ones are in the tooltips), Quick Connect in a group of its
        // own, the file's name and folder on the right.
        let group = |id: &'static str| div().id(id).flex().flex_none().items_center().gap_0p5();
        let git_sync = self.render_git_sync(cx);
        let rule = || div().flex_none().w(px(1.)).h(px(16.)).bg(cx.theme().border);
        let tool = |id: &'static str, icon: Lucide, tip: &str| {
            Button::new(id).ghost().small().icon(icon).tooltip(tip.to_owned())
        };
        let (file_name, folder) = match &self.path {
            Some(p) => (
                p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                p.parent().map(tilde).unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui::SM)
            .h(ui::HEADER + ui::SM)
            .px(ui::MD)
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().title_bar)
            // Left: the wordmark (packaging/icon/wordmark-*.svg): the app icon as the O, its ring
            // in the accent and its node in cyan, then "ny" in the text colour.
            // Three layers of one drawing, so each takes its colour from the theme.
            .child(div().flex_1().min_w_0().flex().items_center().child({
                let layer = |name: &'static str, colour: Hsla| {
                    svg().path(format!("ui-icons/logo-{name}.svg")).absolute().inset_0().size_full().text_color(colour)
                };
                div()
                    .id("wordmark")
                    .relative()
                    .flex_none()
                    .h(px(WORDMARK_HEIGHT))
                    .w(px(WORDMARK_HEIGHT * WORDMARK_ASPECT))
                    .child(layer("ring", cx.theme().primary))
                    .child(layer("ny", cx.theme().foreground))
                    .child(layer("node", cx.theme().cyan))
            }))
            // Centre: the buttons and Quick Connect.
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(ui::SM)
                    // A click makes an RDP connection, as it always has; the arrow has the rest.
                    // The one button with its name beside its icon: the one most used.
                    .child(
                        group("tb-new")
                            .child(
                                tool("new-connection", Lucide::SquarePlus, t("Toolbar.NewConnection"))
                                    .label(t("Toolbar.NewConnection"))
                                    .disabled(!editable)
                                    .on_click(cx.listener(|w, _, window, cx| w.add_connection("RDP", window, cx))),
                            )
                            .child(
                                Button::new("new-connection-type")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ChevronDown)
                                    .tooltip(t("Toolbar.NewConnection"))
                                    .disabled(!editable)
                                    .dropdown_menu(new_types),
                            ),
                    )
                    .child(rule())
                    .child(
                        group("tb-tree")
                            .child(
                                tool("new-folder", Lucide::FolderPlus, t("Toolbar.NewFolder"))
                                    .disabled(!editable)
                                    .on_click(cx.listener(|w, _, _, cx| w.add_folder(cx))),
                            )
                            .child(tool("save", Lucide::Save, t("Toolbar.Save")).disabled(!self.dirty).on_click(
                                cx.listener(|w, _, _, cx| {
                                    w.save_now(cx);
                                }),
                            ))
                            .children(git_sync)
                            .child(
                                tool("expand-all", Lucide::Maximize2, t("Toolbar.ExpandAll"))
                                    .on_click(cx.listener(|w, _, _, cx| w.set_all_expanded(true, cx))),
                            )
                            .child(
                                tool("collapse-all", Lucide::Minimize2, t("Toolbar.CollapseAll"))
                                    .on_click(cx.listener(|w, _, _, cx| w.set_all_expanded(false, cx))),
                            )
                            .child(
                                tool("sort", Lucide::ArrowUpDown, t("Toolbar.SortAlphabetical"))
                                    .disabled(!editable)
                                    .on_click(cx.listener(|w, _, _, cx| w.sort(cx))),
                            )
                            .child(
                                tool("edit", Lucide::SlidersHorizontal, t("Toolbar.EditSelected"))
                                    .disabled(!editable || !has_selection)
                                    .on_click(cx.listener(|w, _, window, cx| {
                                        if let Some(n) = w.selected(cx) {
                                            w.open_editor(n, false, window, cx);
                                        }
                                    })),
                            ),
                    )
                    // mRemoteNG's Quick Connect: a host or a network; Return asks for the
                    // protocol, then signs in or scans (quick_dialog).
                    .child(rule())
                    .child(
                        group("tb-quick").gap_1().child(
                            div().id("quick-field").w(px(260.)).tooltip(quick_connect_tip).child(
                                Input::new(&self.quick_field).small().suffix(
                                    Button::new("quick-history")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ChevronDown)
                                        .tooltip(t("Ony.QuickConnect.HistoryHelp"))
                                        .dropdown_menu(history),
                                ),
                            ),
                        ),
                    ),
            )
            // Right: the file, its name and the folder under it, then the application's buttons,
            // which never shrink away; an error has its own bar below.
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .pl_2()
                            .flex()
                            .flex_col()
                            .items_end()
                            .overflow_hidden()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).truncate().child(file_name))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(folder)),
                    )
                    .child(rule())
                    .child(
                        group("tb-app")
                            .child(
                                tool("shell", Lucide::SquareTerminal, t("Ony.Toolbar.Shell"))
                                    .on_click(cx.listener(|w, _, window, cx| w.open_shell(window, cx))),
                            )
                            .child(
                                tool("settings", Lucide::Settings, t("Ony.Menu.Settings"))
                                    .on_click(|_, _, cx| crate::settings::show(cx)),
                            )
                            .child(Button::new("app-menu").ghost().small().icon(Lucide::Menu).dropdown_menu(app_menu)),
                    ),
            )
    }

    /// The last error (a save that failed, the secret store refusing), under the toolbar,
    /// wrapped to the window's width, until it is closed or the next save succeeds.
    fn render_error_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let error = self.save_error.clone()?;
        Some(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(ui::SM)
                .px(ui::MD)
                .py(ui::XS)
                .bg(cx.theme().danger.opacity(0.10))
                .border_b_1()
                .border_color(cx.theme().danger.opacity(0.4))
                .child(Icon::new(IconName::TriangleAlert).size(ui::ICON).mt(px(2.)).text_color(cx.theme().danger))
                .child(div().flex_1().min_w_0().text_xs().whitespace_normal().child(error))
                .child(Button::new("error-close").ghost().xsmall().flex_none().icon(IconName::Close).on_click(
                    cx.listener(|w, _, _, cx| {
                        w.save_error = None;
                        cx.notify();
                    }),
                )),
        )
    }

    /// The bar along the bottom, as OpenMango's: the active tab's connection with a dot for
    /// its state on the left, the file's state and size on the right.
    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let theme = &theme;
        let cons = self.doc.as_ref().map(|d| d.cons());
        let (dot, left): (Hsla, String) = match self.active_tab() {
            Some(tab) => {
                let node = match tab.source {
                    Source::File(n) | Source::Quick(n) => Some(n),
                    Source::Local => None,
                };
                let database = match &tab.body {
                    Body::Database(view) => Some(view.read(cx).status_text()),
                    _ => None,
                };
                let detail = database
                    .or_else(|| {
                        node.and_then(|n| {
                            let c = cons?;
                            let host = c.hostname(n);
                            Some(if host.is_empty() {
                                c.protocol_type(n).to_owned()
                            } else {
                                format!("{} · {host}", c.protocol_type(n))
                            })
                        })
                    })
                    .unwrap_or_default();
                let colour = if matches!(tab.body, Body::Message(_)) {
                    theme.danger
                } else if tab.stale {
                    theme.warning
                } else {
                    theme.success
                };
                let text = if detail.is_empty() { tab.name.to_string() } else { format!("{}  {detail}", tab.name) };
                (colour, text)
            }
            None => (theme.muted_foreground.opacity(0.5), t("Ony.Status.NoTab").to_owned()),
        };
        let connections = cons
            .map(|c| c.all_nodes().into_iter().filter(|&n| c.get(n).is_some_and(|x| !x.is_container())).count())
            .unwrap_or(0);
        let state = if self.doc.as_ref().is_some_and(|d| d.read_only().is_some()) {
            Some((t("Ony.Status.ReadOnly"), theme.warning))
        } else if self.dirty {
            Some((t("Ony.Unsaved"), theme.warning))
        } else {
            None
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui::MD)
            .h(ui::STATUS_BAR)
            .px(ui::MD)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_size(px(11.))
            .text_color(theme.muted_foreground)
            .child(div().flex_none().size(ui::DOT).rounded_full().bg(dot))
            .child(div().flex_1().min_w_0().truncate().child(left))
            .children(state.map(|(text, colour)| div().flex_none().text_color(colour).child(text)))
            .when(self.doc.is_some(), |d| {
                d.child(div().flex_none().child(tf("Ony.Status.Connections", &[&connections.to_string()])))
            })
            .when(self.tabs.len() > 1, |d| {
                d.child(div().flex_none().child(tf("Ony.Status.Tabs", &[&self.tabs.len().to_string()])))
            })
            // Which build this is, for a report: the version and the commit it was built from.
            .child(div().flex_none().text_color(theme.muted_foreground.opacity(0.7)).child(version_label()))
    }

    fn render_prompt(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.pending.first()?;
        let tab = self.tabs.iter().find(|t| t.id == p.tab).map(|t| t.name.clone()).unwrap_or_default();
        // Two servers in one tab: which of them asks.
        let tab = p.ask.pane.as_ref().map_or(tab, |(_, name)| name.clone().into());
        if let Some(q) = ony_ssh::host_keys::question(&p.ask.prompt) {
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().secondary)
                    .child(Label::new(tf("Ony.Prompt.Asks", &[&tab])).text_xs())
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tf("Ony.HostKey.NewTitle", &[&q.host])))
                    .child(Label::new(tf("Ony.HostKey.NewBody", &[&q.key_type])).text_sm())
                    .child(div().font_family(crate::fonts::MONO).child(q.fingerprint.clone()))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Button::new("host-key-trust").primary().label(t("Ony.HostKey.Trust")).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.answer.update(cx, |s, cx| s.set_value("yes", window, cx));
                                    this.reply(true, window, cx)
                                }),
                            ))
                            .child(
                                Button::new("host-key-refuse")
                                    .label(t("Ony.HostKey.Refuse"))
                                    .on_click(cx.listener(|this, _, window, cx| this.reply(false, window, cx))),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let kind = classify(&p.ask.prompt);
        let confirm = !p.ask.visible && matches!(kind, Prompt::Confirm { .. });
        let passphrase = matches!(kind, Prompt::Passphrase { ref key } if !key.is_empty());
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .child(Label::new(tf("Ony.Prompt.Asks", &[&tab])).text_xs())
                .child(Label::new(p.ask.prompt.trim().to_owned()))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(
                            // A password or passphrase in the monospaced face, as every password box.
                            Input::new(&self.answer).when(self.answer_masked, |i| i.font_family(crate::fonts::MONO)),
                        ))
                        .child(
                            Button::new("ask-ok")
                                .primary()
                                .label("OK")
                                .on_click(cx.listener(|this, _, window, cx| this.reply(true, window, cx))),
                        )
                        .child(
                            Button::new("ask-cancel")
                                .label(t("Delete.Cancel"))
                                .on_click(cx.listener(|this, _, window, cx| this.reply(false, window, cx))),
                        ),
                )
                .when(passphrase && ony_platform::secrets::enabled(), |d| {
                    d.child(
                        Checkbox::new("remember-passphrase")
                            .label(t("Ony.Prompt.RememberPassphrase"))
                            .checked(self.remember_answer)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.remember_answer = *checked;
                                cx.notify();
                            })),
                    )
                })
                .when(confirm, |d| d.child(Label::new(t("Ony.Prompt.Confirm")).text_xs()))
                .into_any_element(),
        )
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.tabs.is_empty() || Prefs::global(cx).tab_bars_hidden() {
            return None;
        }
        let active = self.active_tab();
        let current_panel = active.map(|t| t.panel.clone()).unwrap_or_default();
        let panels = self.panels();
        let in_panel: Vec<(u64, SharedString)> =
            self.tabs.iter().filter(|t| t.panel == current_panel).map(|t| (t.id, self.tab_label(t, cx))).collect();
        let selected = in_panel.iter().position(|(id, _)| Some(*id) == self.active).unwrap_or(0);
        let ids: Vec<u64> = in_panel.iter().map(|(id, _)| *id).collect();
        let counts: Vec<usize> = panels.iter().map(|p| self.tabs.iter().filter(|t| &t.panel == p).count()).collect();
        Some(
            div()
                .flex()
                .flex_col()
                // The panel switcher: shown once there is more than one panel.
                .when(panels.len() > 1, |d| {
                    d.child(
                        div()
                            .flex()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .bg(cx.theme().title_bar)
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .children(panels.iter().zip(counts).enumerate().map(|(i, (p, n))| {
                                let name = p.clone();
                                Button::new(("panel", i))
                                    .small()
                                    .ghost()
                                    .selected(*p == current_panel)
                                    .label(format!("{p}  {n}"))
                                    .on_click(cx.listener(move |w, _, window, cx| w.select_panel(&name, window, cx)))
                            })),
                    )
                })
                .child(
                    TabBar::new("tabs")
                        .small()
                        .selected_index(selected)
                        .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                            if let Some(id) = ids.get(*ix) {
                                this.activate(*id, window, cx);
                            }
                        }))
                        .children(in_panel.into_iter().map(|(id, label)| {
                            let ws = cx.entity().downgrade();
                            let savable = self.can_save_tab(id);
                            // The menu is on the label: a Tab with a menu would be no Tab, and
                            // the tab bar takes only those.
                            // A title is the session's own (a terminal's can be a whole
                            // command line): cut to a tab's width, in full on hover.
                            let full = label.clone();
                            Tab::new()
                                .aria_label(label.clone())
                                .child(
                                    div()
                                        .id(("tab-title", id as usize))
                                        .max_w(px(TAB_TITLE_MAX_WIDTH))
                                        .truncate()
                                        .child(label)
                                        .tooltip(move |window, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                                        })
                                        .context_menu(move |menu, _, _| {
                                            let ws = ws.clone();
                                            menu.item(
                                                PopupMenuItem::new(t("Ony.Menu.SaveTabAsConnection"))
                                                    .disabled(!savable)
                                                    .on_click(move |_, window, cx| {
                                                        let _ = ws.update(cx, |w, cx| {
                                                            w.save_tab_as_connection(id, window, cx)
                                                        });
                                                    }),
                                            )
                                        }),
                                )
                                .suffix(
                                    Button::new(("close", id as usize))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.close_asking(id, window, cx);
                                        })),
                                )
                        })),
                )
                .into_any_element(),
        )
    }

    /// Windows: a web page is a window of its own over this one's content, so it shows only
    /// for the tab shown, and not while the window is locked or the tab switcher is over it;
    /// every other page is hidden here, on every render (the shown tab's page element places
    /// its own when it paints).
    #[cfg(windows)]
    fn place_web_pages(&self, switcher_open: bool, cx: &mut Context<Self>) {
        let shown = if self.locked_over_sessions() { None } else { self.active };
        for tab in &self.tabs {
            if let Body::Web(view) = &tab.body {
                let page = view.read(cx);
                if Some(tab.id) == shown {
                    page.set_covered(switcher_open);
                } else {
                    page.hide_page();
                }
            }
        }
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.locked_over_sessions() {
            return self.render_lock_pane(cx);
        }
        let body = self.render_body(cx);
        if let Some((id, changed)) = self.active_tab().and_then(|t| Some((t.id, t.host_key(cx)?.1))) {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(cx.theme().danger.opacity(0.15))
                        .text_sm()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tf("Ony.HostKey.ChangedTitle", &[&changed.host])),
                        )
                        .child(tf("Ony.HostKey.ChangedBody", &[&changed.key_type]))
                        .child(div().font_family(crate::fonts::MONO).child(changed.fingerprint.clone()))
                        .child(
                            div().flex().child(
                                Button::new("forget-host-key")
                                    .small()
                                    .danger()
                                    .label(t("Ony.HostKey.Forget"))
                                    .on_click(cx.listener(move |w, _, window, cx| w.forget_host_key(id, window, cx))),
                            ),
                        ),
                )
                .child(div().flex_1().min_h_0().child(body))
                .into_any_element();
        }
        // A tab that could not start has its own Reconnect, which takes the new settings.
        let Some(tab) = self.active_tab().filter(|t| t.stale && !matches!(t.body, Body::Message(_))) else {
            return body;
        };
        let id = tab.id;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .bg(cx.theme().warning.opacity(0.15))
                    .text_sm()
                    .child(div().flex_1().child(t("Ony.Tab.SettingsChanged")))
                    .child(
                        Button::new("reconnect-changed")
                            .small()
                            .label(t("Ony.Tab.Reconnect"))
                            .on_click(cx.listener(move |w, _, window, cx| w.reconnect(id, window, cx))),
                    ),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.active_tab() {
            Some(OpenTab { body: Body::Terminal(deck), id, .. }) => self.render_deck(*id, deck, cx),
            Some(OpenTab { body: Body::Rdp(view), .. }) => div().size_full().child(view.clone()).into_any_element(),
            Some(OpenTab { body: Body::Vnc(view), .. }) => div().size_full().child(view.clone()).into_any_element(),
            Some(OpenTab { body: Body::Web(view), .. }) => div().size_full().child(view.clone()).into_any_element(),
            Some(OpenTab { body: Body::Database(view), .. }) => {
                div().size_full().child(view.clone()).into_any_element()
            }
            Some(OpenTab { body: Body::Files(view), .. }) => div().size_full().child(view.clone()).into_any_element(),
            Some(OpenTab { body: Body::Message(m), id, .. }) => {
                let id = *id;
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_3()
                    .child(div().text_color(cx.theme().danger).child(m.clone()))
                    .child(
                        Button::new("reconnect-failed")
                            .small()
                            .label(t("Ony.Tab.Reconnect"))
                            .on_click(cx.listener(move |w, _, window, cx| w.reconnect(id, window, cx))),
                    )
                    .into_any_element()
            }
            None if self.doc.is_none() && self.locked.is_none() && self.problem.is_none() => self.render_welcome(cx),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(t("Ony.Tab.Empty"))
                .into_any_element(),
        }
    }

    /// A window with no file: New configuration and Open.
    fn render_welcome(&self, _cx: &mut Context<Self>) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .items_center()
            .justify_center()
            .child(div().text_xl().child("Ony"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(Button::new("welcome-new").label(t("Menu.NewFile")).on_click(|_, _, cx| app::new_file(cx)))
                    .child(
                        Button::new("welcome-open")
                            .primary()
                            .label(t("Menu.OpenFile"))
                            .on_click(|_, _, cx| app::open_file(cx)),
                    ),
            )
            .into_any_element()
    }
}

/// The panel a connection's tab goes into.
pub(crate) fn panel_of(c: &ConfCons, node: NodeId) -> String {
    let p = c.panel(node).trim();
    if p.is_empty() {
        DEFAULT_PANEL.to_owned()
    } else {
        p.to_owned()
    }
}

fn doc_id(doc: Option<&Document>, node: NodeId) -> Option<String> {
    doc?.cons().get(node).map(|n| n.id().to_owned())
}

/// The person's login shell.
/// Quick Connect's sign-in on a new SSH connection: `OnySSHAuth` and, for a key, the file,
/// as the editor writes them. "auto" leaves both out, as a new connection has them.
/// What Quick Connect takes, for its tooltip: an address, a network, the history, and the
/// Tabs that open the connection switcher, as many as Settings say.
fn quick_connect_tip(window: &mut Window, cx: &mut App) -> AnyView {
    let lines = quick_connect_tip_lines(Prefs::global(cx).switcher_tabs());
    gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
        div()
            .max_w(px(380.))
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(t("Ony.QuickConnect.Tip.Title")))
            .children(lines.iter().map(|line| div().child(*line)))
    })
    .build(window, cx)
}

/// The tooltip's lines, the last one for the switcher's setting: 2 or 3 Tabs, or 0 for off.
pub(crate) fn quick_connect_tip_lines(switcher_tabs: u32) -> Vec<&'static str> {
    let switcher = match switcher_tabs {
        0 => "Ony.QuickConnect.Tip.SwitcherOff",
        3 => "Ony.QuickConnect.Tip.Switcher3",
        _ => "Ony.QuickConnect.Tip.Switcher2",
    };
    ["Ony.QuickConnect.Tip.Address", "Ony.QuickConnect.Tip.Network", "Ony.QuickConnect.Tip.History", switcher]
        .into_iter()
        .map(t)
        .collect()
}

pub(crate) fn quick_connect_sign_in(node: &mut ony_core::model::Node, auth: &str, identity: &str) {
    if auth != "auto" && crate::editor::SSH_AUTH_MODES.contains(&auth) {
        node.set_attr("OnySSHAuth", auth);
        node.set_attr("InheritOnySSHAuth", "false");
    }
    if auth == "key" && !identity.is_empty() {
        node.set_attr("OnySSHIdentityFile", identity);
        node.set_attr("InheritOnySSHIdentityFile", "false");
    }
}

/// The toolbar's wordmark: its height, and the drawing's width over its height
/// (resources/ui-icons/logo-*.svg share one view box, 279.6 by 139.8).
const WORDMARK_HEIGHT: f32 = 24.;
const WORDMARK_ASPECT: f32 = 279.6 / 139.8;

/// A folder as the toolbar shows it: the home folder as `~`.
fn tilde(dir: &Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    match home.as_deref().and_then(|h| dir.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => dir.display().to_string(),
    }
}

#[cfg(test)]
thread_local! {
    /// What a local shell runs in a test, in place of the person's shell.
    pub(crate) static TEST_SHELL: std::cell::RefCell<Option<ony_term::Command>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn shell_command() -> ony_term::Command {
    #[cfg(test)]
    if let Some(command) = TEST_SHELL.with(|s| s.borrow().clone()) {
        return command;
    }
    let shell = if cfg!(windows) {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    };
    let args = if cfg!(windows) { Vec::new() } else { vec!["-l".into()] };
    ony_term::Command { program: shell.into(), args, ..Default::default() }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keep the masked state in step with the question shown.
        if let Some(p) = self.pending.first() {
            let secret = !p.ask.visible && !matches!(classify(&p.ask.prompt), Prompt::Confirm { .. });
            if self.answer_masked != secret {
                self.answer_masked = secret;
                self.answer.update(cx, |s, cx| s.set_masked(secret, window, cx));
            }
        }
        self.keep_from_capture(window, cx);
        let title = app::window_title(self.path.as_deref(), self.dirty);
        if title != self.title_shown {
            window.set_window_title(&title);
            self.title_shown = title;
        }
        self.say_whether_music_plays(window, cx);
        let prompt = self.render_prompt(cx);
        let shown = self.render_shown_password(cx);
        let converted = self.render_converted(cx);
        let tabs = self.render_tabs(cx);
        let content = self.render_content(cx);

        let switcher = self.render_switcher(cx);
        #[cfg(windows)]
        self.place_web_pages(switcher.is_some(), cx);
        div()
            .key_context("Workspace")
            .relative()
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(|w, _: &crate::app::NewTerminalTab, window, cx| w.new_nested_tab(window, cx)))
            .on_action(cx.listener(|w, _: &crate::app::SplitLeft, window, cx| {
                w.split_active(ony_term::layout::Side::Left, window, cx)
            }))
            .on_action(cx.listener(|w, _: &crate::app::SplitRight, window, cx| {
                w.split_active(ony_term::layout::Side::Right, window, cx)
            }))
            .on_action(cx.listener(|w, _: &crate::app::SplitUp, window, cx| {
                w.split_active(ony_term::layout::Side::Up, window, cx)
            }))
            .on_action(cx.listener(|w, _: &crate::app::SplitDown, window, cx| {
                w.split_active(ony_term::layout::Side::Down, window, cx)
            }))
            .on_action(cx.listener(|w, _: &crate::app::ClosePane, window, cx| {
                if let Some(id) = w.active_deck().map(|(id, _)| id) {
                    w.close_focused(id, window, cx);
                }
            }))
            .on_action(cx.listener(|w, _: &SaveTabAsConnection, window, cx| {
                if let Some(id) = w.active {
                    w.save_tab_as_connection(id, window, cx);
                }
            }))
            .on_action(cx.listener(Self::close_window))
            .on_action(cx.listener(|w, _: &NextTab, window, cx| w.step_tab(true, window, cx)))
            .on_action(cx.listener(|w, _: &PreviousTab, window, cx| w.step_tab(false, window, cx)))
            .on_action(cx.listener(|w, _: &ZoomIn, _, cx| w.zoom(1.0, cx)))
            .on_action(cx.listener(|w, _: &ZoomOut, _, cx| w.zoom(-1.0, cx)))
            .on_action(cx.listener(|w, _: &ZoomReset, _, cx| w.zoom(0.0, cx)))
            .on_action(cx.listener(|_, _: &ToggleTabBars, _, cx| {
                Prefs::update(cx, |p| {
                    let hidden = p.tab_bars_hidden();
                    p.set("tabBarsHidden", !hidden);
                })
            }))
            .on_action(cx.listener(|w, _: &ChangeMasterPassword, window, cx| w.ask_change_password(window, cx)))
            .on_action(cx.listener(|w, _: &ChangeEncryption, window, cx| w.ask_change_encryption(window, cx)))
            .on_action(cx.listener(|w, _: &LockFile, window, cx| {
                w.lock_now(window, cx);
            }))
            .on_action(cx.listener(|w, _: &ImportSshConfig, window, cx| w.ask_import_ssh_config(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_toolbar(cx))
            .children(self.render_error_bar(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    .on_drag_move(cx.listener(|w, e: &DragMoveEvent<SidebarEdge>, _, cx| {
                        let width = e.event.position.x - e.bounds.left();
                        w.set_sidebar_width(width, e.bounds.size.width, cx);
                    }))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .h_full()
                            .child(self.render_sidebar(window, cx))
                            .child(self.render_sidebar_edge(cx)),
                    )
                    .child(
                        // min_w_0: otherwise the column is at least as wide as the widest
                        // line in it, and one long unbroken one -- a web page's address --
                        // pushed the tabs past the window's edge.
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .children(tabs)
                            .children(converted)
                            .children(shown)
                            .children(prompt)
                            .child(div().flex_1().overflow_hidden().child(content)),
                    ),
            )
            .child(self.render_status_bar(cx))
            .children(switcher)
    }
}

/// What a connection is set to, as a number that changes when anything a session uses
/// does: its attributes, those of the folders it inherits from, and those of its jump
/// hosts (and their folders). Stored passwords count by what they decrypt to, so a new
/// master password changes nothing; the name, description, icon and panel do not count.
pub(crate) fn settings_fingerprint(doc: &Document, node: NodeId) -> u64 {
    use std::hash::{Hash, Hasher};
    // What an open tab takes without connecting again: the cosmetic attributes, and
    // "keep the desktop awake", which `RdpView::set_target` applies to the session as it is.
    const IGNORED: [&str; 12] = [
        "Name",
        "Descr",
        "Icon",
        "Panel",
        "InheritDescription",
        "InheritIcon",
        "InheritPanel",
        "Expanded",
        ony_core::model::KEEP_AWAKE_ATTRIBUTE,
        ony_core::model::INHERIT_KEEP_AWAKE_ATTRIBUTE,
        // Written by the database tab itself, as its queries are typed and when it first
        // sees a trusted server's certificate.
        ony_core::model::DB_QUERIES_ATTRIBUTE,
        ony_core::model::DB_CERTIFICATE_ATTRIBUTE,
    ];
    let c = doc.cons();
    let mut nodes = Vec::new();
    for start in std::iter::once(node).chain(c.jump_chain(node)) {
        let mut at = Some(start);
        while let Some(n) = at {
            if !nodes.contains(&n) {
                nodes.push(n);
            }
            at = c.parent(n);
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for n in nodes {
        let Some(x) = c.get(n) else { continue };
        x.id().hash(&mut h);
        for (k, v) in &x.attributes {
            if IGNORED.contains(&k.as_str()) {
                continue;
            }
            k.hash(&mut h);
            if ony_core::secrets::ENCRYPTED_ATTRIBUTES.contains(&k.as_str()) {
                doc.decrypt_secret(v).hash(&mut h);
            } else {
                v.hash(&mut h);
            }
        }
    }
    h.finish()
}

#[cfg(test)]
mod quick_sign_in_tests {
    use super::quick_connect_sign_in;
    use ony_core::quick_connect::Address;

    fn made(auth: &str, identity: &str) -> ony_core::model::Node {
        let mut node = Address::parse("me@host").unwrap().make_connection("SSH2");
        quick_connect_sign_in(&mut node, auth, identity);
        node
    }

    #[test]
    fn a_quick_ssh_connection_signs_in_as_chosen() {
        let key = made("key", "~/.ssh/id_ed25519");
        assert_eq!(key.attr("OnySSHAuth"), Some("key"));
        assert_eq!(key.attr("InheritOnySSHAuth"), Some("false"));
        assert_eq!(key.attr("OnySSHIdentityFile"), Some("~/.ssh/id_ed25519"));

        let agent = made("agent", "~/.ssh/id_ed25519");
        assert_eq!(agent.attr("OnySSHAuth"), Some("agent"));
        assert_eq!(agent.attr("OnySSHIdentityFile"), None, "the key file only goes with key");

        let auto = made("auto", "");
        assert_eq!(auto.attr("OnySSHAuth"), None, "automatic is what a new connection has");
        assert_eq!(made("nonsense", "").attr("OnySSHAuth"), None);
    }
}
