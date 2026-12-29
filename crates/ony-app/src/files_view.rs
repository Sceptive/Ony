// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The file manager's tab (README.md, "File manager: SFTP and SMB in two panes"): two panes side by side, each this
//! computer or one of the file's SSH connections, worked from the keyboard as Norton
//! Commander is.
//!
//! Everything `ony-sftp` does waits for an answer, so each call has a thread of its own and
//! tells the view through a channel. A pane that goes elsewhere drops its end of the channel,
//! which stops a listing under way.
//!
//! The view knows nothing of the connection file: it asks the workspace for the connections
//! there are and for an ssh to one of them ([`FilesEvent`]).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::{mpsc, oneshot};
use futures::StreamExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_sftp::{
    Canceller, Entry, Error, Event, Item, Job, Kind, Listing, Local, Name, Place, PlacePath, Remote, Session, Starting,
    Summary, Transfers, Work,
};
use ony_ssh::host_keys::Changed;
use ony_ssh::Broker;

use crate::assets::Lucide;
use crate::dialogs::{self, Choice, Style};
use crate::files_list::{self, Column, List, Row};
use crate::prefs::Prefs;
use crate::sidebar::{folder_picture, picture};
use crate::strings::{t, tf};
use crate::theme::ui;
use crate::workspace::Source;

#[path = "files_drag.rs"]
mod drag;
#[path = "files_work.rs"]
mod work;
use drag::Landing;
use work::{Line as WorkLine, Report, Spec, Transfer};

const KEY_CONTEXT: &str = "Files";
/// Whether names that start with a dot are shown.
const HIDDEN_PREF: &str = "filesShowHidden";
/// How often a pane looks whether its server is still there, when nothing else would tell.
const LOOK: Duration = Duration::from_secs(1);

/// A connection the workspace started for a pane, which has still to sign in.
pub struct Opened {
    pub how: How,
    /// What names the server, the same the next time: `user@host:port`, and the way there.
    pub address: String,
    /// The folder shown there last time.
    pub folder: Option<String>,
}

/// How a pane reaches its server.
pub enum How {
    /// ssh, running, with the broker that answers its questions.
    Ssh { starting: Starting, broker: Broker },
    /// SMB, signed in on a thread of its own. `ask` asks for the password when the file and
    /// its password manager have none.
    Smb { config: ony_smb::Config, ask: Box<dyn Fn(crate::connect::Ask) + Send> },
}

/// What keeps a pane on its server: an ssh session, or an SMB connection.
#[derive(Clone)]
pub(crate) enum Server {
    Ssh(Arc<Session>),
    Smb(Arc<ony_smb::Smb>),
}

impl Server {
    fn alive(&self) -> bool {
        match self {
            Server::Ssh(s) => s.alive(),
            Server::Smb(s) => s.alive(),
        }
    }

    fn place(&self) -> Arc<dyn Place> {
        match self {
            Server::Ssh(s) => Arc::new(Remote::new(s.clone())),
            Server::Smb(s) => s.clone(),
        }
    }

    /// SMB shares reached without encryption, which the pane says.
    fn unencrypted(&self) -> Vec<String> {
        match self {
            Server::Ssh(_) => Vec::new(),
            Server::Smb(s) => s.unencrypted(),
        }
    }
}

/// What the view needs the workspace for. A `pane` is the id of one, or of a connection that
/// transfers go over: the workspace need not know which.
pub enum FilesEvent {
    /// The person wants to choose what a pane shows: [`FilesView::show_places`].
    Choose(u64),
    /// A pane needs an ssh to a connection: [`FilesView::connecting`].
    Connect {
        pane: u64,
        to: Source,
    },
    /// A pane stopped waiting for its connection.
    Left(u64),
    /// The key known for a host is to be forgotten, and the pane connected again.
    Forget {
        pane: u64,
        to: Source,
        host: String,
    },
    /// A pane goes elsewhere; the folders shown until then.
    Went(Vec<(Option<Source>, String)>),
    /// A job waits for an answer.
    Asks,
    Close,
}

impl EventEmitter<FilesEvent> for FilesView {}

/// What a pane shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Where {
    Here,
    Server(Source),
}

enum Phase {
    Connecting,
    Up,
    /// Not connected, or not any more. What was listed stays, to see where one was.
    Down {
        why: String,
        changed: Option<Changed>,
    },
}

/// ssh to a pane's server, and the broker that answers it. Dropping it stops ssh, which may
/// still be asking for a password. SMB has neither: its connection closes with the pane.
struct Link {
    canceller: Option<Canceller>,
    _broker: Option<Broker>,
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some(c) = &self.canceller {
            c.cancel();
        }
    }
}

/// A folder being read.
struct Reading {
    folder: PlacePath,
    /// Read into, and shown in place of the pane's when there is something to show: a folder
    /// that cannot be opened leaves the pane where it was.
    fresh: Option<List>,
    /// The folder the pane already shows, shown anew when it is whole.
    again: bool,
    /// Where the cursor goes, once that entry is there.
    focus: Option<Name>,
    _task: Task<()>,
}

struct Pane {
    /// The pane's own, whichever side it is on.
    id: u64,
    shows: Where,
    name: SharedString,
    place: Option<Arc<dyn Place>>,
    session: Option<Server>,
    link: Option<Arc<Link>>,
    phase: Phase,
    home: Option<PlacePath>,
    folder: Option<PlacePath>,
    /// The folder to begin in, when not home.
    first: Option<PlacePath>,
    list: List,
    reading: Option<Reading>,
    /// Waiting for ssh to log on.
    _starting: Option<Task<()>>,
    /// What went wrong last, until something else is done.
    note: Option<String>,
    /// The start of a name being typed to go to it.
    typed: String,
    scroll: UniformListScrollHandle,
}

