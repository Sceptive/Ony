// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What the file manager has under way: copies, moves and deletes, their questions, their
//! progress and what came of them, in a strip under the panes.
//!
//! What is carried to or from a server goes over a connection of its own ([`Line`]), so that
//! browsing stays quick meanwhile and a copy goes on when its pane shows something else. It is
//! opened at the first transfer and kept for the next.

use std::collections::VecDeque;
use std::time::Instant;

use gpui_kit::component::checkbox::Checkbox;
use ony_sftp::{Ask, Choice as Answered, Item, Progress, Question, Work};

use super::*;

/// The failures and the links left out that are named; the rest are counted.
const NAMED: usize = 10;
/// The speed is that of the last few seconds.
const SPEED_OVER: Duration = Duration::from_secs(4);

/// What the person asked for: kept, to be tried again.
#[derive(Clone)]
pub(super) struct Spec {
    pub work: Work,
    pub from: Where,
    pub to: Where,
    pub from_name: SharedString,
    pub to_name: SharedString,
    /// The folder the items were chosen in.
    pub folder: PlacePath,
    pub items: Vec<Item>,
    /// They are what is marked there, which the work being done ends.
    pub marked: bool,
}

impl Spec {
    /// Whether nothing is carried: a pane's own connection then does.
    fn stays(&self) -> bool {
        self.work == Work::Delete || (self.work == Work::Move && self.from == self.to)
    }

    fn needs(&self, server: Source) -> bool {
        [self.from, self.to].contains(&Where::Server(server))
    }
}

/// One job, from the person's OK until it is done.
pub(super) struct Transfer {
    id: u64,
    spec: Spec,
    /// Its number in the queue; None while a connection for it is being opened.
    job: Option<u64>,
    progress: Progress,
    /// Files found so far, before anything is done.
    counted: u64,
    /// When how many bytes had gone over the line.
    carried: VecDeque<(Instant, u64)>,
    question: Option<Question>,
    /// Kept as long as the job is, whatever the panes show by then.
    _links: Vec<Arc<Link>>,
}

impl Transfer {
    fn speed(&self) -> Option<u64> {
        let ((then, before), (now, after)) = (self.carried.front()?, self.carried.back()?);
        let time = now.duration_since(*then).as_secs_f64();
        (time >= 0.5).then(|| ((after - before) as f64 / time) as u64)
    }
}

fn percent(p: &Progress) -> u64 {
    let (done, all) = if p.bytes_total > 0 { (p.bytes, p.bytes_total) } else { (p.files, p.files_total) };
    // A file that grew meanwhile is not more than all of it.
    done.saturating_mul(100).checked_div(all).unwrap_or(0).min(100)
}

/// A connection transfers go over.
pub(super) struct Line {
    /// As a pane's id, to the workspace: whose questions ssh asks.
    id: u64,
    to: Source,
    name: SharedString,
    link: Option<Arc<Link>>,
    /// Once ssh has logged on: the session, and what names its server in an interrupted copy.
    up: Option<(Arc<Session>, String)>,
    _starting: Option<Task<()>>,
}

/// What a job left to say.
pub(super) struct Report {
    title: String,
    lines: Vec<String>,
    /// What was not done, to be tried again.
    again: Option<Spec>,
}

/// A place a job works in, and what keeps it there.
struct Reached {
    place: Arc<dyn Place>,
    link: Option<Arc<Link>>,
    address: String,
}

impl FilesView {
    /// Whether something is under way, which closing the tab would stop.
    pub fn busy(&self) -> bool {
        !self.transfers.is_empty()
    }

    /// Whether a job waits for an answer.
    pub fn asks(&self) -> bool {
        self.transfers.iter().any(|t| t.question.is_some())
    }

    /// The file was read anew: its connections have other handles.
    pub fn follow(&mut self, to: impl Fn(Source) -> Source) {
        let follow = |w: &mut Where| {
            if let Where::Server(s) = w {
                *s = to(*s);
            }
        };
        self.panes.iter_mut().for_each(|p| follow(&mut p.shows));
        self.lines.iter_mut().for_each(|l| l.to = to(l.to));
        let waiting = self.transfers.iter_mut().map(|t| &mut t.spec);
        for spec in waiting.chain(self.reports.iter_mut().filter_map(|r| r.again.as_mut())) {
            follow(&mut spec.from);
            follow(&mut spec.to);
        }
    }

