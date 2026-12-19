// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A database tab: the object list on the left, the query over the results on the right.
//!
//! The session is an `ony_db::Connection` on a thread of its own; this view only sends it
//! requests and draws what comes back, so a slow server never holds up the window. The list
//! loads each level the first time it is opened. A run streams its rows into the grid as they
//! arrive, keeps at most the row limit of each result, and can be stopped.
//!
//! A server connection without a password, as Quick Connect makes them, starts on a sign-in
//! form, and so does one that failed to connect, filled in with what was tried. What is typed
//! there is for the tab only: the connection in the file is left as it is.
//!
//! A read-only connection asks before running SQL that is not plainly a query (see
//! `ony_db::readonly`); where the engine can, the session itself refuses changes as well.
//!
//! The query panel has tabs of its own, each with its text and, once opened from or saved
//! to one, its `.sql` file. Run sends the selected text when there is a selection, else the
//! whole tab. The tabs are kept with the connection (`OnyDbQueries`, see [`Saved`]) and come
//! back when it is opened again; the workspace writes them, on `DbEvent::Queries`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{self, Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::table::{Column as GridColumn, DataTable, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_db::export;

use crate::sql_complete::{Catalog, SharedCatalog, SqlCompletion};
use ony_db::readonly::{verdict, Verdict};
use ony_db::{Column, Connection, Engine, Event, Object, ObjectKind, Run, Target, Value, DEFAULT_LIMIT};
use serde::{Deserialize, Serialize};

use crate::assets::Lucide;
use crate::dialogs::{self, Choice, Style};
use crate::sidebar::picture;
use crate::strings::{t, tf};

actions!(ony_db, [RunQuery]);

/// The key context around a database tab.
const KEY_CONTEXT: &str = "OnyDatabase";

/// Shift-Return in the query panel runs, as Cmd-Return does. The binding names the editor
/// inside a database tab, so it is as deep as the editor's own Shift-Return (a new line)
/// and, bound after it, wins there; anywhere else Shift-Return is left alone.
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("shift-enter", RunQuery, Some(&format!("{KEY_CONTEXT} > Input")))]);
}

/// What a tab connects to, from its connection.
pub fn target(doc: &ony_core::Document, node: ony_core::NodeId) -> Target {
    let c = doc.cons();
    let engine = Engine::from_protocol(c.protocol_type(node));
    Target {
        engine,
        host: c.hostname(node).to_owned(),
        port: u16::try_from(c.port(node)).unwrap_or(0),
        user: c.username(node).to_owned(),
        password: doc.decrypt_secret(c.encrypted_password(node)).unwrap_or_default(),
        database: c.db_name(node).to_owned(),
        tls: match c.db_tls(node) {
            "prefer" => ony_db::Tls::Prefer,
            "off" => ony_db::Tls::Off,
            _ => ony_db::Tls::Require,
        },
        trust_server_certificate: c.db_trust_cert(node),
        pinned_certificate: Some(c.db_certificate(node)).filter(|s| !s.is_empty()).map(str::to_owned),
        read_only: c.db_read_only(node),
        local_port: None,
    }
}

/// A level of the list that is loaded the first time it is opened.
enum Load<T> {
    No,
    Loading,
    Done(T),
    Failed(String),
}

struct Schema {
    name: String,
    open: bool,
    objects: Load<Vec<Object>>,
}

struct Database {
    name: String,
    open: bool,
    /// Engines with schemas list them under each database; the others list objects there.
    schemas: Load<Vec<Schema>>,
    objects: Load<Vec<Object>>,
}

/// A row of the list as drawn: where it is, how deep, and what it shows.
#[derive(Clone)]
enum Row {
    Database { db: usize },
    Schema { db: usize, schema: usize },
    Object { db: usize, schema: Option<usize>, object: usize },
    Note { text: String, error: bool },
}

#[derive(PartialEq)]
enum Phase {
    /// Waiting for a password, or for the sign-in form after a failure (see `SignIn`).
    SignIn,
    Connecting,
    Up,
    Failed(String),
}

/// The sign-in form of a server connection.
struct SignIn {
    user: Entity<InputState>,
    password: Entity<InputState>,
    database: Entity<InputState>,
    trust: bool,
    _subscriptions: Vec<Subscription>,
}

/// A tab of the query panel.
struct Query {
    name: String,
    /// The `.sql` file it was opened from or last saved to.
    file: Option<PathBuf>,
    /// The text as last read from or written to `file`, to tell whether closing loses work.
    in_file: Option<String>,
    editor: Entity<EditorState>,
    _changed: Subscription,
}

/// A database tab's query tabs as the connection keeps them (`OnyDbQueries`): JSON, so a
/// later Ony can add to it and an older one still reads what it knows.
#[derive(Serialize, Deserialize, Default, PartialEq, Debug)]
pub struct Saved {
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub tabs: Vec<SavedQuery>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct SavedQuery {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sql: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

impl Saved {
    /// What the connection holds; anything unreadable is no queries, not an error: the tab
    /// opens with an empty query as it did before there was anything to keep.
    pub fn read(json: &str) -> Saved {
        serde_json::from_str(json).unwrap_or_default()
    }

    /// How it is written. "" for nothing worth keeping, one empty query with no file, so
    /// opening a connection and closing it again leaves the file as it was.
    pub fn write(&self) -> String {
        let nothing = match &self.tabs[..] {
            [] => true,
            [only] => only.sql.trim().is_empty() && only.file.is_none(),
            _ => false,
        };
        if nothing {
            String::new()
        } else {
            serde_json::to_string(self).unwrap_or_default()
        }
    }
}

/// How long after the last keystroke the queries are handed to the workspace to keep.
const QUERIES_SETTLE: Duration = Duration::from_millis(500);

/// One result of a run.
struct ResultSet {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    truncated: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Result(usize),
    Messages,
}

enum Status {
    Idle,
    Running { since: Instant },
    Done { elapsed: Duration },
    Cancelled,
    Failed,
}

/// The grid's rows: the shown result's, as text.
pub struct Grid {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    widths: Vec<Pixels>,
    /// Columns of a number type, right-aligned. From the type as well as the values, because
    /// PostgreSQL's driver gets every value as text.
    numeric: Vec<bool>,
    /// The column of the cell last right-clicked, for the menu's Copy value: the table tells
    /// its menu only the row.
    menu_col: Option<usize>,
    /// The tab, for the menu's Export to CSV.
    view: WeakEntity<DbView>,
}

impl Grid {
    fn set(&mut self, columns: &[Column], rows: &[Vec<Value>]) {
        self.widths = columns
            .iter()
            .enumerate()
            .map(|(i, c)| {
                // Wide enough for the name and the first rows, within bounds.
                let longest = rows
                    .iter()
                    .take(200)
                    .map(|r| r.get(i).map_or(0, |v| v.display().chars().count()))
                    .chain([c.name.chars().count() + 2])
                    .max()
                    .unwrap_or(4);
                px((longest as f32 * 7.6 + 24.).clamp(64., 420.))
            })
            .collect();
        self.numeric = columns.iter().map(|c| numeric_type(&c.type_name)).collect();
        self.columns = columns.to_vec();
        self.rows = rows.to_vec();
    }
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> GridColumn {
        let c = &self.columns[col_ix];
        GridColumn::new(SharedString::from(format!("c{col_ix}")), c.name.clone())
            .width(self.widths.get(col_ix).copied().unwrap_or(px(120.)))
            .resizable(true)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let value = self.rows.get(row_ix).and_then(|r| r.get(col_ix));
        let text = value.map(|v| v.display().into_owned()).unwrap_or_default();
        let theme = cx.theme();
        let number = matches!(value, Some(Value::Int(_) | Value::Float(_) | Value::Decimal(_)))
            || (matches!(value, Some(Value::Text(_))) && self.numeric.get(col_ix).copied().unwrap_or(false));
        let menu_col = col_ix;
        let color = match value {
            Some(Value::Null) => theme.muted_foreground,
            _ if number => theme.cyan,
            Some(Value::Bool(_)) => theme.magenta,
            Some(Value::Temporal(_)) => theme.yellow,
            Some(Value::Bytes(_)) => theme.green,
            _ => theme.foreground,
        };
        div()
            .id(("db-cell", row_ix * 4096 + col_ix % 4096))
            .test_support()
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |grid: &mut TableState<Grid>, _, _, _| grid.delegate_mut().menu_col = Some(menu_col)),
            )
            .truncate()
            .text_color(color)
            .when(matches!(value, Some(Value::Null)), |d| d.italic())
            .when(number, |d| d.text_right())
            .child(text)
    }

