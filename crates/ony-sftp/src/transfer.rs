// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Copying, moving and deleting, between any two places: a queue on a thread of its own, one
//! job after another, that tells how far it is and asks what it cannot decide.
//!
//! What it takes care of:
//! - A file is written under another name beside its destination and renamed when it is whole,
//!   so nothing ever has the right name and half the contents.
//! - A move deletes an original only after its copy is whole, on the disk where the place can
//!   say so, and the original is still what was read.
//! - The tree is read before anything is written, so a folder copied into itself ends.
//! - Links are not followed inside a folder: what they point to may be anywhere.
//! - One failure does not stop the rest; a lost connection does, and what was not done is told
//!   in a form that can be tried again ([`Summary::failed`]).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::protocol::FX_FAILURE;
use crate::session::lock;
use crate::{Entry, Error, Kind, Name, Place, PlacePath, WriteMode};

/// What is written between two flushes to the disk.
const CHECKPOINT: u64 = 32 * 1024 * 1024;
/// How far before its end an interrupted copy is gone on with: past the last flush, and past
/// the blocks that were under way. What is after that may have a length and no contents.
const STEP_BACK: u64 = CHECKPOINT + 4 * 1024 * 1024;
/// How much before that point is compared with the source first.
const COMPARED: u64 = 256 * 1024;
/// Where a copy may go on from: a multiple of this.
const ALIGNED: u64 = 32 * 1024;
/// Folders inside folders, at most: a server can make up a tree without an end.
const DEEPEST: usize = 256;
/// How often progress is told.
const EVERY: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Copy,
    Move,
    Delete,
}

/// A file or folder, and the folder it goes into (not used to delete).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PlacePath,
    pub into: PlacePath,
}

#[derive(Clone)]
pub struct Job {
    pub work: Work,
    pub from: Arc<dyn Place>,
    pub to: Arc<dyn Place>,
    /// Both are one place (one connection, or this computer): a move is then a rename.
    pub same: bool,
    /// What names the source, the same the next time (`user@host:port`): an interrupted copy
    /// is gone on with only from where it came.
    pub source: String,
    pub items: Vec<Item>,
}

impl Job {
    pub fn delete(place: Arc<dyn Place>, paths: Vec<PlacePath>) -> Job {
        let items = paths.into_iter().map(|p| Item { into: p.clone(), path: p }).collect();
        Job { work: Work::Delete, from: place.clone(), to: place, same: true, source: String::new(), items }
    }
}

/// What a job cannot decide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// There is already something at the destination. `replaceable` is false for a folder
    /// where a file is to go, the other way round, and a file copied onto itself.
    Exists { path: String, source: Entry, there: Entry, replaceable: bool },
    /// The destination cannot hold a name.
    Name { name: Name, suggested: Name },
    /// The folder takes no new file, but the file to be replaced can be written over, which
    /// an interruption would leave half done.
    InPlace { path: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Replace what is there; take the suggested name; write in place.
    Go,
    Skip,
    /// Only for [`Ask::Exists`]: under another name beside it. Elsewhere it is Skip.
    KeepBoth,
}

/// A question, answered through `reply`: the choice, and whether it is for every question of
/// its kind in this job. Dropping it cancels the job.
pub struct Question {
    pub ask: Ask,
    pub reply: Sender<(Choice, bool)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// The file under way, as its place has it.
    pub path: String,
    pub file_done: u64,
    pub file_size: u64,
    /// Files and bytes settled: copied, skipped or failed. The bytes are also those done of the
    /// file under way.
    pub files: u64,
    pub files_total: u64,
    pub bytes: u64,
    pub bytes_total: u64,
    /// Bytes that went over the line, for the speed: not those an earlier try had done.
    pub carried: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub item: Item,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Files copied, moved or deleted; a folder moved by renaming it is one.
    pub files: u64,
    /// Links and devices, which are not copied, and what the person chose to skip.
    pub skipped: Vec<String>,
    /// What was not done. The items make a job that tries again.
    pub failed: Vec<Failed>,
    pub cancelled: bool,
    /// A connection ended, and the rest was not tried.
    pub lost: bool,
}