impl Pane {
    fn new(id: u64, hidden: bool) -> Pane {
        Pane {
            id,
            shows: Where::Here,
            name: t("Ony.Files.Here").into(),
            place: None,
            session: None,
            link: None,
            phase: Phase::Up,
            home: None,
            folder: None,
            first: None,
            list: List::new(false, Column::Name, false, hidden),
            reading: None,
            _starting: None,
            note: None,
            typed: String::new(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// The place, while there is one to do something in.
    fn at_work(&self) -> Option<(Arc<dyn Place>, PlacePath)> {
        match self.phase {
            Phase::Up => Some((self.place.clone()?, self.folder.clone()?)),
            _ => None,
        }
    }

    /// Whether the pane is not on its way to another folder, which reading this one again
    /// would stop.
    fn settled(&self) -> bool {
        self.reading.as_ref().is_none_or(|r| r.again)
    }

    fn lost(&mut self, why: String) {
        self.phase = Phase::Down { why, changed: None };
        self.reading = None;
        self.place = None;
        self.session = None;
        self.link = None;
    }

    fn show_cursor(&self) {
        self.scroll.scroll_to_item(self.list.cursor, ScrollStrategy::Nearest);
    }

    /// The rows on screen, less one, so that a page keeps a line of the one before.
    fn page(&self) -> isize {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        ((height / ui::ROW) as isize - 1).max(1)
    }
}

enum MenuAt {
    /// Under a pane's header.
    Pane(u64),
    /// Over the bar.
    Bar,
    Pointer(Point<Pixels>),
}

struct OpenMenu {
    at: MenuAt,
    menu: Entity<PopupMenu>,
    _closed: Subscription,
}

pub struct FilesView {
    panes: [Pane; 2],
    /// The side with the cursor.
    active: usize,
    focus: FocusHandle,
    menu: Option<OpenMenu>,
    /// The queue: one job after the other. Dropping it cancels them.
    work: Transfers,
    /// What is in the queue, and what waits for a connection to be.
    transfers: Vec<Transfer>,
    lines: Vec<WorkLine>,
    reports: Vec<Report>,
    /// The answer on screen is for every such question of its job.
    for_all: bool,
    /// The folder of this computer to begin in.
    here: Option<String>,
    last_id: u64,
    /// For the tests: servers a transfer finds without ssh.
    #[cfg(test)]
    servers: Vec<(Source, std::path::PathBuf, ony_sftp::test_server::Faults)>,
    _tasks: Vec<Task<()>>,
}

impl FilesView {
    /// The connection on the left, this computer on the right, in the folder `here` or the
    /// person's own. Nothing happens before [`FilesView::start`].
    pub fn new(
        first: Source,
        name: String,
        here: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FilesView {
        let hidden = Prefs::global(cx).bool(HIDDEN_PREF, false);
        let mut left = Pane::new(0, hidden);
        left.shows = Where::Server(first);
        left.name = name.into();
        left.phase = Phase::Connecting;
        let (tell, mut told) = mpsc::unbounded::<(u64, Event)>();
        let work = Transfers::new(move |job, event| {
            let _ = tell.unbounded_send((job, event));
        });
        let working = cx.spawn_in(window, async move |this, cx| {
            while let Some((job, event)) = told.next().await {
                if this.update_in(cx, |v, window, cx| v.on_work(job, event, window, cx)).is_err() {
                    break;
                }
            }
        });
        let looking = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LOOK).await;
            if this.update(cx, |v, cx| v.look(cx)).is_err() {
                break;
            }
        });
        FilesView {
            panes: [left, Pane::new(1, hidden)],
            active: 0,
            focus: cx.focus_handle(),
            menu: None,
            work,
            transfers: Vec::new(),
            lines: Vec::new(),
            reports: Vec::new(),
            for_all: false,
            here,
            // The panes have 0 and 1.
            last_id: 1,
            #[cfg(test)]
            servers: Vec::new(),
            _tasks: vec![working, looking],
        }
    }

    /// Opens both panes. Once someone listens to the view's events.
    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here.take().map(|f| PlacePath::new(&f));
        self.open_here(1, here, window, cx);
        if let Where::Server(to) = self.panes[0].shows {
            cx.emit(FilesEvent::Connect { pane: self.panes[0].id, to });
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Whether a pane has a server, or is logging on to one.
    pub fn connected(&self) -> bool {
        self.panes.iter().any(|p| p.shows != Where::Here && !matches!(p.phase, Phase::Down { .. }))
    }

    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// The folders shown, to begin in next time: of a connection, or of this computer.
    pub fn folders(&self) -> Vec<(Option<Source>, String)> {
        let shown = |p: &Pane| {
            let place = match p.shows {
                Where::Here => None,
                Where::Server(s) => Some(s),
            };
            // One that is not UTF-8 could not be written down.
            Some((place, String::from_utf8(p.folder.as_ref()?.bytes().to_vec()).ok()?))
        };
        self.panes.iter().filter_map(shown).collect()
    }

    fn side(&self, pane: u64) -> usize {
        usize::from(self.panes[1].id == pane)
    }

    // MARK: places

    /// This computer in a pane, in `folder` or the person's own.
    fn open_here(&mut self, side: usize, folder: Option<PlacePath>, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(FilesEvent::Went(self.folders()));
        let pane = &mut self.panes[side];
        let (sort, descending, hidden) = (pane.list.sort, pane.list.descending, pane.list.hidden);
        *pane = Pane::new(pane.id, hidden);
        (pane.list.sort, pane.list.descending) = (sort, descending);
        pane.place = Some(Arc::new(Local));
        cx.emit(FilesEvent::Left(pane.id));
        match Local.home() {
            Ok(home) => {
                pane.home = Some(home.clone());
                self.go(side, folder.unwrap_or(home), None, window, cx);
            }
            Err(e) => pane.note = Some(why(&e)),
        }
        cx.notify();
    }

    /// A connection of the file in a pane.
    fn open_server(&mut self, side: usize, to: Source, name: String, cx: &mut Context<Self>) {
        cx.emit(FilesEvent::Went(self.folders()));
        let pane = &mut self.panes[side];
        let (sort, descending, hidden) = (pane.list.sort, pane.list.descending, pane.list.hidden);
        *pane = Pane::new(pane.id, hidden);
        (pane.list.sort, pane.list.descending) = (sort, descending);
        pane.shows = Where::Server(to);
        pane.name = name.into();
        pane.phase = Phase::Connecting;
        cx.emit(FilesEvent::Connect { pane: pane.id, to });
        cx.notify();
    }

    /// A connection of the file in a pane, as its header's menu chooses it. For the
    /// screenshot tool.
    #[cfg(feature = "screenshot")]
    pub fn show_server(&mut self, side: usize, to: Source, name: String, cx: &mut Context<Self>) {
        self.open_server(side, to, name, cx);
    }

    /// The workspace started ssh for a pane, or could not.
    pub fn connecting(
        &mut self,
        pane: u64,
        opened: Result<Opened, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panes.iter().all(|p| p.id != pane) {
            return self.line_connecting(pane, opened, window, cx);
        }
        let side = self.side(pane);
        let p = &mut self.panes[side];
        p.phase = Phase::Connecting;
        cx.notify();
        let opened = match opened {
            Ok(o) => o,
            Err(why) => return p.lost(why),
        };
        p.first = opened.folder.as_deref().map(PlacePath::new);
        let (link, arriving) = log_on(opened);
        p.link = Some(link);
        p._starting = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok((opened, said)) = arriving.await else { return };
            let _ = this.update_in(cx, |v, window, cx| v.arrived(pane, opened, &said, window, cx));
        }));
    }

    fn arrived(
        &mut self,
        pane: u64,
        opened: Result<(Server, PlacePath), Error>,
        said: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.side(pane);
        let p = &mut self.panes[side];
        // Nothing to ask any more: ssh may have ended with a question still on screen.
        cx.emit(FilesEvent::Left(pane));
        match opened {
            Ok((session, home)) => {
                p.phase = Phase::Up;
                p.place = Some(session.place());
                p.session = Some(session);
                p.home = Some(home.clone());
                // Back to where it was, when it had been lost.
                let folder = p.folder.clone().or(p.first.take()).unwrap_or(home);
                self.go(side, folder, None, window, cx);
            }
            Err(e) => {
                p.lost(why(&e));
                if let Phase::Down { changed, .. } = &mut p.phase {
                    *changed = ony_ssh::host_keys::changed(said);
                }
            }
        }
        cx.notify();
    }

    /// The person refused one of ssh's questions: the pane's connection is given up.
    pub fn give_up(&mut self, pane: u64, cx: &mut Context<Self>) {
        if self.panes.iter().all(|p| p.id != pane) {
            return self.line_failed(pane, t("Ony.Files.GivenUp").to_owned(), cx);
        }
        let side = self.side(pane);
        self.panes[side]._starting = None;
        self.panes[side].lost(t("Ony.Files.GivenUp").to_owned());
        cx.notify();
    }

    /// Whether the servers are still there.
    fn look(&mut self, cx: &mut Context<Self>) {
        for p in &mut self.panes {
            if p.session.as_ref().is_some_and(|s| !s.alive()) {
                p.lost(why(&Error::Ended(String::new())));
                cx.notify();
            }
        }
    }

    /// Reads a pane's folder again, or connects it again when its server is gone.
    fn again(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.panes[side];
        match (&p.phase, p.shows) {
            (Phase::Down { .. }, Where::Server(to)) => {
                p.phase = Phase::Connecting;
                cx.emit(FilesEvent::Connect { pane: p.id, to });
                cx.notify();
            }
            (Phase::Up, _) => {
                if let Some(folder) = p.folder.clone().or(p.home.clone()) {
                    self.go(side, folder, None, window, cx);
                }
            }
            _ => {}
        }
    }

    // MARK: folders

    /// Shows a folder of the pane's place, with the cursor on `focus`.
    fn go(&mut self, side: usize, folder: PlacePath, focus: Option<Name>, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.panes[side];
        let Some(place) = p.place.clone() else { return };
        let again = p.folder.as_ref() == Some(&folder);
        let up = place.parent(&folder).is_some();
        let (tx, mut rx) = mpsc::unbounded::<Result<Vec<Entry>, Result<Listing, Error>>>();
        let reads = folder.clone();
        std::thread::spawn(move || {
            let end = place.list(&reads, &mut |more| tx.unbounded_send(Ok(more)).is_ok());
            let _ = tx.unbounded_send(Err(end));
        });
        let id = p.id;
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(read) = rx.next().await {
                let told = this.update_in(cx, |v, window, cx| match read {
                    Ok(more) => v.read_more(id, more, cx),
                    Err(end) => v.read_end(id, end, window, cx),
                });
                if told.is_err() {
                    break;
                }
            }
        });
        p.note = None;
        p.typed.clear();
        let fresh = Some(List::new(up, p.list.sort, p.list.descending, p.list.hidden));
        p.reading = Some(Reading { folder, fresh, again, focus, _task: task });
        cx.notify();
    }

    fn read_more(&mut self, pane: u64, more: Vec<Entry>, cx: &mut Context<Self>) {
        let side = self.side(pane);
        let p = &mut self.panes[side];
        let Some(r) = &mut p.reading else { return };
        if r.again {
            if let Some(list) = &mut r.fresh {
                list.add(more);
            }
            return;
        }
        if let Some(list) = r.fresh.take() {
            p.list = list;
            p.folder = Some(r.folder.clone());
            p.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        if p.list.add(more) {
            place_cursor(p);
        }
        cx.notify();
    }

    fn read_end(&mut self, pane: u64, end: Result<Listing, Error>, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.side(pane);
        let p = &mut self.panes[side];
        let Some(mut r) = p.reading.take() else { return };
        cx.notify();
        match end {
            Ok(listing) => {
                if let Some(mut list) = r.fresh.take() {
                    if r.again {
                        // As it was: the order may have been changed meanwhile.
                        (list.sort, list.descending, list.hidden) = (p.list.sort, p.list.descending, p.list.hidden);
                        list.keep_marks(&p.list);
                        list.cursor = p.list.cursor;
                        r.focus = r.focus.or_else(|| p.list.entry_at(p.list.cursor).map(|e| e.name.clone()));
                    } else {
                        p.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    p.list = list;
                    p.folder = Some(r.folder.clone());
                }
                p.list.arrange();
                p.reading = Some(r);
                place_cursor(p);
                p.reading = None;
                if !listing.refused.is_empty() {
                    p.note = Some(tf("Ony.Files.Refused", &[&listing.refused.len().to_string()]));
                }
            }
            Err(e @ Error::Ended(_)) => p.lost(why(&e)),
            Err(e) => {
                let text = format!("{}: {}", r.folder.display(), why(&e));
                // The first folder of all: there is none to stay in.
                let home = p.home.clone().filter(|h| p.folder.is_none() && *h != r.folder);
                if let Some(home) = home {
                    self.go(side, home, None, window, cx);
                }
                let p = &mut self.panes[side];
                p.list.arrange();
                p.note = Some(text);
            }
        }
    }

    /// Esc while a long folder is read: what there is stays.
    fn stop_reading(&mut self, side: usize, cx: &mut Context<Self>) -> bool {
        let p = &mut self.panes[side];
        let Some(r) = p.reading.take() else { return false };
        if !r.again && r.fresh.is_none() {
            p.list.arrange();
            p.note = Some(t("Ony.Files.Stopped").to_owned());
        }
        cx.notify();
        true
    }

    fn go_up(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((place, folder)) = self.panes[side].at_work() else { return };
        let Some(parent) = place.parent(&folder) else { return };
        // The folder that was left gets the cursor: the last part of its path.
        let path = folder.bytes();
        let end = path.iter().rposition(|b| !is_separator(*b)).map_or(0, |i| i + 1);
        let start = path[..end].iter().rposition(|b| is_separator(*b)).map_or(0, |i| i + 1);
        let left = Name::new(&path[start..end]).ok();
        self.go(side, parent, left, window, cx);
    }

    /// Return, or a double click: into a folder.
    fn enter(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.panes[side];
        let Some((place, folder)) = p.at_work() else { return };
        let (name, kind) = match p.list.row(p.list.cursor) {
            Some(Row::Up) => return self.go_up(side, window, cx),
            Some(Row::Entry(e)) => (e.name.clone(), e.kind),
            None => return,
        };
        let path = match place.join(&folder, &name) {
            Ok(path) => path,
            Err(e) => return self.say(side, why(&e), cx),
        };
        match kind {
            Kind::Folder => self.go(side, path, None, window, cx),
            // To a folder or not: only its place can tell.
            Kind::Link => {
                let target = path.clone();
                let what = move |place: &dyn Place| Ok(place.stat(&target, true)?.kind == Kind::Folder);
                self.act(side, what, window, cx, move |v, side, folder, window, cx| {
                    if folder {
                        v.go(side, path, None, window, cx);
                    }
                });
            }
            Kind::File | Kind::Other => {}
        }
    }

    fn say(&mut self, side: usize, text: String, cx: &mut Context<Self>) {
        self.panes[side].note = Some(text);
        cx.notify();
    }

    /// Does something in a pane's place on a thread of its own, then `done` with what came of
    /// it. What went wrong is said in the pane; nothing is, when the pane shows another place
    /// by then.
    fn act<T: Send + 'static>(
        &mut self,
        side: usize,
        work: impl FnOnce(&dyn Place) -> Result<T, Error> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, usize, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let p = &mut self.panes[side];
        let Some((place, _)) = p.at_work() else { return };
        p.note = None;
        let id = p.id;
        let (tx, rx) = oneshot::channel();
        let used = place.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work(&*used));
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else { return };
            let _ = this.update_in(cx, |v, window, cx| {
                let side = v.side(id);
                if !v.panes[side].place.as_ref().is_some_and(|now| Arc::ptr_eq(now, &place)) {
                    return;
                }
                match result {
                    Ok(value) => done(v, side, value, window, cx),
                    Err(e @ Error::Ended(_)) => v.panes[side].lost(why(&e)),
                    Err(e) => v.say(side, why(&e), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// After a change in a pane's folder: it is read again there, with the cursor on `focus`,
    /// and in the other pane when that shows the same one.
    fn changed(&mut self, side: usize, focus: Option<Name>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, folder)) = self.panes[side].at_work() else { return };
        let other = 1 - side;
        let twin = self.panes[other].shows == self.panes[side].shows
            && self.panes[other].settled()
            && self.panes[other].at_work().is_some_and(|(_, f)| f == folder);
        if twin {
            self.go(other, folder.clone(), None, window, cx);
        }
        self.go(side, folder, focus, window, cx);
    }

    // MARK: commands

    fn make_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let Some((place, folder)) = self.panes[side].at_work() else { return };
        let (title, ok) = (t("Ony.Files.NewFolder"), t("Ony.Files.NewFolder.Action"));
        self.ask_text(title, "", ok, window, cx, move |v, text, window, cx| {
            let path = Name::new(text.trim()).and_then(|name| Ok((place.join(&folder, &name)?, name)));
            match path {
                Ok((path, name)) => {
                    let make = move |place: &dyn Place| place.make_folder(&path);
                    v.act(side, make, window, cx, move |v, side, (), window, cx| {
                        v.changed(side, Some(name), window, cx);
                    });
                }
                Err(e) => v.say(side, why(&e), cx),
            }
        });
    }

    /// Renames the entry under the cursor, whatever is marked.
    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let p = &self.panes[side];
        let Some((place, folder)) = p.at_work() else { return };
        let Some(old) = p.list.entry_at(p.list.cursor).map(|e| e.name.clone()) else { return };
        let was = old.display();
        let (title, ok) = (tf("Ony.Files.Rename", &[&was]), t("Ony.Files.Rename.Action"));
        self.ask_text(&title, &was.clone(), ok, window, cx, move |v, text, window, cx| {
            // Unchanged, also when the bytes are not what is shown.
            if text == was {
                return;
            }
            let paths = Name::new(text.as_str())
                .and_then(|new| Ok((place.join(&folder, &old)?, place.join(&folder, &new)?, new)));
            match paths {
                Ok((from, to, new)) => {
                    let rename = move |place: &dyn Place| place.rename(&from, &to, false);
                    v.act(side, rename, window, cx, move |v, side, (), window, cx| {
                        v.changed(side, Some(new), window, cx);
                    });
                }
                Err(e) => v.say(side, why(&e), cx),
            }
        });
    }

    /// Deletes what is marked, or what the cursor is on, once the person said so.
    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let p = &self.panes[side];
        let Some((place, folder)) = p.at_work() else { return };
        let chosen = p.list.chosen();
        let title = match &chosen[..] {
            [] => return,
            [one] => tf("Ony.Files.Delete.One", &[&one.name.display()]),
            many => tf("Ony.Files.Delete.Many", &[&many.len().to_string()]),
        };
        let paths: Result<Vec<PlacePath>, Error> = chosen.iter().map(|e| place.join(&folder, &e.name)).collect();
        let paths = match paths {
            Ok(paths) => paths,
            Err(e) => return self.say(side, why(&e), cx),
        };
        let body = tf("Ony.Files.Delete.Body", &[&p.name, &folder.display()]);
        let from = p.shows;
        let items = paths.into_iter().map(|p| Item { into: p.clone(), path: p }).collect();
        let name = p.name.clone();
        let spec = Spec {
            work: Work::Delete,
            from,
            to: from,
            from_name: name.clone(),
            to_name: name,
            folder,
            items,
            marked: true,
        };
        let view = cx.entity().downgrade();
        let back = self.keyboard_back(cx);
        let kept = back.clone();
        let choices = vec![
            Choice::new(t("Delete.Confirm"), Style::Danger, move |window, cx| {
                back(window, cx);
                let _ = view.update(cx, |v, cx| v.begin(spec.clone(), cx));
            }),
            Choice::new(t("Delete.Cancel"), Style::Plain, move |window, cx| kept(window, cx)).on_escape(),
        ];
        // A menu that is closing has the keyboard: the dialog gives it back to the panes.
        window.focus(&self.focus, cx);
        dialogs::ask(window, cx, title, body, choices);
    }

    fn mark(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let title = if on { t("Ony.Files.Select") } else { t("Ony.Files.Unselect") };
        self.ask_text(title, "*", title, window, cx, move |v, text, _, cx| {
            v.panes[side].list.mark_matching(&text, on);
            cx.notify();
        });
    }

    fn go_to_folder(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.panes[side];
        let Some((_, folder)) = p.at_work() else { return };
        let shows = p.shows;
        let (title, ok) = (tf("Ony.Files.GoTo", &[&p.name]), t("Ony.Files.GoTo.Action"));
        self.ask_text(&title, &folder.display(), ok, window, cx, move |v, text, window, cx| {
            match whole_path(shows, &text) {
                Some(folder) => v.go(side, folder, None, window, cx),
                None => v.say(side, t("Ony.Files.WholePath").to_owned(), cx),
            }
        });
    }

    fn copy_path(&mut self, cx: &mut Context<Self>) {
        let p = &self.panes[self.active];
        let Some((place, folder)) = p.at_work() else { return };
        let path = p.list.entry_at(p.list.cursor).and_then(|e| place.join(&folder, &e.name).ok()).unwrap_or(folder);
        cx.write_to_clipboard(ClipboardItem::new_string(path.display()));
    }

    fn sort_by(&mut self, side: usize, column: Column, cx: &mut Context<Self>) {
        let p = &mut self.panes[side];
        p.list.descending = p.list.sort == column && !p.list.descending;
        p.list.sort = column;
        p.list.arrange();
        p.show_cursor();
        cx.notify();
    }

    fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        let hidden = !self.panes[self.active].list.hidden;
        for p in &mut self.panes {
            p.list.hidden = hidden;
            p.list.arrange();
            p.show_cursor();
        }
        Prefs::update(cx, |p| p.set(HIDDEN_PREF, hidden));
        cx.notify();
    }

    fn activate(&mut self, side: usize, cx: &mut Context<Self>) {
        self.panes[self.active].typed.clear();
        self.active = side;
        cx.notify();
    }

    fn swap(&mut self, cx: &mut Context<Self>) {
        self.panes.swap(0, 1);
        cx.notify();
    }

    /// Gives the panes the keyboard once a dialog is closing. It would do so itself, but only
    /// after its last frame, and what is typed until then would be lost.
    fn keyboard_back(&self, cx: &mut Context<Self>) -> Back {
        let view = cx.entity().downgrade();
        Rc::new(move |window, cx| {
            let view = view.clone();
            window.defer(cx, move |window, cx| {
                if let Some(view) = view.upgrade().filter(|_| !window.has_active_dialog(cx)) {
                    let focus = view.read(cx).focus.clone();
                    window.focus(&focus, cx);
                }
            });
        })
    }

    /// A dialog with one line to type. Return is OK.
    fn ask_text(
        &mut self,
        title: &str,
        text: &str,
        ok: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) {
        window.focus(&self.focus, cx);
        let view = cx.entity().downgrade();
        let run = Box::new(move |text: String, window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |v, cx| {
                window.focus(&v.focus, cx);
                run(v, text, window, cx)
            });
        });
        let back = self.keyboard_back(cx);
        let line = cx.new(|cx| Line::new(title.to_owned(), text, ok, run, back.clone(), window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            let (back, answered) = (back.clone(), line.clone());
            dialog
                .w(px(460.))
                .close_button(false)
                .overlay_closable(false)
                .on_cancel(move |_, window, cx| {
                    back(window, cx);
                    true
                })
                // Return, also from the line. The dialog would close by itself, and the line and
                // its answer with it.
                .on_ok(move |_, window, cx| {
                    answered.update(cx, |line, cx| line.answer(window, cx));
                    false
                })
                .child(line.clone())
        });
    }

    // MARK: menus

    fn open_menu(
        &mut self,
        at: MenuAt,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
    ) {
        window.focus(&self.focus, cx);
        let menu = PopupMenu::build(window, cx, build);
        let closed = cx.subscribe_in(&menu, window, |v, menu, _: &DismissEvent, window, cx| {
            if v.menu.as_ref().is_some_and(|m| m.menu == *menu) {
                v.menu = None;
            }
            // What was chosen may have opened a dialog, which then has the keyboard.
            if !window.has_active_dialog(cx) && v.menu.is_none() {
                window.focus(&v.focus, cx);
            }
            cx.notify();
        });
        let focus = menu.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.menu = Some(OpenMenu { at, menu, _closed: closed });
        cx.notify();
    }

    fn choose_place(&mut self, side: usize, cx: &mut Context<Self>) {
        self.activate(side, cx);
        cx.emit(FilesEvent::Choose(self.panes[side].id));
    }

    /// The places a pane can show: this computer, its drives, and the file's connections, each
    /// with its folders, its name and where it is.
    pub fn show_places(
        &mut self,
        pane: u64,
        servers: Vec<(String, String, Source)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shows = self.panes[self.side(pane)].shows;
        let drives = Local.roots();
        let view = cx.entity().downgrade();
        self.open_menu(MenuAt::Pane(pane), window, cx, move |menu, _, _| {
            let here = |label: SharedString, checked: bool, folder: Option<PlacePath>| {
                let view = view.clone();
                PopupMenuItem::new(label).checked(checked).on_click(move |_, window, cx| {
                    let folder = folder.clone();
                    let _ = view.update(cx, |v, cx| v.open_here(v.side(pane), folder, window, cx));
                })
            };
            let mut menu = menu.scrollable(true).max_h(px(420.)).max_w(px(420.)).item(here(
                t("Ony.Files.Here").into(),
                shows == Where::Here,
                None,
            ));
            if drives.len() > 1 {
                for drive in drives {
                    menu = menu.item(here(drive.display().into(), false, Some(drive)));
                }
            }
            if !servers.is_empty() {
                menu = menu.separator();
            }
            for (folders, name, to) in servers {
                let view = view.clone();
                let label = format!("{folders}{name}");
                menu = menu.item(PopupMenuItem::new(label).checked(shows == Where::Server(to)).on_click(
                    move |_, _, cx| {
                        let name = name.clone();
                        let _ = view.update(cx, |v, cx| v.open_server(v.side(pane), to, name, cx));
                    },
                ));
            }
            menu
        });
    }

    /// The menu of a row and of the bar: the same commands.
    fn show_menu(&mut self, at: MenuAt, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let p = &self.panes[side];
        let working = p.at_work().is_some();
        let entry = working && p.list.entry_at(p.list.cursor).is_some();
        let chosen = working && !p.list.chosen().is_empty();
        let (sort, hidden) = (p.list.sort, p.list.hidden);
        let view = cx.entity().downgrade();
        self.open_menu(at, window, cx, move |menu, _, _| {
            type Run = fn(&mut FilesView, &mut Window, &mut Context<FilesView>);
            let item = |label: &'static str, enabled: bool, checked: bool, run: Run| {
                let view = view.clone();
                PopupMenuItem::new(label).disabled(!enabled).checked(checked).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |v, cx| run(v, window, cx));
                })
            };
            menu.item(item(t("Ony.Files.Menu.Copy"), chosen, false, |v, w, cx| v.carry(Work::Copy, w, cx)))
                .item(item(t("Ony.Files.Menu.Move"), chosen, false, |v, w, cx| v.carry(Work::Move, w, cx)))
                .item(item(t("Ony.Files.Menu.Rename"), entry, false, |v, w, cx| v.rename(w, cx)))
                .item(item(t("Ony.Files.Menu.NewFolder"), working, false, |v, w, cx| v.make_folder(w, cx)))
                .item(item(t("Ony.Files.Menu.Delete"), chosen, false, |v, w, cx| v.delete(w, cx)))
                .separator()
                .item(item(t("Ony.Files.Menu.Select"), working, false, |v, w, cx| v.mark(true, w, cx)))
                .item(item(t("Ony.Files.Menu.Unselect"), working, false, |v, w, cx| v.mark(false, w, cx)))
                .item(item(t("Ony.Files.Menu.Invert"), working, false, |v, _, cx| {
                    v.panes[v.active].list.invert();
                    cx.notify();
                }))
                .separator()
                .item(item(t("Ony.Files.SortName"), true, sort == Column::Name, |v, _, cx| {
                    v.sort_by(v.active, Column::Name, cx)
                }))
                .item(item(t("Ony.Files.SortSize"), true, sort == Column::Size, |v, _, cx| {
                    v.sort_by(v.active, Column::Size, cx)
                }))
                .item(item(t("Ony.Files.SortModified"), true, sort == Column::Modified, |v, _, cx| {
                    v.sort_by(v.active, Column::Modified, cx)
                }))
                .item(item(t("Ony.Files.Hidden"), true, hidden, |v, _, cx| v.toggle_hidden(cx)))
                .separator()
                .item(item(t("Ony.Files.Menu.GoTo"), working, false, |v, w, cx| v.go_to_folder(v.active, w, cx)))
                .item(item(t("Ony.Files.Menu.CopyPath"), working, false, |v, _, cx| v.copy_path(cx)))
                .item(item(t("Ony.Files.Menu.Again"), true, false, |v, w, cx| v.again(v.active, w, cx)))
                .item(item(t("Ony.Files.Menu.Swap"), true, false, |v, _, cx| v.swap(cx)))
        });
    }

    // MARK: keys

    /// Whether the key was one of the panes'.
    pub(crate) fn key(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let side = self.active;
        let key = k.key.as_str();
        if m.alt && !m.control && !m.platform {
            match key {
                _ if self.answer_key(key, window, cx) => {}
                "f1" => self.choose_place(0, cx),
                "f2" => self.choose_place(1, cx),
                _ => return false,
            }
            return true;
        }
        if (m.control || (mac && m.platform)) && !m.alt && !m.shift {
            match key {
                "left" => self.activate(0, cx),
                "right" => self.activate(1, cx),
                "r" => self.again(side, window, cx),
                "u" => self.swap(cx),
                // Where F5 to F9 are media keys.
                "5" | "6" | "7" | "8" | "9" if m.platform => return self.function(key, window, cx),
                _ => return false,
            }
            return true;
        }
        if m.control || m.platform {
            return false;
        }
        // Under the glass of a pane on its way somewhere, the list is not there to work on:
        // Escape stops, F10 closes the tab, and the rest waits.
        if self.waiting(side).is_some() && key != "escape" && key != "f10" {
            return true;
        }
        // F6 with Shift, as in other file managers: in its folder, whatever the other pane shows.
        if key == "f6" && m.shift {
            self.panes[side].typed.clear();
            self.rename(window, cx);
            return true;
        }
        if let Some(number) = key.strip_prefix('f').filter(|n| !n.is_empty() && !m.shift) {
            return self.function(number, window, cx);
        }
        let p = &mut self.panes[side];
        let last = p.list.len() as isize;
        let by = match key {
            "up" => Some(-1),
            "down" => Some(1),
            "pageup" => Some(-p.page()),
            "pagedown" => Some(p.page()),
            "home" => Some(-last),
            "end" => Some(last),
            _ => None,
        };
        if let Some(by) = by {
            p.typed.clear();
            self.move_cursor(side, by, cx);
            return true;
        }
        match key {
            // For a button of the tab that has the keyboard, not for the panes.
            "enter" | "space" if !self.focus.is_focused(window) => return false,
            "enter" => self.enter(side, window, cx),
            "backspace" if !p.typed.is_empty() => {
                p.typed.pop();
            }
            "backspace" => self.go_up(side, window, cx),
            "insert" | "space" => {
                p.typed.clear();
                p.list.toggle(p.list.cursor);
                self.move_cursor(side, 1, cx);
            }
            "delete" => self.delete(window, cx),
            "escape" => {
                // What is to be seen goes first: a folder may be read again without a sign of it.
                if p.typed.is_empty() && self.close_report(cx).is_none() && !self.stop_reading(side, cx) {
                    self.panes[side].note = None;
                }
                self.panes[side].typed.clear();
            }
            _ => return self.typed(side, k, window, cx),
        }
        cx.notify();
        true
    }

    /// A character: part of a name to go to, or one of the marking keys.
    fn typed(&mut self, side: usize, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = k.key_char.clone().unwrap_or_else(|| k.key.clone());
        if text.chars().count() != 1 || text.chars().any(char::is_control) {
            return false;
        }
        let p = &mut self.panes[side];
        // Within a name, `-` is a character as any other.
        let more = format!("{}{text}", p.typed);
        let goes_on = !p.typed.is_empty() && p.list.seek(&more);
        if !goes_on {
            match text.as_str() {
                "+" => self.mark(true, window, cx),
                "-" => self.mark(false, window, cx),
                "*" => {
                    p.list.invert();
                    cx.notify();
                }
                _ if p.typed.is_empty() && p.list.seek(&text) => p.typed = text,
                // No such name: what was typed so far stays.
                _ => {}
            }
        } else {
            p.typed = more;
        }
        self.cursor_moved(side);
        cx.notify();
        true
    }

    /// A key of the bar, by its number.
    fn function(&mut self, number: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.panes[self.active].typed.clear();
        match number {
            "5" => self.carry(Work::Copy, window, cx),
            "6" => self.carry(Work::Move, window, cx),
            "7" => self.make_folder(window, cx),
            "8" => self.delete(window, cx),
            "9" => self.show_menu(MenuAt::Bar, window, cx),
            "10" => cx.emit(FilesEvent::Close),
            _ => return false,
        }
        true
    }

    fn move_cursor(&mut self, side: usize, by: isize, cx: &mut Context<Self>) {
        self.panes[side].list.move_by(by);
        self.cursor_moved(side);
        cx.notify();
    }

    /// The person moved the cursor: a folder still being read does not move it again.
    fn cursor_moved(&mut self, side: usize) {
        let p = &mut self.panes[side];
        if let Some(r) = &mut p.reading {
            r.focus = None;
        }
        p.show_cursor();
    }

    fn click_row(&mut self, pane: u64, ix: usize, e: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.side(pane);
        self.activate(side, cx);
        window.focus(&self.focus, cx);
        let m = e.modifiers();
        let list = &mut self.panes[side].list;
        if m.shift {
            list.mark_to(ix);
        } else {
            list.cursor = ix;
            if m.secondary(cx) {
                list.toggle(ix);
            }
        }
        self.cursor_moved(side);
        if e.click_count() == 2 && !m.modified() {
            self.enter(side, window, cx);
        }
        cx.notify();
    }

    // MARK: drawing

    fn render_pane(&self, side: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let p = &self.panes[side];
        let (id, active) = (p.id, side == self.active);
        let path = p.reading.as_ref().filter(|r| !r.again).map(|r| &r.folder).or(p.folder.as_ref());
        let path = path.map(|f| f.display()).unwrap_or_default();
        let protocol = if p.shows == Where::Here { "ui-icons/folder.svg" } else { "ui-icons/protocol-sftp.svg" };
        let menu = self.menu.as_ref().filter(|m| matches!(m.at, MenuAt::Pane(of) if of == id)).map(|m| m.menu.clone());
        div()
            .id(("files-pane", side))
            .test_support()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(ui::SM)
                    .h(ui::HEADER)
                    .px(ui::SM)
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(if active { theme.list_active } else { theme.title_bar })
                    .child(
                        Button::new(("files-place", side))
                            .small()
                            .flex_none()
                            .max_w(relative(0.5))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(ui::XS)
                                    .min_w_0()
                                    .child(picture(protocol).size(ui::ICON))
                                    .child(div().min_w_0().truncate().child(p.name.clone()))
                                    .child(Icon::new(Lucide::ChevronDown).xsmall()),
                            )
                            .tooltip(t("Ony.Files.Choose"))
                            .on_click(cx.listener(move |v, _, _, cx| v.choose_place(v.side(id), cx))),
                    )
                    .child(
                        div()
                            .id(("files-path", side))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .cursor_pointer()
                            .child(path)
                            .on_click(cx.listener(move |v, _, window, cx| {
                                let side = v.side(id);
                                v.activate(side, cx);
                                v.go_to_folder(side, window, cx);
                            })),
                    ),
            )
            .children(menu.map(|m| hanging(anchored().snap_to_window_with_margin(px(8.)).child(m))))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.render_columns(side, cx))
                    .children(self.render_state(side, cx))
                    .child(self.render_list(side, cx))
                    .children(self.render_waiting(side)),
            )
            .child(self.render_footer(side, cx))
    }

    /// What a pane is waiting for, when it is on its way to a folder it does not show yet:
    /// connecting, or reading one. A folder read again keeps its list in view meanwhile.
    pub(crate) fn waiting(&self, side: usize) -> Option<String> {
        let p = &self.panes[side];
        if matches!(p.phase, Phase::Connecting) {
            return Some(tf("Ony.Files.Connecting", &[&p.name]));
        }
        p.reading.as_ref().filter(|r| !r.again).map(|_| tf("Ony.Files.Reading", &[&p.list.count().to_string()]))
    }

    /// A dark glass over the list while the pane waits, with a spinner and what it waits for,
    /// taking the mouse: what is under it is on its way out.
    fn render_waiting(&self, side: usize) -> Option<AnyElement> {
        let said = self.waiting(side)?;
        let stops = self.panes[side].reading.is_some();
        let light = gpui_kit::white();
        Some(
            div()
                .id(("files-waiting", side))
                .test_support()
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui_kit::black().opacity(0.45))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(ui::SM)
                .child(spinner::Spinner::new().large().color(light))
                .child(div().text_sm().text_color(light).child(said))
                .when(stops, |d| {
                    d.child(div().text_xs().text_color(light.opacity(0.7)).child(t("Ony.Files.EscapeStops")))
                })
                .into_any_element(),
        )
    }

    fn render_columns(&self, side: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let list = &self.panes[side].list;
        let (sort, descending) = (list.sort, list.descending);
        let id = self.panes[side].id;
        let header = |name: &'static str, label: &'static str, column: Column| {
            div()
                .id((name, side))
                .test_support()
                .flex()
                .items_center()
                .gap(ui::XS)
                .cursor_pointer()
                .child(label)
                .when(sort == column, |d| {
                    let arrow = if descending { Lucide::ChevronDown } else { Lucide::ChevronUp };
                    d.child(Icon::new(arrow).xsmall())
                })
                .on_click(cx.listener(move |v, _, window, cx| {
                    window.focus(&v.focus, cx);
                    v.sort_by(v.side(id), column, cx)
                }))
        };
        div()
            .flex()
            .flex_none()
            .h(ui::ROW)
            .px(ui::SM)
            .gap(ui::SM)
            .text_xs()
            .text_color(theme.muted_foreground)
            .border_b_1()
            .border_color(theme.border)
            .child(header("files-by-name", t("Ony.Files.Name"), Column::Name).flex_1().min_w_0())
            .child(header("files-by-size", t("Ony.Files.Size"), Column::Size).justify_end().w(SIZE).flex_none())
            .child(header("files-by-date", t("Ony.Files.Modified"), Column::Modified).w(DATE).flex_none())
    }

    /// Why there is no server, and what can be done about it.
    fn render_state(&self, side: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let p = &self.panes[side];
        let id = p.id;
        let strip = || div().flex().flex_col().flex_none().items_start().gap_2().p(ui::SM).text_sm();
        match &p.phase {
            Phase::Up => None,
            // Said on the glass over the list.
            Phase::Connecting => None,
            Phase::Down { why, changed } => {
                let strip = strip().bg(theme.danger.opacity(0.15));
                let Where::Server(to) = p.shows else { return Some(strip.child(why.clone()).into_any_element()) };
                let again = Button::new(("files-reconnect", side)).small().label(t("Ony.Tab.Reconnect")).on_click(
                    cx.listener(move |v, _, window, cx| {
                        window.focus(&v.focus, cx);
                        v.again(v.side(id), window, cx)
                    }),
                );
                let Some(changed) = changed.clone() else {
                    return Some(strip.child(why.clone()).child(again).into_any_element());
                };
                let host = changed.host.clone();
                Some(
                    strip
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tf("Ony.HostKey.ChangedTitle", &[&changed.host])),
                        )
                        .child(tf("Ony.HostKey.ChangedBody", &[&changed.key_type]))
                        .child(div().font_family(crate::fonts::MONO).child(changed.fingerprint))
                        .child(
                            Button::new(("files-forget-key", side))
                                .small()
                                .danger()
                                .label(t("Ony.HostKey.Forget"))
                                .on_click(cx.listener(move |v, _, window, cx| {
                                    window.focus(&v.focus, cx);
                                    cx.emit(FilesEvent::Forget { pane: id, to, host: host.clone() });
                                })),
                        )
                        .into_any_element(),
                )
            }
        }
    }

    fn render_list(&self, side: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.panes[side];
        let id = p.id;
        let rows = uniform_list(
            ("files-list", side),
            p.list.len(),
            cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                range.filter_map(|ix| v.render_row(side, ix, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&p.scroll)
        .size_full();
        let part = div()
            .id(("files-rows", side))
            .test_support()
            .flex_1()
            .min_h_0()
            .when(!matches!(p.phase, Phase::Up), |d| d.opacity(0.5))
            .child(rows)
            // Beside the rows too: an empty folder has a menu and can be chosen.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, window, cx| {
                    v.activate(v.side(id), cx);
                    window.focus(&v.focus, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, e: &MouseDownEvent, window, cx| {
                    v.activate(v.side(id), cx);
                    v.show_menu(MenuAt::Pointer(e.position), window, cx);
                }),
            );
        self.droppable(part, id, Landing::Pane, cx)
    }

    fn render_row(&self, side: usize, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let p = &self.panes[side];
        let row = p.list.row(ix)?;
        let id = p.id;
        let (name, size, date, kind, marked) = match row {
            Row::Up => ("..".to_owned(), String::new(), String::new(), Kind::Folder, false),
            Row::Entry(e) => {
                let size = match e.kind {
                    Kind::Folder => t("Ony.Files.Folder").to_owned(),
                    Kind::Link => t("Ony.Files.Link").to_owned(),
                    Kind::Other => String::new(),
                    Kind::File => files_list::size(e.size),
                };
                let date = e.modified.map(when).unwrap_or_default();
                (e.name.display(), size, date, e.kind, p.list.is_marked(&e.name))
            }
        };
        let cursor = ix == p.list.cursor;
        let icon = match kind {
            Kind::Folder => picture(folder_picture(false)).text_color(theme.blue),
            Kind::Link => Icon::new(Lucide::Link).text_color(theme.cyan),
            _ => Icon::new(Lucide::File).text_color(theme.muted_foreground),
        };
        let (entry, landing) = match row {
            Row::Up => (None, Some(Landing::Up)),
            Row::Entry(e) => (Some(&e.name), (kind == Kind::Folder).then(|| Landing::Folder(e.name.clone()))),
        };
        let shown = div()
            .id((if side == 0 { "files-left" } else { "files-right" }, ix))
            .test_support()
            .flex()
            .w_full()
            .h(ui::ROW)
            .items_center()
            .gap(ui::SM)
            .px(ui::SM)
            .text_size(px(13.))
            .border_1()
            // The cursor of the pane without the keyboard is an outline.
            .border_color(if cursor { theme.list_active_border } else { transparent_black() })
            .when(cursor && side == self.active, |d| d.bg(theme.list_active))
            .when(!cursor, |d| d.hover(|s| s.bg(theme.list_hover)))
            .when(marked, |d| d.text_color(theme.warning).font_weight(FontWeight::SEMIBOLD))
            .child(icon.size(ui::ICON).flex_none())
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(div().flex_none().w(SIZE).flex().justify_end().text_xs().child(size))
            .child(div().flex_none().w(DATE).text_xs().whitespace_nowrap().child(date))
            .on_click(cx.listener(move |v, e: &ClickEvent, window, cx| v.click_row(id, ix, e, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, _, _, cx| {
                    // The menu is the list's, which gets the click after this.
                    let side = v.side(id);
                    v.panes[side].list.cursor = ix;
                    v.cursor_moved(side);
                    cx.notify();
                }),
            );
        let shown = match entry {
            Some(name) => self.draggable(shown, id, name, cx),
            None => shown,
        };
        Some(match landing {
            Some(at) => self.droppable(shown, id, at, cx).into_any_element(),
            None => shown.into_any_element(),
        })
    }

    fn render_footer(&self, side: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let p = &self.panes[side];
        let marked = p.list.marked_totals();
        let (text, bad) = if !p.typed.is_empty() {
            (tf("Ony.Files.Typed", &[&p.typed]), false)
        } else if let Some(note) = &p.note {
            (note.clone(), true)
        } else if p.reading.as_ref().is_some_and(|r| !r.again) {
            (tf("Ony.Files.Reading", &[&p.list.count().to_string()]), false)
        } else if marked.count > 0 {
            let (n, of) = (marked.count.to_string(), p.list.count().to_string());
            (tf("Ony.Files.Selected", &[&n, &of, &files_list::size(marked.bytes)]), false)
        } else if p.folder.is_none() {
            (String::new(), false)
        } else if p.list.left_out() > 0 {
            let (n, out) = (p.list.count().to_string(), p.list.left_out().to_string());
            (tf("Ony.Files.CountHidden", &[&n, &out]), false)
        } else {
            (tf("Ony.Files.Count", &[&p.list.count().to_string()]), false)
        };
        div()
            .id(("files-footer", side))
            .flex()
            .flex_none()
            .items_center()
            .min_h(ui::ROW)
            .px(ui::SM)
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .text_color(if bad { theme.danger } else { theme.muted_foreground })
            .child(div().flex_1().min_w_0().child(text))
            .when_some(self.unencrypted_share(side), |d, share| {
                d.child(
                    div()
                        .id(("files-unencrypted", side))
                        .flex_none()
                        .text_color(theme.warning)
                        .child(tf("Ony.Files.Smb.Unencrypted", &[&share])),
                )
            })
    }

    /// The SMB share a pane is in, when it was reached without encryption: said for as long
    /// as the pane is there.
    fn unencrypted_share(&self, side: usize) -> Option<String> {
        let p = &self.panes[side];
        let plain = p.session.as_ref()?.unencrypted();
        let folder = p.folder.as_ref()?.display();
        let share = folder.trim_start_matches('/').split('/').next()?.to_owned();
        plain.iter().any(|s| s.eq_ignore_ascii_case(&share)).then_some(share)
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let keys: [(&'static str, &'static str); 6] = [
            ("5", t("Ony.Files.Bar.Copy")),
            ("6", t("Ony.Files.Bar.Move")),
            ("7", t("Ony.Files.Bar.NewFolder")),
            ("8", t("Ony.Files.Bar.Delete")),
            ("9", t("Ony.Files.Bar.Menu")),
            ("10", t("Ony.Files.Bar.Close")),
        ];
        let border = cx.theme().border;
        div().flex().flex_none().gap(ui::XS).px(ui::SM).py(ui::XS).border_t_1().border_color(border).children(
            keys.into_iter().map(|(number, label)| {
                Button::new(SharedString::from(format!("files-f{number}")))
                    .ghost()
                    .small()
                    .flex_1()
                    .label(format!("{number} {label}"))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        window.focus(&v.focus, cx);
                        v.function(number, window, cx);
                    }))
            }),
        )
    }
}