    /// Right-click on a row: copy the value under the pointer, the row, or every row, as
    /// tab-separated text that spreadsheets paste as columns; or export the result as CSV.
    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let Some(row) = self.rows.get(row_ix) else { return menu };
        let value = self.menu_col.and_then(|c| row.get(c)).map(|v| export::text(v).into_owned());
        let line = export::tsv(None, [row.as_slice()]);
        let grid = cx.entity().downgrade();
        let view = self.view.clone();
        let copy = |label: &str, text: Option<String>| {
            PopupMenuItem::new(label.to_owned()).disabled(text.is_none()).on_click(move |_, _, cx| {
                if let Some(text) = &text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }
            })
        };
        menu.item(copy(t("Ony.Db.CopyValue"), value))
            .item(copy(t("Ony.Db.CopyRow"), Some(line)))
            // Every row only when asked: it can be ten thousand of them.
            .item(PopupMenuItem::new(t("Ony.Db.CopyAll").to_owned()).on_click(move |_, _, cx| {
                if let Some(grid) = grid.upgrade() {
                    let g = grid.read(cx).delegate();
                    let text = export::tsv(Some(&g.columns), g.rows.iter().map(Vec::as_slice));
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .separator()
            .item(PopupMenuItem::new(t("Ony.Db.ExportCsv").to_owned()).on_click(move |_, window, cx| {
                let _ = view.update(cx, |v, cx| v.ask_export_csv(window, cx));
            }))
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        self.rows.get(row_ix).and_then(|r| r.get(col_ix)).map(|v| v.display().into_owned().into())
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        self.rows.get(row_ix).and_then(|r| r.get(col_ix)).map(|v| v.display().into_owned()).unwrap_or_default()
    }
}

/// What a database tab tells the workspace.
pub enum DbEvent {
    /// Esc on the sign-in form: the tab is not wanted after all.
    Close,
    /// The query tabs changed: [`DbView::saved_queries`] has what to keep.
    Queries,
    /// The server's certificate, trusted as it is, was seen for the first time: its SHA-256,
    /// to remember in the connection (`OnyDbCertificate`).
    Certificate(String),
}

impl EventEmitter<DbEvent> for DbView {}

pub struct DbView {
    engine: Engine,
    /// What the tab connects to: the connection's, then what the sign-in form says.
    target: Target,
    /// None for SQLite, which has nobody to sign in as.
    sign_in: Option<SignIn>,
    /// Where the tab connects, for the bar: `user@host:port` or the file.
    place: String,
    read_only: bool,
    conn: Option<Connection>,
    phase: Phase,
    databases: Load<Vec<Database>>,
    /// The database a run goes to, and the list marks.
    current: String,
    /// The query tabs, never empty, and the one shown.
    queries: Vec<Query>,
    active: usize,
    /// Counts edits, so only the last of a burst hands the queries over.
    edits: u64,
    grid: Entity<TableState<Grid>>,
    results: Vec<ResultSet>,
    shown: Shown,
    messages: Vec<(String, bool)>,
    status: Status,
    focus: FocusHandle,
    /// The names the query editors complete, from the session open now.
    catalog: SharedCatalog,
    _tasks: Vec<Task<()>>,
}

impl DbView {
    /// `saved`: the connection's `OnyDbQueries`, or "" for one empty query.
    pub fn new(target: Target, saved: &str, window: &mut Window, cx: &mut Context<Self>) -> DbView {
        let engine = target.engine.unwrap_or(Engine::Sqlite);
        let place = place(&target);
        let read_only = target.read_only;
        // The connection's own database first; SQLite's field is the file, its database `main`.
        let current = start_in(&target);
        let me = cx.weak_entity();
        let grid = cx.new(|cx| {
            TableState::new(
                Grid {
                    columns: Vec::new(),
                    rows: Vec::new(),
                    widths: Vec::new(),
                    numeric: Vec::new(),
                    menu_col: None,
                    view: me,
                },
                window,
                cx,
            )
            .sortable(false)
            .col_selectable(false)
        });
        let sign_in = (engine != Engine::Sqlite).then(|| {
            let field = |value: &str, placeholder: &str, masked: bool, window: &mut Window, cx: &mut Context<Self>| {
                let value = value.to_owned();
                let placeholder = placeholder.to_owned();
                cx.new(|cx| InputState::new(window, cx).masked(masked).placeholder(placeholder).default_value(value))
            };
            let user = field(&target.user, t("Ony.Db.SignIn.User"), false, window, cx);
            let password = field(&target.password, t("Editor.Field.Password"), true, window, cx);
            let hint =
                if engine == Engine::Oracle { "Ony.Db.SignIn.ServiceHint" } else { "Ony.Db.SignIn.DatabaseHint" };
            let database = field(&target.database, t(hint), false, window, cx);
            let enter = |input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>| {
                cx.subscribe_in(input, window, |v, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        v.sign_in_now(window, cx);
                    }
                })
            };
            let subscriptions =
                vec![enter(&user, window, cx), enter(&password, window, cx), enter(&database, window, cx)];
            SignIn { user, password, database, trust: target.trust_server_certificate, _subscriptions: subscriptions }
        });
        // Without a password there is no point trying: ask first. (A server that lets one in
        // without, PostgreSQL's `trust`, takes Connect on the empty field.)
        let ask_first = sign_in.is_some() && target.password.is_empty();
        let mut view = DbView {
            engine,
            target,
            sign_in,
            place,
            read_only,
            conn: None,
            phase: Phase::Connecting,
            databases: Load::No,
            current,
            queries: Vec::new(),
            active: 0,
            edits: 0,
            grid,
            results: Vec::new(),
            shown: Shown::Messages,
            messages: Vec::new(),
            status: Status::Idle,
            focus: cx.focus_handle(),
            catalog: SharedCatalog::default(),
            _tasks: Vec::new(),
        };
        let saved = Saved::read(saved);
        for q in &saved.tabs {
            let file = q.file.as_ref().map(PathBuf::from);
            view.push_query(Some(q.name.clone()), &q.sql, file, window, cx);
        }
        if view.queries.is_empty() {
            view.push_query(None, "", None, window, cx);
        }
        view.active = saved.active.min(view.queries.len() - 1);
        if ask_first {
            view.phase = Phase::SignIn;
        } else {
            view.connect(window, cx);
        }
        view
    }

    /// Opens the session to `target`, and the list once it is open.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Connecting;
        self.conn = None;
        *self.catalog.borrow_mut() = None;
        self.databases = Load::No;
        let opening = Connection::open(self.target.clone());
        let task = cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await.unwrap_or_else(|_| Err(t("Ony.Db.ThreadGone").to_owned()));
            let _ = this.update_in(cx, |v, window, cx| {
                match opened {
                    Ok(conn) => {
                        if v.target.trust_server_certificate && v.target.pinned_certificate.is_none() {
                            if let Some(sha) = conn.certificate() {
                                v.target.pinned_certificate = Some(sha.to_owned());
                                cx.emit(DbEvent::Certificate(sha.to_owned()));
                            }
                        }
                        *v.catalog.borrow_mut() = Some(Catalog::new(conn.lookup()));
                        v.conn = Some(conn);
                        v.phase = Phase::Up;
                        v.load_databases(cx);
                        let focus = v.editor().read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    }
                    Err(e) => {
                        v.phase = Phase::Failed(e);
                        if let Some(form) = &v.sign_in {
                            let focus = form.password.read(cx).focus_handle(cx);
                            window.focus(&focus, cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
        cx.notify();
    }

    /// Connect on the sign-in form: what it says becomes the tab's target.
    fn sign_in_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase == Phase::Connecting {
            return;
        }
        let Some(form) = &self.sign_in else { return };
        self.target.user = form.user.read(cx).value().trim().to_owned();
        self.target.password = form.password.read(cx).value().to_string();
        self.target.database = form.database.read(cx).value().trim().to_owned();
        self.target.trust_server_certificate = form.trust;
        self.current = start_in(&self.target);
        self.place = place(&self.target);
        self.connect(window, cx);
    }

    /// What the tab connects to as it stands, the sign-in form's user and database
    /// included, for saving a Quick Connect tab as a connection.
    pub fn current_target(&self) -> &Target {
        &self.target
    }

    /// Whether the session could not be opened.
    pub fn failed(&self) -> bool {
        matches!(self.phase, Phase::Failed(_))
    }

    /// Whether the form is in place of the tab's work: before signing in, and after failing.
    fn signing_in(&self) -> bool {
        self.sign_in.is_some()
            && matches!(self.phase, Phase::SignIn | Phase::Failed(_) | Phase::Connecting)
            && self.conn.is_none()
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.sign_in {
            Some(form) if self.signing_in() => {
                let field = if form.user.read(cx).value().is_empty() { &form.user } else { &form.password };
                field.read(cx).focus_handle(cx)
            }
            _ => self.editor().read(cx).focus_handle(cx),
        }
    }

    /// For the status bar: the engine and the database a run goes to.
    pub fn status_text(&self) -> String {
        let name = self.engine.protocol();
        let mut text = if self.current.is_empty() { name.to_owned() } else { format!("{name} · {}", self.current) };
        // A named instance: the port SQL Server Browser gave, so it shows what was reached.
        if let Some(port) = self.conn.as_ref().and_then(|c| c.browsed_port()) {
            text.push_str(" · ");
            text.push_str(&tf("Ony.Db.BrowsedPort", &[&port.to_string()]));
        }
        text
    }

    /// Puts SQL in the query tab shown, as typing it would.
    pub fn set_query(&mut self, sql: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.editor().clone().update(cx, |e, cx| e.set_value(sql.to_owned(), window, cx));
    }

    /// Selects `part` of the query tab shown, as dragging over it would.
    #[cfg(any(test, feature = "screenshot"))]
    pub fn select_in_query(&mut self, part: &str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor().clone();
        let Some(at) = editor.read(cx).value().find(part) else { return };
        editor.update(cx, |e, cx| e.set_selected_range(at..at + part.len(), cx));
        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// Run, as its button does.
    #[cfg(test)]
    pub fn run_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run(window, cx);
    }

    /// The results of the last run: each result's rows, as text.
    #[cfg(test)]
    pub fn result_rows(&self) -> Vec<Vec<Vec<String>>> {
        self.results
            .iter()
            .map(|r| r.rows.iter().map(|row| row.iter().map(|v| v.display().into_owned()).collect()).collect())
            .collect()
    }

    /// Whether the session is open and its list in, so a run would start.
    #[cfg(test)]
    pub fn ready(&self) -> bool {
        self.conn.is_some() && matches!(self.databases, Load::Done(_))
    }

    /// Whether a run is going.
    #[cfg(test)]
    pub fn running(&self) -> bool {
        matches!(self.status, Status::Running { .. })
    }

    /// The text of the query tab shown.
    #[cfg(test)]
    pub fn query_text(&self, cx: &App) -> String {
        self.editor().read(cx).value().to_string()
    }

    /// The query tabs' names, and the one shown.
    #[cfg(test)]
    pub fn query_names(&self) -> (Vec<String>, usize) {
        (self.queries.iter().map(|q| q.name.clone()).collect(), self.active)
    }

    // MARK: the query tabs

    pub(crate) fn editor(&self) -> &Entity<EditorState> {
        &self.queries[self.active].editor
    }

    /// Return while the completion menu is open puts the chosen name in, and nothing else.
    /// The menu takes the key but lets it go on (gpui-component 0.13 calls `propagate` as it
    /// does), and the key's newline would then be typed after the name; so it is handed to the
    /// menu here, before the editor sees it, and stopped.
    fn choose_completion(&mut self, action: &input::Enter, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor().clone();
        if !editor.read(cx).completion_menu_state().open {
            return;
        }
        let taken = editor.update(cx, |e, cx| e.route_overlay_action(Box::new(action.clone()), window, cx));
        if taken {
            cx.stop_propagation();
        }
    }

    /// "Query n", with the lowest n no tab has.
    fn next_name(&self) -> String {
        (1..)
            .map(|n| tf("Ony.Db.QueryTab", &[&n.to_string()]))
            .find(|name| self.queries.iter().all(|q| &q.name != name))
            .expect("a free number")
    }

    /// Adds a query tab at the end, without showing it. Its index.
    fn push_query(
        &mut self,
        name: Option<String>,
        sql: &str,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let me = cx.weak_entity();
        let completion = SqlCompletion {
            engine: self.engine,
            catalog: self.catalog.clone(),
            current: Rc::new(move |cx: &App| me.upgrade().map(|v| v.read(cx).current.clone()).unwrap_or_default()),
        };
        let editor = cx.new(|cx| {
            let mut e = EditorState::new(window, cx)
                .language("sql")
                .line_number(true)
                .placeholder(t("Ony.Db.QueryPlaceholder"))
                .default_value(sql.to_owned());
            e.lsp_mut().completion_provider = Some(Rc::new(completion));
            e
        });
        let changed = cx.subscribe_in(&editor, window, |v, _, e: &InputEvent, _, cx| {
            if let InputEvent::Change = e {
                v.edited(cx);
            }
        });
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| self.next_name());
        // A file's text is what the connection kept; whether it still matches the file is
        // only known by reading it, which closing a tab does not wait for.
        let in_file = file.as_ref().map(|_| sql.to_owned());
        self.queries.push(Query { name, file, in_file, editor, _changed: changed });
        self.queries.len() - 1
    }

    /// After typing: the queries are handed over once it stops for a moment.
    fn edited(&mut self, cx: &mut Context<Self>) {
        self.edits += 1;
        let at = self.edits;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUERIES_SETTLE).await;
            let _ = this.update(cx, |v, cx| {
                if v.edits == at {
                    cx.emit(DbEvent::Queries);
                }
            });
        });
        self._tasks.retain(|t| !t.is_ready());
        self._tasks.push(task);
    }

    /// The query tabs as the connection keeps them; see [`Saved::write`].
    pub fn saved_queries(&self, cx: &App) -> String {
        Saved {
            active: self.active,
            tabs: self
                .queries
                .iter()
                .map(|q| SavedQuery {
                    name: q.name.clone(),
                    sql: q.editor.read(cx).value().to_string(),
                    file: q.file.as_ref().map(|f| f.to_string_lossy().into_owned()),
                })
                .collect(),
        }
        .write()
    }

    fn show_query(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.queries.len() {
            return;
        }
        self.active = i;
        let focus = self.editor().read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.emit(DbEvent::Queries);
        cx.notify();
    }

    /// A new, empty query tab, shown.
    pub fn new_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let i = self.push_query(None, "", None, window, cx);
        self.show_query(i, window, cx);
    }

    /// Closes a query tab, asking first when that loses text kept nowhere else: typed and
    /// never saved to a file, or changed since.
    pub fn close_query(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.queries.get(i) else { return };
        let text = q.editor.read(cx).value().to_string();
        if text.trim().is_empty() || q.in_file.as_deref() == Some(text.as_str()) {
            return self.drop_query(i, window, cx);
        }
        let this = cx.entity().downgrade();
        dialogs::ask(
            window,
            cx,
            tf("Ony.Db.CloseQueryTitle", &[&q.name]),
            t("Ony.Db.CloseQueryBody").to_owned(),
            vec![
                Choice::cancel(t("Delete.Cancel")),
                Choice::new(t("Ony.Db.CloseQuery"), Style::Danger, move |window, cx| {
                    let _ = this.update(cx, |v, cx| v.drop_query(i, window, cx));
                }),
            ],
        );
    }

    fn drop_query(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.queries.len() {
            return;
        }
        self.queries.remove(i);
        if self.queries.is_empty() {
            self.push_query(None, "", None, window, cx);
        }
        let shown = if self.active > i { self.active - 1 } else { self.active.min(self.queries.len() - 1) };
        self.show_query(shown, window, cx);
    }

    /// Opens `.sql` files, each in a query tab of its own; the first goes into the tab shown
    /// when that one is empty and has no file.
    pub fn ask_open_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("Ony.Db.OpenSql").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let _ = this.update_in(cx, |v, window, cx| {
                for path in paths {
                    v.open_sql(&path, window, cx);
                }
            });
        })
        .detach();
    }

    /// Opens one `.sql` file in a query tab, shown.
    pub fn open_sql(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let text = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => return self.file_failed(path, &e, window, cx),
        };
        let name = file_name(path);
        let here = &self.queries[self.active];
        let reuse = here.file.is_none() && here.editor.read(cx).value().trim().is_empty();
        let i = if reuse {
            let i = self.active;
            let q = &mut self.queries[i];
            q.name = name;
            q.file = Some(path.to_owned());
            q.in_file = Some(text.clone());
            q.editor.clone().update(cx, |e, cx| e.set_value(text, window, cx));
            i
        } else {
            self.push_query(Some(name), &text, Some(path.to_owned()), window, cx)
        };
        self.show_query(i, window, cx);
    }

    /// Save: to the tab's file, or where the person says when it has none.
    pub fn save_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.queries[self.active].file.clone() {
            Some(path) => self.save_sql_to(self.active, &path, window, cx),
            None => self.ask_save_sql_as(window, cx),
        }
    }

    /// Save As: the tab's text to a file the person chooses, which the tab then belongs to.
    pub fn ask_save_sql_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let i = self.active;
        let q = &self.queries[i];
        let dir = q
            .file
            .as_ref()
            .and_then(|f| f.parent().map(Path::to_path_buf))
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(std::env::temp_dir);
        let suggested = if q.file.is_some() { q.name.clone() } else { format!("{}.sql", q.name) };
        let chosen = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else { return };
            let _ = this.update_in(cx, |v, window, cx| v.save_sql_to(i, &path, window, cx));
        })
        .detach();
    }

    /// Writes query tab `i` to `path`, which it then belongs to.
    pub fn save_sql_to(&mut self, i: usize, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.queries.get(i) else { return };
        let text = q.editor.read(cx).value().to_string();
        if let Err(e) = std::fs::write(path, &text) {
            return self.file_failed(path, &e, window, cx);
        }
        let q = &mut self.queries[i];
        q.name = file_name(path);
        q.file = Some(path.to_owned());
        q.in_file = Some(text);
        cx.emit(DbEvent::Queries);
        cx.notify();
    }

    /// Export to CSV: the result shown, to a file the person chooses. A result cut short at
    /// the row limit is written as it is held, and the person is told so.
    pub fn ask_export_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Shown::Result(i) = self.shown else { return };
        if self.results.get(i).is_none() {
            return;
        }
        let dir = self.queries[self.active]
            .file
            .as_ref()
            .and_then(|f| f.parent().map(Path::to_path_buf))
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(std::env::temp_dir);
        let stem = self.queries[self.active].name.trim_end_matches(".sql").to_owned();
        let suggested = if self.results.len() > 1 { format!("{stem}-{}.csv", i + 1) } else { format!("{stem}.csv") };
        let chosen = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else { return };
            let _ = this.update_in(cx, |v, window, cx| v.export_csv_to(i, &path, window, cx));
        })
        .detach();
    }

    /// Writes result `i` to `path` as CSV.
    pub fn export_csv_to(&mut self, i: usize, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.results.get(i) else { return };
        if let Err(e) = std::fs::write(path, export::csv(&r.columns, &r.rows)) {
            return dialogs::ask(
                window,
                cx,
                t("Ony.Db.ExportFailed").to_owned(),
                format!("{}\n\n{e}", path.display()),
                vec![Choice::cancel(t("Ony.SshImport.OK"))],
            );
        }
        if r.truncated {
            dialogs::ask(
                window,
                cx,
                t("Ony.Db.ExportedPart").to_owned(),
                tf("Ony.Db.ExportedPartBody", &[&r.rows.len().to_string()]),
                vec![Choice::cancel(t("Ony.SshImport.OK"))],
            );
        }
    }

    fn file_failed(&mut self, path: &Path, e: &std::io::Error, window: &mut Window, cx: &mut Context<Self>) {
        dialogs::ask(
            window,
            cx,
            t("Ony.Db.SqlFileFailed").to_owned(),
            format!("{}\n\n{e}", path.display()),
            vec![Choice::cancel(t("Ony.SshImport.OK"))],
        );
    }

    /// For the screenshots: once connected, puts `sql` in the query panel and runs it.
    /// Whether it ran.
    #[cfg(feature = "screenshot")]
    /// With `select`, that part of `sql` is selected and nothing run: keys do the rest.
    pub fn run_for_screenshot(
        &mut self,
        sql: &str,
        select: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.conn.is_none() || !matches!(self.databases, Load::Done(_)) {
            return false;
        }
        self.set_query(sql, window, cx);
        match select.filter(|part| sql.contains(part)) {
            Some(part) => self.select_in_query(part, window, cx),
            None => self.run(window, cx),
        }
        true
    }

    /// For the screenshots: the sign-in form filled in with `password` and `trust`, and Connect.
    #[cfg(feature = "screenshot")]
    pub fn sign_in_for_screenshot(&mut self, password: &str, trust: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.sign_in else { return };
        form.trust = trust;
        let field = form.password.clone();
        field.update(cx, |f, cx| f.set_value(password.to_owned(), window, cx));
        self.sign_in_now(window, cx);
    }

    // MARK: the object list

    fn load_databases(&mut self, cx: &mut Context<Self>) {
        let Some(conn) = &self.conn else { return };
        self.databases = Load::Loading;
        let rx = conn.databases();
        let task = cx.spawn(async move |this, cx| {
            let answer = rx.await.unwrap_or_else(|_| Err(t("Ony.Db.ThreadGone").to_owned()));
            let _ = this.update(cx, |v, cx| {
                v.databases = match answer {
                    Ok(names) => {
                        if v.current.is_empty() {
                            v.current = names.first().cloned().unwrap_or_default();
                        }
                        Load::Done(
                            names
                                .into_iter()
                                .map(|name| Database { name, open: false, schemas: Load::No, objects: Load::No })
                                .collect(),
                        )
                    }
                    Err(e) => Load::Failed(e),
                };
                // The one database a connection usually has is opened at once.
                if let Load::Done(dbs) = &v.databases {
                    if let Some(i) = dbs.iter().position(|d| d.name == v.current) {
                        v.toggle_database(i, cx);
                    }
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    fn toggle_database(&mut self, i: usize, cx: &mut Context<Self>) {
        let has_schemas = self.engine.has_schemas();
        let Load::Done(dbs) = &mut self.databases else { return };
        let Some(db) = dbs.get_mut(i) else { return };
        db.open = !db.open;
        self.current = db.name.clone();
        let name = db.name.clone();
        let Some(conn) = &self.conn else { return };
        if has_schemas && matches!(db.schemas, Load::No | Load::Failed(_)) {
            db.schemas = Load::Loading;
            let rx = conn.schemas(&name);
            let task = cx.spawn(async move |this, cx| {
                let answer = rx.await.unwrap_or_else(|_| Err(t("Ony.Db.ThreadGone").to_owned()));
                let _ = this.update(cx, |v, cx| {
                    if let Load::Done(dbs) = &mut v.databases {
                        if let Some(db) = dbs.iter_mut().find(|d| d.name == name) {
                            db.schemas = match answer {
                                Ok(names) => Load::Done(
                                    names
                                        .into_iter()
                                        .map(|name| Schema { name, open: false, objects: Load::No })
                                        .collect(),
                                ),
                                Err(e) => Load::Failed(e),
                            };
                        }
                    }
                    // The schema most things are in opens with its database.
                    let default = match v.engine {
                        Engine::SqlServer => "dbo",
                        _ => "public",
                    };
                    let found = match &v.databases {
                        Load::Done(dbs) => {
                            dbs.iter().position(|d| d.name == name).and_then(|d| match &dbs[d].schemas {
                                Load::Done(s) => s.iter().position(|s| s.name == default).map(|s| (d, s)),
                                _ => None,
                            })
                        }
                        _ => None,
                    };
                    if let Some((d, s)) = found {
                        v.toggle_schema(d, s, true, cx);
                    }
                    cx.notify();
                });
            });
            self._tasks.push(task);
        } else if !has_schemas && matches!(db.objects, Load::No | Load::Failed(_)) {
            db.objects = Load::Loading;
            let rx = conn.objects(&name, "");
            let task = cx.spawn(async move |this, cx| {
                let answer = rx.await.unwrap_or_else(|_| Err(t("Ony.Db.ThreadGone").to_owned()));
                let _ = this.update(cx, |v, cx| {
                    if let Load::Done(dbs) = &mut v.databases {
                        if let Some(db) = dbs.iter_mut().find(|d| d.name == name) {
                            db.objects = match answer {
                                Ok(o) => Load::Done(o),
                                Err(e) => Load::Failed(e),
                            };
                        }
                    }
                    cx.notify();
                });
            });
            self._tasks.push(task);
        }
        cx.notify();
    }

    /// Opens or closes a schema. One opened by Ony rather than by a click (`auto`) that turns
    /// out to be empty closes again and opens the next, so a database whose tables are all in
    /// some other schema than `dbo` or `public` still shows them.
    fn toggle_schema(&mut self, d: usize, s: usize, auto: bool, cx: &mut Context<Self>) {
        let Load::Done(dbs) = &mut self.databases else { return };
        let Some(db) = dbs.get_mut(d) else { return };
        let db_name = db.name.clone();
        self.current = db_name.clone();
        let Load::Done(schemas) = &mut db.schemas else { return };
        let Some(schema) = schemas.get_mut(s) else { return };
        schema.open = !schema.open;
        let schema_name = schema.name.clone();
        let Some(conn) = &self.conn else { return };
        if matches!(schema.objects, Load::No | Load::Failed(_)) {
            schema.objects = Load::Loading;
            let rx = conn.objects(&db_name, &schema_name);
            let task = cx.spawn(async move |this, cx| {
                let answer = rx.await.unwrap_or_else(|_| Err(t("Ony.Db.ThreadGone").to_owned()));
                let _ = this.update(cx, |v, cx| {
                    if let Load::Done(dbs) = &mut v.databases {
                        let schema = dbs.iter_mut().find(|d| d.name == db_name).and_then(|d| match &mut d.schemas {
                            Load::Done(s) => s.iter_mut().find(|s| s.name == schema_name),
                            _ => None,
                        });
                        if let Some(schema) = schema {
                            let empty = matches!(&answer, Ok(o) if o.is_empty());
                            schema.objects = match answer {
                                Ok(o) => Load::Done(o),
                                Err(e) => Load::Failed(e),
                            };
                            if auto && empty {
                                schema.open = false;
                            }
                        }
                    }
                    let next = match &v.databases {
                        Load::Done(dbs) if auto => match &dbs.get(d).map(|d| &d.schemas) {
                            Some(Load::Done(schemas))
                                if schemas.get(s).is_some_and(|x| {
                                    !x.open && matches!(&x.objects, Load::Done(o) if o.is_empty())
                                }) =>
                            {
                                (s + 1 < schemas.len()).then_some(s + 1)
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(next) = next {
                        v.toggle_schema(d, next, true, cx);
                    }
                    cx.notify();
                });
            });
            self._tasks.push(task);
        }
        cx.notify();
    }

    /// The list as drawn, top to bottom.
    fn rows(&self) -> Vec<(usize, Row)> {
        let mut out = Vec::new();
        let note = |load: &dyn Fn() -> Option<(String, bool)>, depth: usize, out: &mut Vec<(usize, Row)>| {
            if let Some((text, error)) = load() {
                out.push((depth, Row::Note { text, error }));
            }
        };
        let state = |l: &Load<Vec<Object>>| -> Option<(String, bool)> {
            match l {
                Load::Loading => Some((t("Ony.Db.Loading").to_owned(), false)),
                Load::Failed(e) => Some((e.clone(), true)),
                Load::Done(o) if o.is_empty() => Some((t("Ony.Db.NoObjects").to_owned(), false)),
                _ => None,
            }
        };
        let Load::Done(dbs) = &self.databases else { return out };
        for (d, db) in dbs.iter().enumerate() {
            out.push((0, Row::Database { db: d }));
            if !db.open {
                continue;
            }
            if self.engine.has_schemas() {
                match &db.schemas {
                    Load::Done(schemas) => {
                        for (s, schema) in schemas.iter().enumerate() {
                            out.push((1, Row::Schema { db: d, schema: s }));
                            if !schema.open {
                                continue;
                            }
                            note(&|| state(&schema.objects), 2, &mut out);
                            if let Load::Done(objects) = &schema.objects {
                                for o in 0..objects.len() {
                                    out.push((2, Row::Object { db: d, schema: Some(s), object: o }));
                                }
                            }
                        }
                    }
                    Load::Loading => note(&|| Some((t("Ony.Db.Loading").to_owned(), false)), 1, &mut out),
                    Load::Failed(e) => note(&|| Some((e.clone(), true)), 1, &mut out),
                    Load::No => {}
                }
            } else {
                note(&|| state(&db.objects), 1, &mut out);
                if let Load::Done(objects) = &db.objects {
                    for o in 0..objects.len() {
                        out.push((1, Row::Object { db: d, schema: None, object: o }));
                    }
                }
            }
        }
        out
    }

    fn object(&self, db: usize, schema: Option<usize>, object: usize) -> Option<(&Database, Option<&Schema>, &Object)> {
        let Load::Done(dbs) = &self.databases else { return None };
        let d = dbs.get(db)?;
        match schema {
            Some(s) => {
                let Load::Done(schemas) = &d.schemas else { return None };
                let sc = schemas.get(s)?;
                let Load::Done(objects) = &sc.objects else { return None };
                Some((d, Some(sc), objects.get(object)?))
            }
            None => {
                let Load::Done(objects) = &d.objects else { return None };
                Some((d, None, objects.get(object)?))
            }
        }
    }

    /// A first look at a table or view: its first rows, in the engine's own words.
    fn peek(&mut self, db: usize, schema: Option<usize>, object: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((d, s, o)) = self.object(db, schema, object) else { return };
        let sql = peek_sql(self.engine, &d.name, s.map(|s| s.name.as_str()), &o.name);
        self.current = d.name.clone();
        self.set_query(&sql, window, cx);
        self.run(window, cx);
    }

    // MARK: running

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.status, Status::Running { .. }) || self.conn.is_none() {
            return;
        }
        let sql = {
            let e = self.editor().read(cx);
            let selected = e.selected_text().to_string();
            if selected.trim().is_empty() {
                e.value().to_string()
            } else {
                selected
            }
        };
        if sql.trim().is_empty() {
            return;
        }
        if self.read_only {
            let first = match verdict(self.engine, &sql) {
                Verdict::Reads => None,
                Verdict::Changes(s) => Some(s),
                Verdict::Unreadable(_) => Some(t("Ony.Db.ReadOnlyUnreadable").to_owned()),
            };
            if let Some(first) = first {
                let this = cx.entity().downgrade();
                let shown: String = first.chars().take(300).collect();
                dialogs::ask(
                    window,
                    cx,
                    t("Ony.Db.ReadOnlyTitle"),
                    tf("Ony.Db.ReadOnlyBody", &[&shown]),
                    vec![
                        Choice::cancel(t("Delete.Cancel")),
                        Choice::new(t("Ony.Db.RunAnyway"), Style::Danger, move |_, cx| {
                            let sql = sql.clone();
                            let _ = this.update(cx, |v, cx| v.start(sql, cx));
                        }),
                    ],
                );
                return;
            }
        }
        self.start(sql, cx);
    }

    fn start(&mut self, sql: String, cx: &mut Context<Self>) {
        let Some(conn) = &self.conn else { return };
        let rx = conn.run(Run { database: self.current.clone(), sql, limit: DEFAULT_LIMIT });
        self.results.clear();
        self.messages.clear();
        self.shown = Shown::Messages;
        self.status = Status::Running { since: Instant::now() };
        self.show_grid(cx);
        let mut rx = rx.ready_chunks(64);
        let task = cx.spawn(async move |this, cx| {
            while let Some(events) = rx.next().await {
                if this.update(cx, |v, cx| v.take(events, cx)).is_err() {
                    break;
                }
            }
        });
        // A ticker for the running time in the bar.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let running = this.update(cx, |v, cx| {
                cx.notify();
                matches!(v.status, Status::Running { .. })
            });
            if !matches!(running, Ok(true)) {
                break;
            }
        });
        self._tasks.retain(|t| !t.is_ready());
        self._tasks.push(task);
        self._tasks.push(tick);
        cx.notify();
    }

    fn take(&mut self, events: Vec<Event>, cx: &mut Context<Self>) {
        let mut grid_changed = false;
        for event in events {
            match event {
                Event::Columns(columns) => {
                    self.results.push(ResultSet { columns, rows: Vec::new(), truncated: false });
                    if self.shown == Shown::Messages {
                        self.shown = Shown::Result(self.results.len() - 1);
                    }
                    grid_changed = true;
                }
                Event::Rows(rows) => {
                    if let Some(r) = self.results.last_mut() {
                        r.rows.extend(rows);
                        grid_changed |= self.shown == Shown::Result(self.results.len() - 1);
                    }
                }
                Event::Truncated { kept } => {
                    if let Some(r) = self.results.last_mut() {
                        r.truncated = true;
                    }
                    self.messages.push((tf("Ony.Db.Truncated", &[&kept.to_string()]), false));
                }
                Event::Affected(n) => self.messages.push((tf("Ony.Db.Affected", &[&n.to_string()]), false)),
                Event::Message(m) => self.messages.push((m, false)),
                Event::Done { elapsed } => self.status = Status::Done { elapsed },
                Event::Cancelled => {
                    self.status = Status::Cancelled;
                    self.messages.push((t("Ony.Db.Cancelled").to_owned(), false));
                }
                Event::Error(e) => {
                    self.status = Status::Failed;
                    self.messages.push((e, true));
                    self.shown = Shown::Messages;
                }
            }
        }
        if grid_changed {
            self.show_grid(cx);
        }
        cx.notify();
    }

    fn stop(&mut self) {
        if let Some(conn) = &self.conn {
            conn.cancel();
        }
    }

    fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.shown = shown;
        self.show_grid(cx);
        cx.notify();
    }

    fn show_grid(&mut self, cx: &mut Context<Self>) {
        let (columns, rows) = match self.shown {
            Shown::Result(i) => self.results.get(i).map(|r| (&r.columns[..], &r.rows[..])).unwrap_or((&[], &[])),
            Shown::Messages => (&[][..], &[][..]),
        };
        let (columns, rows) = (columns.to_vec(), rows.to_vec());
        self.grid.update(cx, |g, cx| {
            g.delegate_mut().set(&columns, &rows);
            g.refresh(cx);
        });
    }

    // MARK: drawing

    fn object_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let rows = self.rows();
        let list = div().id("db-objects").size_full().overflow_y_scroll().py_1().children(
            rows.into_iter().enumerate().map(|(ix, (depth, row))| {
                let indent = px(8. + depth as f32 * 14.);
                let base = div()
                    .id(("db-row", ix))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .h(crate::theme::ui::ROW)
                    .pl(indent)
                    .pr_2()
                    .text_sm()
                    .whitespace_nowrap()
                    .overflow_hidden();
                let chevron = |open: bool| {
                    Icon::new(if open { Lucide::ChevronDown } else { Lucide::ChevronRight })
                        .xsmall()
                        .text_color(theme.muted_foreground)
                };
                match row {
                    Row::Database { db } => {
                        let Load::Done(dbs) = &self.databases else { return base.into_any_element() };
                        let d = &dbs[db];
                        let current = d.name == self.current;
                        base.cursor_pointer()
                            .hover(|s| s.bg(theme.list_hover))
                            .when(current, |s| s.text_color(theme.foreground).font_weight(FontWeight::SEMIBOLD))
                            .child(chevron(d.open))
                            .child(picture("ui-icons/db-database.svg").small().text_color(theme.red))
                            .child(div().truncate().child(d.name.clone()))
                            .on_click(cx.listener(move |v, _, _, cx| v.toggle_database(db, cx)))
                            .into_any_element()
                    }
                    Row::Schema { db, schema } => {
                        let name = match &self.databases {
                            Load::Done(dbs) => match &dbs[db].schemas {
                                Load::Done(s) => (s[schema].name.clone(), s[schema].open),
                                _ => (String::new(), false),
                            },
                            _ => (String::new(), false),
                        };
                        base.cursor_pointer()
                            .hover(|s| s.bg(theme.list_hover))
                            .child(chevron(name.1))
                            .child(picture("ui-icons/db-schema.svg").small().text_color(theme.yellow))
                            .child(div().truncate().child(name.0))
                            .on_click(cx.listener(move |v, _, _, cx| v.toggle_schema(db, schema, false, cx)))
                            .into_any_element()
                    }
                    Row::Object { db, schema, object } => {
                        let Some((_, _, o)) = self.object(db, schema, object) else { return base.into_any_element() };
                        let (icon, color) = match o.kind {
                            ObjectKind::Table => ("ui-icons/db-table.svg", theme.blue),
                            ObjectKind::View => ("ui-icons/db-view.svg", theme.magenta),
                        };
                        base.cursor_pointer()
                            .hover(|s| s.bg(theme.list_hover))
                            .child(div().w(px(12.)))
                            .child(picture(icon).small().text_color(color))
                            .child(div().truncate().child(o.name.clone()))
                            .tooltip({
                                let tip = t("Ony.Db.PeekHint").to_owned();
                                move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                                }
                            })
                            .on_click(cx.listener(move |v, e: &ClickEvent, window, cx| {
                                if e.click_count() >= 2 {
                                    v.peek(db, schema, object, window, cx);
                                }
                            }))
                            .into_any_element()
                    }
                    Row::Note { text, error, .. } => base
                        .child(div().w(px(12.)))
                        .text_xs()
                        .text_color(if error { theme.danger } else { theme.muted_foreground })
                        .child(div().truncate().child(text))
                        .into_any_element(),
                }
            }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.sidebar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(crate::theme::ui::HEADER)
                    .px_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(picture("ui-icons/protocol-db.svg").small().text_color(theme.red))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(self.engine.protocol()))
                            .child(
                                div().text_xs().text_color(theme.muted_foreground).truncate().child(self.place.clone()),
                            ),
                    )
                    .child(
                        Button::new("db-refresh")
                            .ghost()
                            .xsmall()
                            .icon(Lucide::RefreshCw)
                            .tooltip(t("Ony.Db.Refresh"))
                            .disabled(self.conn.is_none())
                            .on_click(cx.listener(|v, _, _, cx| v.load_databases(cx))),
                    ),
            )
            .child(div().flex_1().min_h_0().child(list))
    }

    fn run_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let running = matches!(self.status, Status::Running { .. });
        let status = match &self.status {
            Status::Idle => match &self.phase {
                Phase::Connecting => t("Ony.Db.Connecting").to_owned(),
                Phase::Up => t("Ony.Db.RunHint").to_owned(),
                Phase::Failed(_) | Phase::SignIn => String::new(),
            },
            Status::Running { since } => tf("Ony.Db.Running", &[&duration(since.elapsed())]),
            Status::Done { elapsed } => {
                let rows: usize = self.results.iter().map(|r| r.rows.len()).sum();
                let truncated = self.results.iter().any(|r| r.truncated);
                let rows = if truncated { format!("{rows}+") } else { rows.to_string() };
                tf("Ony.Db.Finished", &[&rows, &duration(*elapsed)])
            }
            Status::Cancelled => t("Ony.Db.Cancelled").to_owned(),
            Status::Failed => t("Ony.Db.FailedShort").to_owned(),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h(crate::theme::ui::HEADER)
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.tab_bar)
            .child(
                Button::new("db-run")
                    .primary()
                    .small()
                    .icon(Lucide::Play)
                    .label(t("Ony.Db.Run"))
                    .tooltip(t("Ony.Db.RunTip"))
                    .disabled(running || self.conn.is_none())
                    .on_click(cx.listener(|v, _, window, cx| v.run(window, cx))),
            )
            .child(
                Button::new("db-stop")
                    .ghost()
                    .small()
                    .icon(Lucide::Square)
                    .tooltip(t("Ony.Db.Stop"))
                    .disabled(!running)
                    .on_click(cx.listener(|v, _, _, _| v.stop())),
            )
            .child(div().w(px(1.)).h(px(16.)).mx_1().bg(theme.border))
            .child(picture("ui-icons/db-database.svg").small().text_color(theme.muted_foreground))
            .child(div().text_sm().child(if self.current.is_empty() { "—".to_owned() } else { self.current.clone() }))
            .when(self.read_only, |d| {
                d.child(
                    div()
                        .ml_2()
                        .px_1p5()
                        .rounded_sm()
                        .text_xs()
                        .bg(theme.warning.opacity(0.15))
                        .text_color(theme.warning)
                        .child(t("Ony.Status.ReadOnly")),
                )
            })
            .child(div().flex_1())
            .when(running, |d| d.child(Icon::new(Lucide::LoaderCircle).xsmall().text_color(theme.muted_foreground)))
            .child(div().text_xs().text_color(theme.muted_foreground).child(status))
    }

    /// The query tabs, with New, Open and Save.
    fn query_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let many = self.queries.len() > 1;
        TabBar::new("db-queries")
            .small()
            .selected_index(self.active)
            .on_click(cx.listener(|v, ix: &usize, window, cx| v.show_query(*ix, window, cx)))
            .children(self.queries.iter().enumerate().map(|(i, q)| {
                Tab::new().label(SharedString::from(q.name.clone())).when(many, |tab| {
                    tab.suffix(Button::new(("db-query-close", i)).ghost().xsmall().icon(IconName::Close).on_click(
                        cx.listener(move |v, _, window, cx| {
                            cx.stop_propagation();
                            v.close_query(i, window, cx);
                        }),
                    ))
                })
            }))
            .suffix(
                div()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .px_1()
                    .child(
                        Button::new("db-query-new")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip(t("Ony.Db.NewQuery"))
                            .on_click(cx.listener(|v, _, window, cx| v.new_query(window, cx))),
                    )
                    .child(
                        Button::new("db-query-open")
                            .ghost()
                            .xsmall()
                            .icon(Lucide::FolderOpen)
                            .tooltip(t("Ony.Db.OpenSql"))
                            .on_click(cx.listener(|v, _, window, cx| v.ask_open_sql(window, cx))),
                    )
                    .child(
                        Button::new("db-query-save")
                            .ghost()
                            .xsmall()
                            .icon(Lucide::Save)
                            .tooltip(t("Ony.Db.SaveSql"))
                            .on_click(cx.listener(|v, _, window, cx| v.save_sql(window, cx))),
                    )
                    .child(
                        Button::new("db-query-save-as")
                            .ghost()
                            .xsmall()
                            .icon(Lucide::SavePlus)
                            .tooltip(t("Ony.Db.SaveSqlAs"))
                            .on_click(cx.listener(|v, _, window, cx| v.ask_save_sql_as(window, cx))),
                    ),
            )
    }

    fn result_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tab = |id: SharedString, label: String, selected: bool, error: bool| {
            div()
                .id(id)
                .px_2()
                .h_full()
                .flex()
                .items_center()
                .text_xs()
                .cursor_pointer()
                .border_b_2()
                .border_color(if selected { theme.primary } else { theme.transparent })
                .text_color(if error {
                    theme.danger
                } else if selected {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .child(label)
        };
        let failed = self.messages.iter().any(|(_, e)| *e);
        div()
            .flex()
            .flex_none()
            .items_end()
            .h(px(28.))
            .px_1()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.tab_bar)
            .children(self.results.iter().enumerate().map(|(i, r)| {
                let rows = if r.truncated { format!("{}+", r.rows.len()) } else { r.rows.len().to_string() };
                tab(
                    SharedString::from(format!("db-result-{i}")),
                    tf("Ony.Db.ResultTab", &[&(i + 1).to_string(), &rows]),
                    self.shown == Shown::Result(i),
                    false,
                )
                .on_click(cx.listener(move |v, _, _, cx| v.show(Shown::Result(i), cx)))
            }))
            .child(
                tab(
                    "db-messages".into(),
                    tf("Ony.Db.MessagesTab", &[&self.messages.len().to_string()]),
                    self.shown == Shown::Messages,
                    failed,
                )
                .on_click(cx.listener(|v, _, _, cx| v.show(Shown::Messages, cx))),
            )
            .child(div().flex_1())
            .child(
                div().pb(px(2.)).child(
                    Button::new("db-export-csv")
                        .ghost()
                        .xsmall()
                        .label(t("Ony.Db.ExportCsv"))
                        .disabled(!matches!(self.shown, Shown::Result(i) if self.results.get(i).is_some()))
                        .on_click(cx.listener(|v, _, window, cx| v.ask_export_csv(window, cx))),
                ),
            )
    }

    fn results_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let body = match (&self.phase, self.shown) {
            (Phase::Failed(e), _) => div()
                .id("db-failed")
                .size_full()
                .p_3()
                .flex()
                .gap_2()
                .text_sm()
                .child(Icon::new(IconName::TriangleAlert).small().text_color(theme.danger))
                .child(
                    div()
                        .flex_1()
                        .whitespace_normal()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Db.ConnectFailed")))
                        .child(div().font_family(crate::fonts::MONO).text_xs().child(e.clone())),
                )
                .into_any_element(),
            (_, Shown::Result(_)) => {
                DataTable::new(&self.grid).stripe(true).bordered(false).header_row_height(px(26.)).into_any_element()
            }
            (_, Shown::Messages) => div()
                .id("db-message-list")
                .size_full()
                .overflow_y_scroll()
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .font_family(crate::fonts::MONO)
                .text_xs()
                .when(self.messages.is_empty(), |d| {
                    d.child(div().text_color(theme.muted_foreground).child(t("Ony.Db.NoMessages")))
                })
                .children(self.messages.iter().map(|(m, error)| {
                    div()
                        .whitespace_normal()
                        .text_color(if *error { theme.danger } else { theme.foreground })
                        .child(m.clone())
                }))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.result_tabs(cx))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