pub enum Event {
    /// The tree is being read: files and bytes so far.
    Counting {
        files: u64,
        bytes: u64,
    },
    Progress(Progress),
    Question(Question),
    Done(Summary),
}

type Cancels = Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>;

/// The queue. Dropping it cancels every job.
pub struct Transfers {
    jobs: Sender<(u64, Job, Arc<AtomicBool>)>,
    cancels: Cancels,
    next: AtomicU64,
}

impl Transfers {
    /// `tell` is called on the queue's thread, with the number [`Transfers::add`] gave the job.
    pub fn new(tell: impl Fn(u64, Event) + Send + 'static) -> Transfers {
        let (jobs, queue) = channel::<(u64, Job, Arc<AtomicBool>)>();
        let cancels = Cancels::default();
        let waiting = cancels.clone();
        std::thread::spawn(move || {
            for (id, job, cancel) in queue {
                let summary = run(&job, &cancel, &|e| tell(id, e));
                lock(&waiting).remove(&id);
                tell(id, Event::Done(summary));
            }
        });
        Transfers { jobs, cancels, next: AtomicU64::new(1) }
    }

    pub fn add(&self, job: Job) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        lock(&self.cancels).insert(id, cancel.clone());
        let _ = self.jobs.send((id, job, cancel));
        id
    }

    /// Stops a job at its next block, also one that has not begun; its Done still comes.
    pub fn cancel(&self, id: u64) {
        if let Some(c) = lock(&self.cancels).get(&id) {
            c.store(true, Ordering::Relaxed);
        }
    }

    /// Jobs that are under way or waiting.
    pub fn busy(&self) -> usize {
        lock(&self.cancels).len()
    }
}

impl Drop for Transfers {
    /// Not waited for: the thread may be waiting for a server that does not answer.
    fn drop(&mut self) {
        for c in lock(&self.cancels).values() {
            c.store(true, Ordering::Relaxed);
        }
    }
}

/// Why something was not done.
enum Stop {
    Cancelled,
    Failed(Error),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Failed(e)
    }
}

/// What was found before anything is done.
struct Node {
    path: PlacePath,
    entry: Entry,
    children: Vec<Node>,
    /// The folder could not be read, or not all of it.
    error: Option<Error>,
}

struct Run<'a> {
    job: &'a Job,
    cancel: &'a AtomicBool,
    tell: &'a dyn Fn(Event),
    /// Answers given for all, by kind of question.
    always: [Option<Choice>; 3],
    /// Written by this job, in lower case: two names of a server can be one name here.
    written: HashSet<Vec<u8>>,
    progress: Progress,
    told: Instant,
    summary: Summary,
    /// The connection's last words, once it is lost.
    lost: Option<String>,
}

fn run(job: &Job, cancel: &AtomicBool, tell: &dyn Fn(Event)) -> Summary {
    let mut run = Run {
        job,
        cancel,
        tell,
        always: [None; 3],
        written: HashSet::new(),
        progress: Progress::default(),
        told: Instant::now(),
        summary: Summary::default(),
        lost: None,
    };
    if let Err(Stop::Cancelled) = run.all() {
        run.summary.cancelled = true;
    }
    run.summary.lost = run.lost.is_some();
    run.summary
}