/// The columns beside the name.
const SIZE: Pixels = px(72.);
const DATE: Pixels = px(124.);

impl Render for FilesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let floating = self.menu.as_ref().and_then(|m| {
            let at = anchored().snap_to_window_with_margin(px(8.));
            match m.at {
                MenuAt::Pane(_) => None,
                MenuAt::Bar => Some(at.anchor(Anchor::BottomLeft).child(m.menu.clone())),
                MenuAt::Pointer(p) => Some(at.position(p).child(m.menu.clone())),
            }
        });
        div()
            .id("files-tab")
            .on_drag_move(FilesView::wake_pointer)
            .test_support()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                // A menu has the keyboard first; what it leaves is not for the panes under it.
                if v.menu.is_none() && v.key(&e.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.background)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_pane(0, cx))
                    .child(div().flex_none().w(px(1.)).h_full().bg(theme.border))
                    .child(self.render_pane(1, cx)),
            )
            .children(self.render_work(cx))
            .children(floating.map(hanging))
            .child(self.render_bar(cx))
    }
}

/// A menu where it stands among its neighbours, over them and taking no room.
fn hanging(menu: Anchored) -> impl IntoElement {
    div().relative().flex_none().h(px(0.)).child(deferred(menu).with_priority(1))
}

/// Puts the cursor where the reading wants it, once that entry has been read.
fn place_cursor(p: &mut Pane) {
    if let Some(r) = &mut p.reading {
        if r.focus.as_ref().is_some_and(|name| p.list.go_to(name)) {
            r.focus = None;
            p.show_cursor();
        }
    }
}