    /// F5 and F6: what is chosen goes to the other pane's folder, or one typed over it.
    pub(super) fn carry(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let (p, other) = (&self.panes[side], &self.panes[1 - side]);
        let Some((place, folder)) = p.at_work() else { return };
        let Some((_, into)) = other.at_work() else { return self.say(side, t("Ony.Files.NoOther").to_owned(), cx) };
        // Within one folder, moving is giving another name.
        if work == Work::Move && p.shows == other.shows && folder == into {
            return self.rename(window, cx);
        }
        let chosen = p.list.chosen();
        let what = match &chosen[..] {
            [] => return,
            [one] => format!("“{}”", one.name.display()),
            many => tf("Ony.Files.Items", &[&many.len().to_string()]),
        };
        let paths: Result<Vec<PlacePath>, Error> = chosen.iter().map(|e| place.join(&folder, &e.name)).collect();
        let paths = match paths {
            Ok(paths) => paths,
            Err(e) => return self.say(side, why(&e), cx),
        };
        let (title, ok) = if work == Work::Copy {
            (tf("Ony.Files.Copy.Title", &[&what, &other.name]), t("Ony.Files.Copy.Action"))
        } else {
            (tf("Ony.Files.Move.Title", &[&what, &other.name]), t("Ony.Files.Move.Action"))
        };
        let (from, to) = (p.shows, other.shows);
        let (from_name, to_name) = (p.name.clone(), other.name.clone());
        let offered = into.display();
        self.ask_text(&title, &offered.clone(), ok, window, cx, move |v, text, _, cx| {
            // Untouched, it is the folder itself, also when its name is not what is shown.
            let into = if text == offered { Some(into.clone()) } else { whole_path(to, &text) };
            let Some(into) = into else { return v.say(side, t("Ony.Files.WholePath").to_owned(), cx) };
            let items = paths.iter().map(|p| Item { path: p.clone(), into: into.clone() }).collect();
            let (from_name, to_name) = (from_name.clone(), to_name.clone());
            v.begin(Spec { work, from, to, from_name, to_name, folder: folder.clone(), items, marked: true }, cx);
        });
    }

    pub(super) fn begin(&mut self, spec: Spec, cx: &mut Context<Self>) {
        let id = self.next_id();
        self.transfers.push(Transfer {
            id,
            spec,
            job: None,
            progress: Progress::default(),
            counted: 0,
            carried: VecDeque::new(),
            question: None,
            _links: Vec::new(),
        });
        self.prepare(id, cx);
        cx.notify();
    }

    /// Puts a transfer in the queue, once its places can be reached.
    fn prepare(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(at) = self.transfers.iter().position(|t| t.id == id && t.job.is_none()) else { return };
        let spec = self.transfers[at].spec.clone();
        // Both are asked for, so that two servers are connected to at once.
        let from = self.reach(&spec, spec.from, cx);
        let to = if spec.to == spec.from { None } else { Some(self.reach(&spec, spec.to, cx)) };
        let Some(from) = from else { return };
        let to = match to {
            Some(Some(to)) => to,
            Some(None) => return,
            None => Reached { place: from.place.clone(), link: None, address: String::new() },
        };
        let job = match spec.work {
            Work::Delete => Job::delete(from.place, spec.items.into_iter().map(|i| i.path).collect()),
            work => Job {
                work,
                from: from.place,
                to: to.place,
                same: spec.from == spec.to,
                source: from.address,
                items: spec.items,
            },
        };
        let t = &mut self.transfers[at];
        t._links = from.link.into_iter().chain(to.link).collect();
        t.job = Some(self.work.add(job));
    }