/// Where the list starts: the connection's database; for Oracle, whose `database` is the
/// service, the user's own schema (an unquoted Oracle name is upper case); for SQLite, `main`
/// once the list is in.
fn start_in(target: &Target) -> String {
    match target.engine {
        Some(Engine::Oracle) => target.user.to_uppercase(),
        Some(Engine::Sqlite) | None => String::new(),
        _ => target.database.clone(),
    }
}

/// Where a target connects, as the tab shows it: `user@host:port`, or the file.
fn place(target: &Target) -> String {
    match target.engine {
        Some(Engine::Sqlite) | None => target.database.clone(),
        _ => {
            let port = if target.port == 0 { String::new() } else { format!(":{}", target.port) };
            let user = if target.user.is_empty() { String::new() } else { format!("{}@", target.user) };
            format!("{user}{}{port}", target.host)
        }
    }
}

/// `SELECT` of the first rows of a table or view, quoted for its engine.
fn peek_sql(engine: Engine, db: &str, schema: Option<&str>, name: &str) -> String {
    let dq = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    match engine {
        Engine::SqlServer => {
            let b = |s: &str| format!("[{}]", s.replace(']', "]]"));
            let schema = schema.map(|s| format!("{}.", b(s))).unwrap_or_default();
            format!("SELECT TOP (100) * FROM {schema}{};", b(name))
        }
        Engine::Postgres => {
            let schema = schema.map(|s| format!("{}.", dq(s))).unwrap_or_default();
            format!("SELECT * FROM {schema}{} LIMIT 100;", dq(name))
        }
        Engine::Oracle => format!("SELECT * FROM {}.{} FETCH FIRST 100 ROWS ONLY", dq(db), dq(name)),
        Engine::MySql => {
            let bq = |s: &str| format!("`{}`", s.replace('`', "``"));
            format!("SELECT * FROM {}.{} LIMIT 100;", bq(db), bq(name))
        }
        Engine::Sqlite => {
            let db = if db == "main" { String::new() } else { format!("{}.", dq(db)) };
            format!("SELECT * FROM {db}{} LIMIT 100;", dq(name))
        }
    }
}