fn open(session: Session) -> Result<(Server, PlacePath), Error> {
    let session = Arc::new(session);
    let home = Remote::new(session.clone()).home()?;
    Ok((Server::Ssh(session), home))
}

/// Signs in to an SMB server, asking for the password first when there is none.
fn open_smb(mut config: ony_smb::Config, ask: &dyn Fn(crate::connect::Ask)) -> Result<(Server, PlacePath), Error> {
    if config.password.is_empty() {
        let (reply, answer) = std::sync::mpsc::channel();
        let who = format!("{}@{}", config.username, config.host);
        ask(crate::connect::Ask {
            prompt: tf("Ony.Files.Smb.PasswordFor", &[&who]),
            reply,
            visible: false,
            pane: None,
        });
        match answer.recv() {
            Ok(Some(password)) => config.password = password,
            _ => return Err(Error::Server { code: 0, message: t("Ony.Files.GivenUp").to_owned() }),
        }
    }
    let smb = ony_smb::Smb::connect(&config).map_err(|e| Error::Server { code: 0, message: smb_why(&e) })?;
    let smb = Arc::new(smb);
    let home = smb.home()?;
    Ok((Server::Smb(smb), home))
}

/// Why SMB did not sign in, with what to change.
pub(crate) fn smb_why(e: &ony_smb::ConnectError) -> String {
    use ony_smb::ConnectError as E;
    match e {
        E::NoUser => t("Ony.Files.Smb.NoUser").to_owned(),
        E::SignIn => t("Ony.Files.Smb.SignIn").to_owned(),
        E::Guest => t("Ony.Files.Smb.Guest").to_owned(),
        E::Encryption => t("Ony.Files.Smb.Encryption").to_owned(),
        E::Unreachable(said) => tf("Ony.Files.Smb.Unreachable", &[said]),
        E::Other(said) => said.clone(),
    }
}