    /// A place for a job. None while ssh is logging on to it: [`FilesView::prepare`] is called
    /// again then.
    fn reach(&mut self, spec: &Spec, at: Where, cx: &mut Context<Self>) -> Option<Reached> {
        let Where::Server(server) = at else {
            return Some(Reached { place: Arc::new(Local), link: None, address: String::new() });
        };
        if spec.stays() {
            let open = |p: &&Pane| p.shows == at && p.session.as_ref().is_some_and(|s| s.alive());
            if let Some(p) = self.panes.iter().find(open) {
                let place = p.place.clone()?;
                return Some(Reached { place, link: p.link.clone(), address: p.name.to_string() });
            }
        }
        // One that has ended is opened anew.
        self.lines.retain(|l| l.to != server || l.up.as_ref().is_none_or(|(s, _)| s.alive()));
        if let Some(line) = self.lines.iter().find(|l| l.to == server) {
            let (session, address) = line.up.clone()?;
            return Some(Reached { place: Arc::new(Remote::new(session)), link: line.link.clone(), address });
        }
        let id = self.next_id();
        let name = if spec.from == at { spec.from_name.clone() } else { spec.to_name.clone() };
        self.lines.push(Line { id, to: server, name, link: None, up: None, _starting: None });
        #[cfg(test)]
        if let Some((_, root, faults)) = self.servers.iter().rev().find(|(s, ..)| *s == server) {
            let session = ony_sftp::test_server::connect(root, faults.clone()).expect("a test server");
            let address = root.display().to_string();
            if let Some(line) = self.lines.last_mut() {
                line.up = Some((Arc::new(session), address));
            }
            return self.reach(spec, at, cx);
        }
        cx.emit(FilesEvent::Connect { pane: id, to: server });
        None
    }