/// Whether a column's type, as its engine names it, holds numbers.
fn numeric_type(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let base = name.split(['(', ' ']).next().unwrap_or("");
    matches!(
        base,
        "int"
            | "int2"
            | "int4"
            | "int8"
            | "integer"
            | "smallint"
            | "bigint"
            | "tinyint"
            | "mediumint"
            | "serial"
            | "bigserial"
            | "smallserial"
            | "numeric"
            | "decimal"
            | "real"
            | "float"
            | "float4"
            | "float8"
            | "double"
            | "money"
            | "smallmoney"
            | "number"
            | "binary_float"
            | "binary_double"
            | "oid"
    )
}

/// A file's name as its tab shows it.
fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

fn duration(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", d.as_secs_f64())
    }
}

impl Render for DbView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let query = div().size_full().flex().flex_col().child(self.run_bar(cx)).child(self.query_tabs(cx)).child(
            div()
                .flex_1()
                .min_h_0()
                .font_family(crate::fonts::MONO)
                .capture_action(cx.listener(|v, a: &input::Enter, window, cx| v.choose_completion(a, window, cx)))
                .child(Editor::new(self.editor()).bordered(false).h_full()),
        );
        div()
            .id("db-tab")
            .test_support()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|v, _: &RunQuery, window, cx| v.run(window, cx)))
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .bg(theme.background)
            .capture_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                if k.key == "enter" && (k.modifiers.platform || k.modifiers.control) {
                    v.run(window, cx);
                    cx.stop_propagation();
                } else if k.key == "escape" && v.signing_in() {
                    cx.emit(DbEvent::Close);
                    cx.stop_propagation();
                } else if k.key == "escape" && matches!(v.status, Status::Running { .. }) {
                    v.stop();
                }
            }))
            .map(|d| {
                if self.signing_in() {
                    d.child(self.sign_in_panel(cx))
                } else {
                    d.child(
                        h_resizable("db-split")
                            .child(resizable_panel().size(px(250.)).child(self.object_list(cx)))
                            .child(
                                resizable_panel().child(
                                    v_resizable("db-work")
                                        .child(resizable_panel().size(px(230.)).child(query))
                                        .child(resizable_panel().child(self.results_panel(cx))),
                                ),
                            ),
                    )
                }
            })
    }
}