/// A path as typed, when it is a whole one: a part of one would mean one thing here and another
/// there.
fn whole_path(place: Where, text: &str) -> Option<PlacePath> {
    let text = text.trim();
    let whole = match place {
        Where::Here => std::path::Path::new(text).is_absolute(),
        Where::Server(_) => text.starts_with('/'),
    };
    whole.then(|| PlacePath::new(text))
}

type Arriving = oneshot::Receiver<(Result<(Server, PlacePath), Error>, String)>;

/// Waits for ssh to log on, or SMB to sign in, on a thread of its own: as long as the person
/// takes to answer the questions. Told with what ssh said meanwhile.
fn log_on(opened: Opened) -> (Arc<Link>, Arriving) {
    let (tx, rx) = oneshot::channel();
    match opened.how {
        How::Ssh { mut starting, broker } => {
            let link = Arc::new(Link { canceller: Some(starting.canceller()), _broker: Some(broker) });
            std::thread::spawn(move || {
                let opened = starting.finish().and_then(open);
                let _ = tx.send((opened, starting.said()));
            });
            (link, rx)
        }
        How::Smb { config, ask } => {
            std::thread::spawn(move || {
                let _ = tx.send((open_smb(config, &*ask), String::new()));
            });
            (Arc::new(Link { canceller: None, _broker: None }), rx)
        }
    }
}