    /// The workspace started ssh for a line, or could not.
    pub(super) fn line_connecting(
        &mut self,
        id: u64,
        opened: Result<Opened, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.lines.iter().position(|l| l.id == id) else { return };
        let opened = match opened {
            Ok(o) => o,
            Err(why) => return self.line_failed(id, why, cx),
        };
        let address = opened.address.clone();
        let (link, arriving) = log_on(opened);
        self.lines[at].link = Some(link);
        self.lines[at]._starting = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok((opened, _)) = arriving.await else { return };
            let _ = this.update_in(cx, |v, _, cx| {
                cx.emit(FilesEvent::Left(id));
                match opened {
                    Ok((session, _)) => {
                        if let Some(line) = v.lines.iter_mut().find(|l| l.id == id) {
                            line.up = Some((session, address));
                        }
                        let waiting: Vec<u64> = v.transfers.iter().filter(|t| t.job.is_none()).map(|t| t.id).collect();
                        for id in waiting {
                            v.prepare(id, cx);
                        }
                    }
                    Err(e) => v.line_failed(id, why(&e), cx),
                }
                cx.notify();
            });
        }));
    }

    /// Nothing that waits for this connection can be done.
    pub(super) fn line_failed(&mut self, id: u64, why: String, cx: &mut Context<Self>) {
        let Some(at) = self.lines.iter().position(|l| l.id == id) else { return };
        let line = self.lines.remove(at);
        let (stuck, rest) =
            std::mem::take(&mut self.transfers).into_iter().partition(|t| t.job.is_none() && t.spec.needs(line.to));
        self.transfers = rest;
        for t in stuck {
            let title = not_done(t.spec.work, t.spec.items.len());
            let lines = vec![format!("{}: {why}", line.name)];
            self.reports.push(Report { title, lines, again: Some(t.spec) });
        }
        cx.notify();
    }

    fn cancel(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(at) = self.transfers.iter().position(|t| t.id == id) else { return };
        // A question without an answer is a job cancelled.
        self.transfers[at].question = None;
        if let Some(job) = self.transfers[at].job {
            self.work.cancel(job);
        } else {
            self.transfers.remove(at);
            let transfers = &self.transfers;
            self.lines.retain(|l| {
                let needed = l.up.is_some() || transfers.iter().any(|t| t.spec.needs(l.to));
                if !needed {
                    cx.emit(FilesEvent::Left(l.id));
                }
                needed
            });
        }
        cx.notify();
    }

    pub(super) fn on_work(&mut self, job: u64, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.transfers.iter().position(|t| t.job == Some(job)) else { return };
        let t = &mut self.transfers[at];
        match event {
            Event::Counting { files, .. } => t.counted = files,
            Event::Progress(p) => {
                let now = Instant::now();
                t.carried.push_back((now, p.carried));
                while t.carried.len() > 2 && now.duration_since(t.carried[0].0) > SPEED_OVER {
                    t.carried.pop_front();
                }
                t.progress = p;
            }
            Event::Question(q) => {
                // The time the person takes is not the line's.
                t.carried.clear();
                t.question = Some(q);
                self.for_all = false;
                cx.emit(FilesEvent::Asks);
            }
            Event::Done(summary) => {
                let spec = self.transfers.remove(at).spec;
                self.done(spec, summary, window, cx);
            }
        }
        cx.notify();
    }

    fn done(&mut self, spec: Spec, summary: Summary, window: &mut Window, cx: &mut Context<Self>) {
        for side in [0, 1] {
            let p = &mut self.panes[side];
            let whole = summary.failed.is_empty() && !summary.cancelled;
            if whole && spec.marked && p.shows == spec.from && p.folder.as_ref() == Some(&spec.folder) {
                p.list.unmark_all();
            }
            if (p.shows == spec.from || p.shows == spec.to) && p.at_work().is_some() && p.settled() {
                self.again(side, window, cx);
            }
        }
        if !summary.failed.is_empty() {
            let lines = summary.failed.iter().map(|f| format!("{}: {}", f.item.path.display(), f.why));
            let lines = some_of(lines.collect());
            let title = not_done(spec.work, summary.failed.len());
            let items = summary.failed.into_iter().map(|f| f.item).collect();
            self.reports.push(Report { title, lines, again: Some(Spec { items, ..spec }) });
        } else if !summary.skipped.is_empty() && !summary.cancelled {
            let title = tf("Ony.Files.LeftOut", &[&summary.skipped.len().to_string()]);
            self.reports.push(Report { title, lines: some_of(summary.skipped), again: None });
        }
    }

    /// Answers the question on screen.
    fn answer(&mut self, choice: Answered, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(q) = self.transfers.iter_mut().find_map(|t| t.question.take()) {
            let _ = q.reply.send((choice, self.for_all));
        }
        self.for_all = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Alt and a number: the buttons of the question on screen. Not plain keys, because a
    /// question comes when it comes, perhaps in the middle of a name being typed.
    pub(super) fn answer_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((id, ask)) = self.transfers.iter().find_map(|t| Some((t.id, &t.question.as_ref()?.ask))) else {
            return false;
        };
        if key == "0" {
            self.for_all = !self.for_all;
            cx.notify();
            return true;
        }
        let Some(ix) = key.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) else { return false };
        let answers = answers(ask);
        match answers.get(ix) {
            Some((choice, _)) => self.answer(*choice, window, cx),
            None if ix == answers.len() => self.cancel(id, cx),
            None => return false,
        }
        true
    }

    // MARK: drawing

    /// The strip under the panes: what the last job left to say, the job under way, and its
    /// question.
    pub(super) fn render_work(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        parts.extend(self.reports.first().map(|r| self.render_report(r, cx)));
        // The queue does one after the other; one that waits for ssh comes after those.
        let now = self.transfers.iter().find(|t| t.job.is_some()).or(self.transfers.first());
        if let Some(t) = now {
            parts.extend(t.question.as_ref().map(|q| self.render_question(t.id, &q.ask, cx)));
            parts.push(self.render_transfer(t, cx));
        }
        parts
    }

    fn render_transfer(&self, job: &Transfer, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (id, p, spec) = (job.id, &job.progress, &job.spec);
        let name = if p.path.is_empty() {
            spec.items.first().map(|i| i.path.display()).unwrap_or_default()
        } else {
            p.path.clone()
        };
        let opening = self.lines.iter().find(|l| l.up.is_none() && spec.needs(l.to));
        let what = match (job.job, opening) {
            (None, Some(line)) => tf("Ony.Files.Line", &[&line.name]),
            _ if p.files_total == 0 && job.question.is_none() => tf("Ony.Files.Counting", &[&job.counted.to_string()]),
            _ => match spec.work {
                Work::Copy => tf("Ony.Files.Copying", &[&name]),
                Work::Move => tf("Ony.Files.Moving", &[&name]),
                Work::Delete => tf("Ony.Files.Deleting", &[&name]),
            },
        };
        let mut facts = Vec::new();
        if spec.work != Work::Delete {
            facts.push(format!("{} → {}", spec.from_name, spec.to_name));
            if spec.from != spec.to && spec.from != Where::Here && spec.to != Where::Here {
                facts.push(t("Ony.Files.Through").to_owned());
            }
        }
        if p.files_total > 0 {
            facts.push(format!("{} / {}", p.files, p.files_total));
            facts.push(format!("{}%", percent(p)));
        }
        if let Some(speed) = job.speed().filter(|_| spec.work != Work::Delete && job.question.is_none()) {
            facts.push(tf("Ony.Files.Speed", &[&files_list::size(speed)]));
        }
        if self.transfers.len() > 1 {
            facts.push(tf("Ony.Files.Waiting", &[&(self.transfers.len() - 1).to_string()]));
        }
        div()
            .id("files-transfer")
            .test_support()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui::SM)
            .px(ui::SM)
            .py(ui::XS)
            .text_sm()
            .border_t_1()
            .border_color(theme.border)
            .child(div().flex_1().min_w_0().truncate().child(what))
            .child(div().flex_none().text_xs().text_color(theme.muted_foreground).child(facts.join("  ·  ")))
            .child(Button::new("files-cancel").small().flex_none().label(t("Delete.Cancel")).on_click(cx.listener(
                move |v, _, window, cx| {
                    v.cancel(id, cx);
                    window.focus(&v.focus, cx);
                },
            )))
            .into_any_element()
    }

    fn render_question(&self, id: u64, ask: &Ask, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (title, details) = match ask {
            Ask::Exists { path, source, there, replaceable } => {
                let mut details = vec![tf("Ony.Files.Ask.There", &[&about(there)])];
                details.push(tf("Ony.Files.Ask.Coming", &[&about(source)]));
                if !replaceable {
                    details.push(t("Ony.Files.Ask.NotReplaceable").to_owned());
                }
                (tf("Ony.Files.Ask.Exists", &[path]), details)
            }
            Ask::Name { name, suggested } => (
                tf("Ony.Files.Ask.Name", &[&name.display()]),
                vec![tf("Ony.Files.Ask.Suggested", &[&suggested.display()])],
            ),
            Ask::InPlace { path } => {
                (tf("Ony.Files.Ask.InPlace", &[path]), vec![t("Ony.Files.Ask.InPlaceWhy").to_owned()])
            }
        };
        let answers = answers(ask);
        let cancel = answers.len() + 1;
        let alt = if cfg!(target_os = "macos") { "⌥" } else { "Alt+" };
        div()
            .id("files-question")
            .test_support()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .p(ui::SM)
            .text_sm()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.warning.opacity(0.12))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(details.into_iter().map(|d| div().text_xs().child(d)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(answers.into_iter().enumerate().map(|(i, (choice, label))| {
                        Button::new(("files-answer", i))
                            .small()
                            .label(format!("{label} ({alt}{})", i + 1))
                            .on_click(cx.listener(move |v, _, window, cx| v.answer(choice, window, cx)))
                    }))
                    .child(
                        Button::new("files-answer-cancel")
                            .small()
                            .label(format!("{} ({alt}{cancel})", t("Ony.Files.Ask.Stop")))
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.cancel(id, cx);
                                window.focus(&v.focus, cx);
                            })),
                    )
                    .child(
                        Checkbox::new("files-for-all")
                            .label(format!("{} ({alt}0)", t("Ony.Files.Ask.ForAll")))
                            .checked(self.for_all)
                            .on_click(cx.listener(|v, on: &bool, window, cx| {
                                v.for_all = *on;
                                window.focus(&v.focus, cx);
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_report(&self, r: &Report, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let failed = r.again.is_some();
        let colour = if failed { theme.danger } else { theme.info };
        div()
            .id("files-report")
            .test_support()
            .flex()
            .flex_none()
            .items_start()
            .gap(ui::SM)
            .p(ui::SM)
            .text_sm()
            .border_t_1()
            .border_color(theme.border)
            .bg(colour.opacity(0.12))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(ui::XS)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(r.title.clone()))
                    .children(r.lines.iter().map(|l| div().text_xs().child(l.clone()))),
            )
            .when(failed, |d| {
                d.child(Button::new("files-again").small().flex_none().label(t("Ony.Files.TryAgain")).on_click(
                    cx.listener(|v, _, window, cx| {
                        if let Some(spec) = v.close_report(cx).and_then(|r| r.again) {
                            v.begin(spec, cx);
                        }
                        window.focus(&v.focus, cx);
                    }),
                ))
            })
            .child(Button::new("files-report-close").small().flex_none().label(t("Ony.Files.Bar.Close")).on_click(
                cx.listener(|v, _, window, cx| {
                    v.close_report(cx);
                    window.focus(&v.focus, cx);
                }),
            ))
            .into_any_element()
    }

    pub(super) fn close_report(&mut self, cx: &mut Context<Self>) -> Option<Report> {
        cx.notify();
        (!self.reports.is_empty()).then(|| self.reports.remove(0))
    }
}

/// The answers a question has, in the order of their buttons. Stopping the job is after them.
fn answers(ask: &Ask) -> Vec<(Answered, &'static str)> {
    let skip = (Answered::Skip, t("Ony.Files.Ask.Skip"));
    let both = (Answered::KeepBoth, t("Ony.Files.Ask.KeepBoth"));
    match ask {
        Ask::Exists { replaceable: true, .. } => vec![(Answered::Go, t("Ony.Files.Ask.Replace")), skip, both],
        Ask::Exists { .. } => vec![both, skip],
        Ask::Name { .. } => vec![(Answered::Go, t("Ony.Files.Ask.UseName")), skip],
        Ask::InPlace { .. } => vec![(Answered::Go, t("Ony.Files.Ask.WriteOver")), skip],
    }
}

/// An entry's size and date, to tell two of one name apart.
fn about(e: &Entry) -> String {
    let what = match e.kind {
        Kind::Folder => t("Ony.Files.Folder").to_owned(),
        Kind::Link => t("Ony.Files.Link").to_owned(),
        // To the byte: two versions of a file are often nearly as long.
        _ => tf("Ony.Files.Bytes", &[&e.size.to_string()]),
    };
    e.modified.map_or(what.clone(), |m| format!("{what}, {}", when(m)))
}

fn not_done(work: Work, count: usize) -> String {
    let n = count.to_string();
    match work {
        Work::Copy => tf("Ony.Files.Copy.Failed", &[&n]),
        Work::Move => tf("Ony.Files.Move.Failed", &[&n]),
        Work::Delete => tf("Ony.Files.Delete.Failed", &[&n]),
    }
}

fn some_of(mut lines: Vec<String>) -> Vec<String> {
    if lines.len() > NAMED {
        let more = lines.len() - NAMED;
        lines.truncate(NAMED);
        lines.push(tf("Ony.Files.AndMore", &[&more.to_string()]));
    }
    lines
}

/// For the tests.
#[cfg(test)]
impl FilesView {
    /// The question on screen: the name it is about.
    pub fn question(&self) -> Option<String> {
        self.transfers.iter().find_map(|t| match &t.question.as_ref()?.ask {
            Ask::Exists { path, .. } | Ask::InPlace { path } => Some(path.clone()),
            Ask::Name { name, .. } => Some(name.display()),
        })
    }

    /// Jobs opens a connection to this server without ssh.
    pub fn serve(&mut self, to: Source, root: &std::path::Path, faults: ony_sftp::test_server::Faults) {
        self.servers.push((to, root.to_path_buf(), faults));
    }

    /// The connection a pane shows.
    pub fn source(&self, side: usize) -> Option<Source> {
        match self.panes[side].shows {
            Where::Here => None,
            Where::Server(s) => Some(s),
        }
    }

    /// What the last job left to say.
    pub fn report(&self) -> Option<String> {
        self.reports.first().map(|r| format!("{}\n{}", r.title, r.lines.join("\n")))
    }
}

#[cfg(test)]
mod tests {
    // By name: all of GPUI would bring its own `test`.
    use super::{percent, Progress};

    #[test]
    fn percent_counts_the_file_under_way_once() {
        let half = Progress {
            file_done: 50,
            file_size: 100,
            files_total: 1,
            bytes: 50,
            bytes_total: 100,
            ..Default::default()
        };
        assert_eq!(percent(&half), 50);
        // Empty files are counted, and nothing at all is no division by zero.
        assert_eq!(percent(&Progress { files: 1, files_total: 4, ..Default::default() }), 25);
        assert_eq!(percent(&Progress::default()), 0);
    }
}