impl DbView {
    /// The sign-in form, in the middle of the tab.
    fn sign_in_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(form) = &self.sign_in else { return div().into_any_element() };
        let connecting = self.phase == Phase::Connecting;
        let oracle = self.engine == Engine::Oracle;
        let row = |label: &str, input: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div().w(px(110.)).flex_none().text_sm().text_color(theme.muted_foreground).child(label.to_owned()),
                )
                .child(div().flex_1().min_w_0().child(input))
        };
        let error = match &self.phase {
            Phase::Failed(e) => Some(e.clone()),
            _ => None,
        };
        let port = if self.target.port == 0 { String::new() } else { format!(":{}", self.target.port) };
        let target = format!("{} · {}{port}", self.engine.protocol(), self.target.host);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .id("db-sign-in")
                    .w(px(460.))
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(picture("ui-icons/protocol-db.svg").text_color(theme.red))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Db.SignIn.Title")))
                                    .child(div().text_xs().text_color(theme.muted_foreground).child(target)),
                            ),
                    )
                    .when_some(error, |d, e| {
                        d.child(
                            div()
                                .flex()
                                .gap_2()
                                .p_2()
                                .rounded_md()
                                .bg(theme.danger.opacity(0.12))
                                .child(Icon::new(IconName::TriangleAlert).small().text_color(theme.danger))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_xs()
                                        .font_family(crate::fonts::MONO)
                                        .child(e),
                                ),
                        )
                    })
                    .child(row(t("Ony.Db.SignIn.User"), Input::new(&form.user).into_any_element()))
                    .child(row(t("Editor.Field.Password"), Input::new(&form.password).mask_toggle().into_any_element()))
                    .child(row(
                        t(if oracle { "Ony.Db.SignIn.Service" } else { "Ony.Db.SignIn.Database" }),
                        Input::new(&form.database).into_any_element(),
                    ))
                    // Oracle's driver checks every certificate and cannot be told otherwise.
                    .when(!oracle, |d| {
                        d.child(div().pl(px(122.)).child(
                            Checkbox::new("db-trust").label(t("Ony.Db.SignIn.Trust")).checked(form.trust).on_click(
                                cx.listener(|v, checked: &bool, _, cx| {
                                    if let Some(form) = &mut v.sign_in {
                                        form.trust = *checked;
                                    }
                                    cx.notify();
                                }),
                            ),
                        ))
                    })
                    .child(
                        div()
                            .pl(px(122.))
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(t(if oracle { "Ony.Db.SignIn.NoteOracle" } else { "Ony.Db.SignIn.Note" })),
                    )
                    .child(
                        div().flex().justify_end().gap_2().child(
                            Button::new("db-connect")
                                .primary()
                                .label(if connecting { t("Ony.Db.Connecting") } else { t("Ony.Db.SignIn.Connect") })
                                .loading(connecting)
                                .disabled(connecting)
                                .on_click(cx.listener(|v, _, window, cx| v.sign_in_now(window, cx))),
                        ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in gpui's `test` attribute in place of the standard one.
    use super::{duration, numeric_type, peek_sql, Duration, Engine, Saved, SavedQuery};

    #[test]
    fn queries_are_kept_only_when_there_is_something_to_keep() {
        let one = |sql: &str, file: Option<&str>| Saved {
            active: 0,
            tabs: vec![SavedQuery { name: "Query 1".into(), sql: sql.into(), file: file.map(Into::into) }],
        };
        assert_eq!(Saved::default().write(), "");
        assert_eq!(one("  \n", None).write(), "", "one empty query leaves the connection as it was");
        let kept = one("", Some("/tmp/a.sql")).write();
        assert_eq!(Saved::read(&kept), one("", Some("/tmp/a.sql")));
        let kept = one("SELECT 1", None).write();
        assert!(!kept.contains("file"), "no file, no key: {kept}");
        assert_eq!(Saved::read(&kept), one("SELECT 1", None));
    }

    #[test]
    fn unreadable_queries_are_no_queries() {
        assert_eq!(Saved::read(""), Saved::default());
        assert_eq!(Saved::read("not json"), Saved::default());
        // A later Ony's extra keys are passed over.
        let s = Saved::read(r#"{"active":1,"tabs":[{"sql":"x","pinned":true},{}],"layout":2}"#);
        assert_eq!((s.active, s.tabs.len(), s.tabs[0].sql.as_str()), (1, 2, "x"));
    }

    #[test]
    fn a_peek_quotes_names_as_each_engine_does() {
        assert_eq!(
            peek_sql(Engine::SqlServer, "shop", Some("sales"), "odd]name"),
            "SELECT TOP (100) * FROM [sales].[odd]]name];"
        );
        assert_eq!(
            peek_sql(Engine::Postgres, "shop", Some("public"), "Orders"),
            "SELECT * FROM \"public\".\"Orders\" LIMIT 100;"
        );
        assert_eq!(peek_sql(Engine::Sqlite, "main", None, "t"), "SELECT * FROM \"t\" LIMIT 100;");
        assert_eq!(peek_sql(Engine::Sqlite, "aux", None, "t"), "SELECT * FROM \"aux\".\"t\" LIMIT 100;");
    }

    #[test]
    fn number_types_are_known_by_their_names() {
        for yes in ["int4", "numeric", "NUMERIC(10,2)", "decimal(10,2)", "double precision", "bigint", "NUMBER(5)"] {
            assert!(numeric_type(yes), "{yes}");
        }
        for no in ["text", "varchar(10)", "timestamptz", "interval", "point", "nvarchar(100)", ""] {
            assert!(!numeric_type(no), "{no}");
        }
    }

    #[test]
    fn durations_read_as_people_say_them() {
        assert_eq!(duration(Duration::from_millis(45)), "45 ms");
        assert_eq!(duration(Duration::from_millis(3250)), "3.2 s");
    }
}