fn is_separator(b: u8) -> bool {
    b == b'/' || (cfg!(windows) && b == b'\\')
}

/// An error as the pane says it.
fn why(e: &Error) -> String {
    match e {
        Error::NotFound => t("Ony.Files.Why.NotFound").to_owned(),
        Error::Denied => t("Ony.Files.Why.Denied").to_owned(),
        Error::Exists => t("Ony.Files.Why.Exists").to_owned(),
        Error::Ended(said) if said.is_empty() => t("Ony.Tab.Ended").to_owned(),
        Error::Ended(said) => format!("{} {said}", t("Ony.Tab.Ended")),
        Error::BadName(name) => tf("Ony.Files.Why.BadName", &[name]),
        other => other.to_string(),
    }
}

/// A file's date, in this computer's time.
fn when(secs: i64) -> String {
    use chrono::TimeZone;
    let at = chrono::Local.timestamp_opt(secs, 0).single();
    at.map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

/// Gives the panes the keyboard.
type Back = Rc<dyn Fn(&mut Window, &mut App)>;

type Answer = Box<dyn Fn(String, &mut Window, &mut App)>;

/// The content of a dialog that asks for one line.
struct Line {
    title: String,
    ok: &'static str,
    input: Entity<InputState>,
    run: Answer,
    /// Gives the keyboard back: Cancel.
    back: Back,
}

impl Line {
    fn new(
        title: String,
        text: &str,
        ok: &'static str,
        run: Answer,
        back: Back,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Line {
        let text = text.to_owned();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        // Once the dialog is there, which takes the keyboard as it opens.
        let typing = input.clone();
        window.defer(cx, move |window, cx| {
            typing.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
        Line { title, ok, input, run, back }
    }

    fn answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        window.close_dialog(cx);
        (self.run)(text, window, cx);
    }
}

impl Render for Line {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(self.title.clone()))
            .child(Input::new(&self.input))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("files-line-cancel").label(t("Delete.Cancel")).on_click(cx.listener(
                        |line, _, window, cx| {
                            window.close_dialog(cx);
                            (line.back)(window, cx);
                        },
                    )))
                    .child(
                        Button::new("files-line-ok")
                            .primary()
                            .label(self.ok)
                            .on_click(cx.listener(|line, _, window, cx| line.answer(window, cx))),
                    ),
            )
    }
}