impl Run<'_> {
    fn all(&mut self) -> Result<(), Stop> {
        let job = self.job;
        let mut found = Vec::new();
        for item in &job.items {
            match self.find(item) {
                Ok(Some(node)) => found.push((node, item)),
                Ok(None) => {}
                Err(Stop::Cancelled) => return Err(Stop::Cancelled),
                Err(Stop::Failed(e)) => self.failed(item.clone(), e),
            }
        }
        self.progress.files_total = self.progress.files;
        self.progress.bytes_total = self.progress.bytes;
        (self.progress.files, self.progress.bytes) = (0, 0);
        for (node, item) in &found {
            match job.work {
                Work::Delete => self.delete(node)?,
                _ => self.put(node, &item.into)?,
            };
        }
        (self.tell)(Event::Progress(self.progress.clone()));
        Ok(())
    }

    fn go_on(&self) -> Result<(), Stop> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    fn failed(&mut self, item: Item, e: Error) {
        if matches!(e, Error::Ended(_)) && self.lost.is_none() {
            self.lost = Some(e.to_string());
        }
        self.summary.failed.push(Failed { item, why: e.to_string() });
    }

    /// Progress, unless it was told a moment ago.
    fn report(&mut self) {
        if self.told.elapsed() >= EVERY {
            self.told = Instant::now();
            (self.tell)(Event::Progress(self.progress.clone()));
        }
    }

    // MARK: looking first

    /// Reads an item's tree; None when nothing is left to do for it.
    fn find(&mut self, item: &Item) -> Result<Option<Node>, Stop> {
        self.go_on()?;
        if let Some(why) = &self.lost {
            self.summary.failed.push(Failed { item: item.clone(), why: why.clone() });
            return Ok(None);
        }
        let job = self.job;
        let mut entry = job.from.stat(&item.path, false)?;
        if job.work != Work::Delete && job.same && entry.kind == Kind::Folder && within(&item.into, &item.path) {
            return Err(Error::IntoItself.into());
        }
        // A move within a place needs no look inside, when nothing is in its way.
        if job.work == Work::Move && job.same {
            let to = job.to.join(&item.into, &entry.name)?;
            if matches!(job.to.stat(&to, false), Err(Error::NotFound))
                && job.from.rename(&item.path, &to, false).is_ok()
            {
                self.summary.files += 1;
                return Ok(None);
            }
        }
        // A link that was itself chosen is copied as the file it points to. A move would
        // delete the link and leave the file, so it is told as skipped, as inside a folder.
        if job.work == Work::Copy && entry.kind == Kind::Link {
            if let Ok(Entry { kind: Kind::File, size, modified, mode, .. }) = job.from.stat(&item.path, true) {
                entry = Entry { kind: Kind::File, size, modified, mode, name: entry.name };
            }
        }
        Ok(Some(self.look(item.path.clone(), entry, 0)?))
    }

    fn look(&mut self, path: PlacePath, entry: Entry, depth: usize) -> Result<Node, Stop> {
        self.go_on()?;
        let mut node = Node { path, entry, children: Vec::new(), error: None };
        if node.entry.kind != Kind::Folder {
            self.progress.files += 1;
            self.progress.bytes += node.size();
            if self.told.elapsed() >= EVERY {
                self.told = Instant::now();
                (self.tell)(Event::Counting { files: self.progress.files, bytes: self.progress.bytes });
            }
            return Ok(node);
        }
        if depth >= DEEPEST {
            node.error = Some(Error::TooDeep);
            return Ok(node);
        }
        let mut entries = Vec::new();
        let cancel = self.cancel;
        let listed = self.job.from.list(&node.path, &mut |batch| {
            entries.extend(batch);
            !cancel.load(Ordering::Relaxed)
        });
        match listed {
            // Not copied, so a move must not take the folder away either.
            Ok(l) if !l.refused.is_empty() => node.error = Some(Error::BadName(l.refused.join(", "))),
            Ok(_) => {}
            Err(e @ Error::Ended(_)) => return Err(e.into()),
            Err(e) => node.error = Some(e),
        }
        for entry in entries {
            match self.job.from.join(&node.path, &entry.name) {
                Ok(path) => node.children.push(self.look(path, entry, depth + 1)?),
                Err(e) => node.error = Some(e),
            }
        }
        Ok(node)
    }

    // MARK: deleting

    /// Whether all of it is gone.
    fn delete(&mut self, node: &Node) -> Result<bool, Stop> {
        self.go_on()?;
        let item = || Item { path: node.path.clone(), into: node.path.clone() };
        if let Some(why) = &self.lost {
            self.summary.failed.push(Failed { item: item(), why: why.clone() });
            return Ok(false);
        }
        self.progress.path = node.path.display();
        let place = &self.job.from;
        let removed = if node.entry.kind == Kind::Folder {
            let mut all = true;
            for child in &node.children {
                all &= self.delete(child)?;
            }
            if !all {
                // Why is told for what is left inside.
                return Ok(false);
            }
            // What could not be read may be empty all the same.
            place.remove_folder(&node.path)
        } else {
            self.progress.files += 1;
            place.remove_file(&node.path)
        };
        self.report();
        match removed {
            // Somebody else was quicker.
            Ok(()) | Err(Error::NotFound) => {
                self.summary.files += u64::from(node.entry.kind != Kind::Folder);
                Ok(true)
            }
            Err(e) => {
                // Not empty, when what is in it could not be read: that is the reason.
                let why = node.error.as_ref().map(ToString::to_string);
                self.failed(item(), e);
                if let (Some(why), Some(last)) = (why, self.summary.failed.last_mut()) {
                    last.why = why;
                }
                Ok(false)
            }
        }
    }

    // MARK: copying and moving

    /// Copies or moves a node into a folder. Whether all of it arrived, so that what it was
    /// in may be removed by a move.
    fn put(&mut self, node: &Node, into: &PlacePath) -> Result<bool, Stop> {
        self.go_on()?;
        let item = || Item { path: node.path.clone(), into: into.clone() };
        if let Some(why) = &self.lost {
            self.summary.failed.push(Failed { item: item(), why: why.clone() });
            return Ok(false);
        }
        let (files, bytes) = (self.progress.files, self.progress.bytes);
        let result = match node.entry.kind {
            Kind::Folder => self.put_folder(node, into),
            Kind::File => self.put_file(node, into),
            Kind::Link | Kind::Other => {
                self.summary.skipped.push(node.path.display());
                Ok(false)
            }
        };
        if node.entry.kind != Kind::Folder {
            // Settled, one way or another.
            (self.progress.files, self.progress.bytes) = (files + 1, bytes + node.size());
            self.report();
        }
        match result {
            Err(Stop::Failed(e)) => {
                self.failed(item(), e);
                Ok(false)
            }
            r => r,
        }
    }

    fn put_folder(&mut self, node: &Node, into: &PlacePath) -> Result<bool, Stop> {
        let job = self.job;
        let Some((mut name, mut dest)) = self.destination(node, into)? else { return Ok(false) };
        let mut created = false;
        loop {
            let itself = job.same && dest == node.path;
            match job.to.stat(&dest, true) {
                // Into the folder that is there; what is in both is asked about one by one.
                Ok(there) if there.kind == Kind::Folder && !itself => break,
                Ok(there) => match self.exists(node, &dest, there, false)? {
                    Choice::KeepBoth => (name, dest) = self.free(into, &name)?,
                    _ => return Ok(false),
                },
                Err(Error::NotFound) => {
                    job.to.make_folder(&dest)?;
                    // As closed to others as the original from the start, but open to us.
                    let _ = job.to.set(&dest, node.entry.mode.map(|m| m | 0o700), None);
                    created = true;
                    break;
                }
                Err(e) => return Err(e.into()),
            }
        }
        let mut all = true;
        for child in &node.children {
            all &= self.put(child, &dest)?;
        }
        if created {
            // Last, because its contents change its time, and it may allow no writing. A
            // place that refuses has the folder all the same.
            let _ = job.to.set(&dest, node.entry.mode, node.entry.modified);
        }
        if let Some(e) = &node.error {
            let why = e.to_string();
            self.summary.failed.push(Failed { item: Item { path: node.path.clone(), into: into.clone() }, why });
            return Ok(false);
        }
        if all && job.work == Work::Move {
            job.from.remove_folder(&node.path)?;
        }
        Ok(all)
    }

    fn put_file(&mut self, node: &Node, into: &PlacePath) -> Result<bool, Stop> {
        let job = self.job;
        self.progress.path = node.path.display();
        (self.progress.file_done, self.progress.file_size) = (0, node.size());
        let Some((name, mut dest)) = self.destination(node, into)? else { return Ok(false) };
        let mut there = None;
        match job.to.stat(&dest, false) {
            Err(Error::NotFound) => {}
            Err(e) => return Err(e.into()),
            Ok(e) => {
                let replaceable = matches!(e.kind, Kind::File | Kind::Link) && !(job.same && dest == node.path);
                match self.exists(node, &dest, e.clone(), replaceable)? {
                    Choice::Go => there = Some(e),
                    Choice::KeepBoth => (_, dest) = self.free(into, &name)?,
                    Choice::Skip => return Ok(false),
                }
            }
        }
        if job.work == Work::Move && job.same {
            match job.from.rename(&node.path, &dest, there.is_some()) {
                Ok(()) => {
                    self.arrived(&dest);
                    return Ok(true);
                }
                // Another disk of the same place, which version 3 has no word for: copied.
                Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
                Err(Error::Server { code: FX_FAILURE, .. }) => {}
                Err(e) => return Err(e.into()),
            }
        }
        if !self.copy(node, into, &dest, there.as_ref())? {
            return Ok(false);
        }
        self.arrived(&dest);
        if job.work == Work::Move {
            let now = job.from.stat(&node.path, false)?;
            if (now.size, now.modified) != (node.entry.size, node.entry.modified) {
                return Err(Error::Changed.into());
            }
            job.from.remove_file(&node.path)?;
        }
        Ok(true)
    }

    fn arrived(&mut self, dest: &PlacePath) {
        self.summary.files += 1;
        self.written.insert(folded(dest));
    }

    /// The name a node gets in a folder, asked about where it cannot have its own; None to
    /// skip it.
    fn destination(&mut self, node: &Node, into: &PlacePath) -> Result<Option<(Name, PlacePath)>, Stop> {
        let to = &self.job.to;
        let name = node.entry.name.clone();
        match to.join(into, &name) {
            Ok(dest) => Ok(Some((name, dest))),
            Err(Error::BadName(_)) => {
                let suggested = to.usable_name(&name);
                let dest = to.join(into, &suggested)?;
                let go = self.ask(1, Ask::Name { name, suggested: suggested.clone() })? == Choice::Go;
                if !go {
                    self.summary.skipped.push(node.path.display());
                }
                Ok(go.then_some((suggested, dest)))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// `name (2).ext`, or the first number that is free.
    fn free(&self, folder: &PlacePath, name: &Name) -> Result<(Name, PlacePath), Stop> {
        let bytes = name.bytes();
        // Not the dot of `.profile`.
        let dot = bytes.iter().rposition(|b| *b == b'.').filter(|i| *i > 0).unwrap_or(bytes.len());
        for n in 2..10_000 {
            self.go_on()?;
            let numbered = Name::new([&bytes[..dot], format!(" ({n})").as_bytes(), &bytes[dot..]].concat())?;
            let path = self.job.to.join(folder, &numbered)?;
            match self.job.to.stat(&path, false) {
                Err(Error::NotFound) => return Ok((numbered, path)),
                Err(e) => return Err(e.into()),
                Ok(_) => {}
            }
        }
        Err(Error::Exists.into())
    }

    // MARK: asking

    fn exists(&mut self, node: &Node, dest: &PlacePath, there: Entry, replaceable: bool) -> Result<Choice, Stop> {
        let always = self.always[0];
        // "Replace all" is not for what this job wrote a moment ago, under a name that only
        // differs in its case: one of the two would be lost.
        let own = self.written.contains(&folded(dest));
        if always == Some(Choice::Go) && (!replaceable || own) {
            self.always[0] = None;
        }
        let ask = Ask::Exists { path: dest.display(), source: node.entry.clone(), there, replaceable };
        let choice = self.ask(0, ask);
        self.always[0] = always.or(self.always[0]);
        let choice = match choice? {
            Choice::Go if !replaceable => Choice::Skip,
            c => c,
        };
        if choice == Choice::Skip {
            self.summary.skipped.push(node.path.display());
        }
        Ok(choice)
    }

    fn ask(&mut self, kind: usize, ask: Ask) -> Result<Choice, Stop> {
        if let Some(choice) = self.always[kind] {
            return Ok(choice);
        }
        let (reply, answer) = channel();
        (self.tell)(Event::Question(Question { ask, reply }));
        loop {
            self.go_on()?;
            match answer.recv_timeout(EVERY) {
                Ok((choice, all)) => {
                    if all {
                        self.always[kind] = Some(choice);
                    }
                    return Ok(choice);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Stop::Cancelled),
            }
        }
    }

    // MARK: one file

    /// Copies a file to `dest`, over `there` when something is. False when it was skipped.
    fn copy(&mut self, node: &Node, into: &PlacePath, dest: &PlacePath, there: Option<&Entry>) -> Result<bool, Stop> {
        let job = self.job;
        // A source without permissions (Windows) leaves those of the file it replaces: a
        // script on the server can still be run.
        let mode = node.entry.mode.or(there.filter(|t| t.kind == Kind::File).and_then(|t| t.mode));
        let part = job.to.join(into, &self.part_name(node)?)?;
        let start = self.resumable(node, &part)?;
        if start == 0 {
            match job.to.remove_file(&part) {
                Ok(()) | Err(Error::NotFound | Error::Denied) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let how = if start == 0 { WriteMode::New } else { WriteMode::From(start) };
        let filled = self.fill(node, &part, how, mode);
        let result = match filled {
            // Unless it is the source that may not be read.
            Err(Stop::Failed(Error::Denied))
                if there.is_some_and(|t| t.kind == Kind::File) && job.from.read(&node.path, 0).is_ok() =>
            {
                return self.in_place(node, dest);
            }
            Ok(()) => self.finish(node, &part, dest, mode, there.is_some()),
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            // Kept only when the line was lost: that is what is gone on with. (With the
            // destination lost it stays as well, there being no way to remove it.)
            if !matches!(e, Stop::Failed(Error::Ended(_))) {
                let _ = job.to.remove_file(&part);
            }
            return Err(e);
        }
        Ok(true)
    }

    /// The name of a file while it is written. It has the source in it as a number, so that
    /// another file of that name, or a changed one, is not taken for the rest of this one.
    fn part_name(&self, node: &Node) -> Result<Name, Error> {
        // FNV-1a, 64 bits; it has to be the same the next time Ony runs.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let about = format!("{}\0{}\0{:?}\0", self.job.source, node.entry.size, node.entry.modified);
        for b in about.bytes().chain(node.path.bytes().iter().copied()) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        // Short enough for the 255 bytes most systems allow, and cut between characters.
        let name = self.job.to.usable_name(&node.entry.name);
        let mut cut = name.bytes().len().min(200);
        while cut < name.bytes().len() && name.bytes()[cut] & 0xc0 == 0x80 {
            cut -= 1;
        }
        Name::new([b".", &name.bytes()[..cut], format!(".{h:016x}.ony-part").as_bytes()].concat())
    }

    /// How much of an earlier try can be kept: 0 to start over.
    fn resumable(&self, node: &Node, part: &PlacePath) -> Result<u64, Error> {
        let Ok(there) = self.job.to.stat(part, false) else { return Ok(0) };
        let from = there.size.saturating_sub(STEP_BACK) / ALIGNED * ALIGNED;
        if from == 0 || there.kind != Kind::File || there.size > node.entry.size || node.entry.modified.is_none() {
            return Ok(0);
        }
        let at = from.saturating_sub(COMPARED);
        let length = (from - at) as usize;
        let Ok(kept) = piece(&*self.job.to, part, at, length) else { return Ok(0) };
        Ok(if piece(&*self.job.from, &node.path, at, length)? == kept { from } else { 0 })
    }

    /// Writes the source to `path`, from where `how` says, until the source's end.
    fn fill(&mut self, node: &Node, path: &PlacePath, how: WriteMode, mode: Option<u32>) -> Result<(), Stop> {
        let job = self.job;
        let start = if let WriteMode::From(at) = how { at } else { 0 };
        let mut source = job.from.read(&node.path, start)?;
        // Writable for now, whatever the original is.
        let mut target = job.to.write(path, how, mode.map(|m| m | 0o600))?;
        let before = self.progress.bytes;
        let (mut done, mut flushed) = (start, start);
        while let Some(block) = source.next()? {
            self.go_on()?;
            target.write(&block)?;
            done += block.len() as u64;
            if done - flushed >= CHECKPOINT {
                target.checkpoint()?;
                flushed = done;
            }
            self.progress.file_done = done;
            self.progress.bytes = before + done.min(node.entry.size);
            self.progress.carried += block.len() as u64;
            self.report();
        }
        // Waited for where something goes for good: the original, or the file replaced.
        target.finish(job.work == Work::Move || how == WriteMode::Over)?;
        // A source that got shorter or longer meanwhile is copied as it was found; one that
        // ended early and is as long as ever was not read to its end.
        if done < node.entry.size && job.from.stat(&node.path, true)?.size != done {
            return Err(Error::ShorterThanExpected.into());
        }
        if job.to.stat(path, true)?.size != done {
            return Err(Error::ShorterThanExpected.into());
        }
        Ok(())
    }

    /// Gives a whole part its times, its permissions and its name.
    fn finish(
        &mut self,
        node: &Node,
        part: &PlacePath,
        dest: &PlacePath,
        mode: Option<u32>,
        replace: bool,
    ) -> Result<(), Stop> {
        let job = self.job;
        self.go_on()?;
        if replace && job.work == Work::Move && self.seen_at_source(node, part)? {
            // Two connections to one server, or to this computer: replacing the file with
            // its copy and then deleting the original would leave nothing.
            return Err(Error::Same.into());
        }
        // A place that keeps neither has the file all the same.
        let _ = job.to.set(part, mode, node.entry.modified);
        Ok(job.to.rename(part, dest, replace)?)
    }

    /// Whether the part, which is beside the destination, is beside the source too: then
    /// they are one folder, whatever the two places call it.
    fn seen_at_source(&self, node: &Node, part: &PlacePath) -> Result<bool, Error> {
        let from = &self.job.from;
        let Some(folder) = from.parent(&node.path) else { return Ok(false) };
        let name = self.part_name(node)?;
        debug_assert!(part.bytes().ends_with(name.bytes()));
        match from.join(&folder, &name).and_then(|p| from.stat(&p, false)) {
            Ok(_) => Ok(true),
            Err(Error::NotFound | Error::BadName(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Over the file that is there, where nothing can be written beside it: asked first.
    fn in_place(&mut self, node: &Node, dest: &PlacePath) -> Result<bool, Stop> {
        let job = self.job;
        if self.ask(2, Ask::InPlace { path: dest.display() })? != Choice::Go {
            self.summary.skipped.push(node.path.display());
            return Ok(false);
        }
        // Writing empties the file first. If it is the source under another place's name,
        // that is the end of it, so its time is changed and the source looked at.
        let there = job.to.stat(dest, true)?;
        let before = job.from.stat(&node.path, true)?.modified;
        let Some(time) = before else { return Err(Error::Denied.into()) };
        job.to.set(dest, None, Some(time ^ 64))?;
        let same = job.from.stat(&node.path, true)?.modified != before;
        let _ = job.to.set(dest, None, there.modified);
        if same {
            return Err(Error::Same.into());
        }
        self.fill(node, dest, WriteMode::Over, None)?;
        let _ = job.to.set(dest, None, node.entry.modified);
        Ok(true)
    }
}

impl Node {
    /// What it adds to the bytes to copy: a folder's or a link's own size is not.
    fn size(&self) -> u64 {
        if self.entry.kind == Kind::File {
            self.entry.size
        } else {
            0
        }
    }
}

/// `length` bytes of a file from `at`, or what there is of them.
fn piece(place: &dyn Place, path: &PlacePath, at: u64, length: usize) -> Result<Vec<u8>, Error> {
    let mut file = place.read(path, at)?;
    let mut all = Vec::new();
    while all.len() < length {
        match file.next()? {
            Some(b) => all.extend(b),
            None => break,
        }
    }
    all.truncate(length);
    Ok(all)
}

/// Whether `path` is `folder` or inside it, by their names.
fn within(path: &PlacePath, folder: &PlacePath) -> bool {
    let (path, folder) = (path.bytes(), folder.bytes());
    path.strip_prefix(folder).is_some_and(|rest| {
        rest.is_empty() || folder.ends_with(b"/") || rest[0] == b'/' || (cfg!(windows) && rest[0] == b'\\')
    })
}

fn folded(path: &PlacePath) -> Vec<u8> {
    path.display().to_lowercase().into_bytes()
}