/// For the tests.
#[cfg(test)]
impl FilesView {
    /// A pane's server without ssh: a session of the test server.
    pub fn attach(&mut self, side: usize, session: Session, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.panes[side];
        p._starting = None;
        p.link = None;
        let id = p.id;
        let name = SharedString::from("test");
        p.name = name;
        self.arrived(id, open(session), "", window, cx);
    }

    /// A server in a pane, which transfers reach too.
    pub fn attach_server(
        &mut self,
        side: usize,
        to: Source,
        root: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = ony_sftp::test_server::connect(root, Default::default()).unwrap();
        self.panes[side] = Pane::new(self.panes[side].id, false);
        self.panes[side].shows = Where::Server(to);
        self.serve(to, root, Default::default());
        self.attach(side, session, window, cx);
    }

    pub fn show_folder(&mut self, side: usize, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.go(side, PlacePath::new(folder), None, window, cx);
    }

    pub fn active_side(&self) -> usize {
        self.active
    }

    pub fn folder(&self, side: usize) -> String {
        self.panes[side].folder.as_ref().map(|f| f.display()).unwrap_or_default()
    }

    /// What has been typed of a name to jump to.
    pub fn typed_so_far(&self, side: usize) -> String {
        self.panes[side].typed.clone()
    }

    /// The names shown, once nothing is being read.
    pub fn names(&self, side: usize) -> Option<Vec<String>> {
        let p = &self.panes[side];
        (p.reading.is_none() && p.folder.is_some())
            .then(|| (0..p.list.len()).filter_map(|i| p.list.entry_at(i)).map(|e| e.name.display()).collect())
    }

    pub fn at_cursor(&self, side: usize) -> String {
        let list = &self.panes[side].list;
        list.entry_at(list.cursor).map_or("..".to_owned(), |e| e.name.display())
    }

    pub fn chosen(&self, side: usize) -> Vec<String> {
        self.panes[side].list.chosen().iter().map(|e| e.name.display()).collect()
    }

    pub fn note(&self, side: usize) -> Option<String> {
        self.panes[side].note.clone()
    }

    pub fn down(&self, side: usize) -> Option<String> {
        match &self.panes[side].phase {
            Phase::Down { why, .. } => Some(why.clone()),
            _ => None,
        }
    }

    /// The server goes away.
    pub fn hang_up(&mut self, side: usize) {
        if let Some(Server::Ssh(s)) = &self.panes[side].session {
            s.close();
        }
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }
}
