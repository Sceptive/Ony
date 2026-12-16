// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: copying, moving and deleting between this computer and servers, and what may go wrong
// on the way. Nothing may be lost, whatever it is.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

use common::{noise, Scratch};
use ony_sftp::test_server::{connect, Faults};
use ony_sftp::{
    Ask, Choice, Event, Failed, Item, Job, Local, Place, PlacePath, Progress, Remote, Summary, Transfers, Work,
};

const MB: usize = 1024 * 1024;

/// A place and its folder, and the folder as this test sees it.
struct Side {
    place: Arc<dyn Place>,
    top: PlacePath,
    dir: Scratch,
}

impl Side {
    fn local(name: &str) -> Side {
        let dir = Scratch::new(name);
        Side { place: Arc::new(Local), top: PlacePath::local(&dir.0).unwrap(), dir }
    }

    fn server(name: &str) -> Side {
        Side::faulty(name, Faults::default())
    }

    fn faulty(name: &str, faults: Faults) -> Side {
        let dir = Scratch::new(name);
        Side { place: server(&dir.0, faults), top: PlacePath::new("/"), dir }
    }

    fn at(&self, path: &str) -> PlacePath {
        path.split('/').fold(self.top.clone(), |p, n| self.place.join(&p, &common::name(n)).unwrap())
    }

    fn write(&self, path: &str, data: &[u8]) {
        let p = self.dir.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir.0.join(path)).ok()
    }

    /// Everything in it: files with their contents, folders with a slash.
    fn tree(&self) -> BTreeMap<String, Vec<u8>> {
        fn walk(dir: &Path, at: &str, all: &mut BTreeMap<String, Vec<u8>>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let e = e.unwrap();
                let name = format!("{at}{}", e.file_name().to_string_lossy());
                if e.file_type().unwrap().is_dir() {
                    all.insert(format!("{name}/"), Vec::new());
                    walk(&e.path(), &format!("{name}/"), all);
                } else {
                    all.insert(name, std::fs::read(e.path()).unwrap());
                }
            }
        }
        let mut all = BTreeMap::new();
        walk(&self.dir.0, "", &mut all);
        all
    }
}

fn server(dir: &Path, faults: Faults) -> Arc<dyn Place> {
    Arc::new(Remote::new(Arc::new(connect(dir, faults).unwrap())))
}

fn job(work: Work, from: &Side, names: &[&str], to: &Side, into: &str) -> Job {
    let into = if into.is_empty() { to.top.clone() } else { to.at(into) };
    let items = names.iter().map(|n| Item { path: from.at(n), into: into.clone() }).collect();
    Job {
        work,
        from: from.place.clone(),
        to: to.place.clone(),
        same: Arc::ptr_eq(&from.place, &to.place),
        source: "me@source:22".into(),
        items,
    }
}

fn start(job: Job) -> (Transfers, u64, Receiver<Event>) {
    let (tx, events) = channel();
    let transfers = Transfers::new(move |_, e| drop(tx.send(e)));
    let id = transfers.add(job);
    (transfers, id, events)
}

fn next(events: &Receiver<Event>) -> Event {
    events.recv_timeout(Duration::from_secs(60)).expect("the job says nothing")
}

/// Runs a job to its end, `answer` deciding each question.
fn run_with(job: Job, mut answer: impl FnMut(&Ask) -> (Choice, bool)) -> (Summary, Progress) {
    let (_transfers, _, events) = start(job);
    let mut last = Progress::default();
    loop {
        match next(&events) {
            Event::Done(s) => return (s, last),
            Event::Progress(p) => last = p,
            Event::Question(q) => q.reply.send(answer(&q.ask)).unwrap(),
            Event::Counting { .. } => {}
        }
    }
}

/// A job that has nothing to ask.
fn run(job: Job) -> Summary {
    run_with(job, |a| panic!("asked: {a:?}")).0
}

fn whole(s: &Summary) {
    assert!(s.failed.is_empty() && s.skipped.is_empty() && !s.cancelled && !s.lost, "{s:?}");
}

fn tree(side: &Side) {
    side.write("site/index.html", b"<html>\r\n\x1a");
    side.write("site/empty", b"");
    side.write("site/img/logo é.png", &noise(200_000));
    side.write("site/img/deep/er/big", &noise(3 * MB + 7));
    std::fs::create_dir_all(side.dir.0.join("site/nothing here")).unwrap();
    side.write("other", b"other");
}

#[test]
fn a_tree_goes_between_any_two_places() {
    let sides = [Side::local, Side::server];
    for (i, from) in sides.iter().enumerate() {
        for (j, to) in sides.iter().enumerate() {
            let (from, to) = (from(&format!("any-from-{i}{j}")), to(&format!("any-to-{i}{j}")));
            tree(&from);
            let before = from.tree();
            let (s, p) = run_with(job(Work::Copy, &from, &["site", "other"], &to, ""), |a| panic!("{a:?}"));
            whole(&s);
            assert_eq!(s.files, 5);
            assert_eq!((p.files, p.bytes), (p.files_total, p.bytes_total));
            assert_eq!(p.carried, p.bytes_total);
            assert!(to.tree() == before && from.tree() == before);

            let to = if j == 0 { Side::local("any-moved-l") } else { Side::server("any-moved-s") };
            let s = run(job(Work::Move, &from, &["site", "other"], &to, ""));
            whole(&s);
            assert!(to.tree() == before && from.tree().is_empty(), "{:?}", from.tree().keys());
        }
    }
}

#[test]
fn times_are_kept() {
    let (from, to) = (Side::server("times-from"), Side::local("times-to"));
    from.write("d/f", b"x");
    from.place.set(&from.at("d/f"), None, Some(1_600_000_000)).unwrap();
    whole(&run(job(Work::Copy, &from, &["d"], &to, "")));
    assert_eq!(to.place.stat(&to.at("d/f"), false).unwrap().modified, Some(1_600_000_000));
}

#[cfg(unix)]
#[test]
fn permissions_are_kept_and_those_of_a_replaced_file_too() {
    use std::os::unix::fs::PermissionsExt;
    let (from, to) = (Side::server("mode-from"), Side::local("mode-to"));
    from.write("d/run", b"x");
    let mode = |s: &Side, p: &str| std::fs::metadata(s.dir.0.join(p)).unwrap().permissions().mode() & 0o777;
    for (p, m) in [("d/run", 0o540), ("d", 0o750)] {
        std::fs::set_permissions(from.dir.0.join(p), std::fs::Permissions::from_mode(m)).unwrap();
    }
    whole(&run(job(Work::Copy, &from, &["d"], &to, "")));
    assert_eq!((mode(&to, "d/run"), mode(&to, "d")), (0o540, 0o750));
}

#[test]
fn a_name_that_is_taken_is_asked_about() {
    for (choice, f, second) in
        [(Choice::Skip, &b"old"[..], None), (Choice::Go, b"new", None), (Choice::KeepBoth, b"old", Some(&b"new"[..]))]
    {
        for all in [false, true] {
            let (from, to) = (Side::local("taken-from"), Side::server("taken-to"));
            for n in ["f.tar", "g", ".profile"] {
                from.write(n, b"new");
                to.write(n, b"old");
            }
            let mut asked = 0;
            let (s, _) = run_with(job(Work::Copy, &from, &["f.tar", "g", ".profile"], &to, ""), |a| {
                assert!(matches!(a, Ask::Exists { replaceable: true, .. }), "{a:?}");
                asked += 1;
                (choice, all)
            });
            assert_eq!(asked, if all { 1 } else { 3 });
            assert!(s.failed.is_empty());
            assert_eq!(s.skipped.len(), if choice == Choice::Skip { 3 } else { 0 });
            assert_eq!(to.read("f.tar").unwrap(), f);
            assert_eq!(to.read("f (2).tar").as_deref(), second);
            assert_eq!(to.read("g (2)").as_deref(), second);
            assert_eq!(to.read(".profile (2)").as_deref(), second);
        }
    }
}

#[test]
fn replace_all_is_not_for_what_the_job_itself_wrote() {
    let (from, to) = (Side::local("own-from"), Side::local("own-to"));
    from.write("a/x", b"first");
    from.write("b/x", b"second");
    to.write("x", b"old");
    let mut asked = 0;
    let (s, _) = run_with(job(Work::Move, &from, &["a/x", "b/x"], &to, ""), |_| {
        asked += 1;
        (if asked == 1 { Choice::Go } else { Choice::KeepBoth }, true)
    });
    assert_eq!((asked, s.files), (2, 2));
    assert_eq!((to.read("x").unwrap(), to.read("x (2)").unwrap()), (b"first".to_vec(), b"second".to_vec()));
}

#[test]
fn folders_are_merged_and_a_file_is_not_taken_for_one() {
    let (from, to) = (Side::server("merge-from"), Side::server("merge-to"));
    from.write("d/new", b"new");
    from.write("d/kind/inner", b"new");
    to.write("d/old", b"old");
    to.write("d/kind", b"a file");
    let (s, _) = run_with(job(Work::Move, &from, &["d"], &to, ""), |a| {
        assert!(matches!(a, Ask::Exists { replaceable: false, .. }), "{a:?}");
        // Cannot be, so it is a skip.
        (Choice::Go, true)
    });
    assert_eq!(s.skipped.len(), 1);
    assert_eq!(to.read("d/kind").unwrap(), b"a file");
    assert_eq!((to.read("d/old").unwrap(), to.read("d/new").unwrap()), (b"old".to_vec(), b"new".to_vec()));
    // What was skipped is where it was.
    assert_eq!(from.tree().keys().collect::<Vec<_>>(), ["d/", "d/kind/", "d/kind/inner"]);
}

#[test]
fn a_move_within_a_place_carries_no_data() {
    for side in [Side::local("within-l"), Side::server("within-s")] {
        tree(&side);
        side.write("to/site/empty", b"in the way");
        let (s, p) = run_with(job(Work::Move, &side, &["site", "other"], &side, "to"), |_| (Choice::Go, false));
        whole(&s);
        assert_eq!(p.carried, 0);
        assert_eq!(side.read("to/site/empty").unwrap(), b"");
        assert_eq!(side.read("to/site/img/logo é.png").unwrap(), noise(200_000));
        assert!(side.tree().keys().all(|k| k.starts_with("to/")), "{:?}", side.tree().keys());
    }
}

#[test]
fn a_copy_beside_itself_gets_another_name() {
    let side = Side::server("beside");
    tree(&side);
    let (s, _) = run_with(job(Work::Copy, &side, &["other", "site"], &side, ""), |a| {
        assert!(matches!(a, Ask::Exists { replaceable: false, .. }), "{a:?}");
        (Choice::KeepBoth, false)
    });
    whole(&s);
    assert_eq!(side.read("other (2)").unwrap(), b"other");
    assert_eq!(side.read("site (2)/img/deep/er/big"), side.read("site/img/deep/er/big"));
}

#[test]
fn a_folder_does_not_go_into_itself() {
    let side = Side::server("itself");
    side.write("d/f", b"x");
    side.write("d/sub/g", b"y");
    side.write("d2/f", b"z");
    let before = side.tree();
    for work in [Work::Copy, Work::Move] {
        let s = run(job(work, &side, &["d"], &side, "d/sub"));
        assert_eq!(s.failed.len(), 1, "{s:?}");
        assert_eq!(side.tree(), before);
    }
    // A name that only starts the same is another folder.
    whole(&run(job(Work::Copy, &side, &["d"], &side, "d2")));

    // Over a second connection nobody can tell; it ends, and nothing is lost.
    let other =
        Side { place: server(&side.dir.0, Faults::default()), top: PlacePath::new("/"), dir: Scratch::new("x") };
    let mut j = job(Work::Move, &side, &["d"], &side, "d/sub");
    (j.to, j.same) = (other.place.clone(), false);
    run(j);
    assert_eq!(side.read("d/sub/d/f").unwrap(), b"x");
    assert_eq!(side.read("d/sub/d/sub/g").unwrap(), b"y");
}

#[test]
fn a_file_moved_onto_itself_over_a_second_connection_stays() {
    let side = Side::server("alias");
    side.write("f", b"the only one");
    for (work, faults) in [
        (Work::Move, Faults::default()),
        // Where it is written in place, a copy would do as much harm.
        (Work::Copy, Faults { no_new_files: true, ..Faults::default() }),
        (Work::Move, Faults { no_new_files: true, ..Faults::default() }),
    ] {
        let mut j = job(work, &side, &["f"], &side, "");
        (j.to, j.same) = (server(&side.dir.0, faults), false);
        let (s, _) = run_with(j, |_| (Choice::Go, false));
        assert_eq!(s.failed.len(), 1, "{s:?}");
        assert_eq!(side.tree(), BTreeMap::from([("f".to_owned(), b"the only one".to_vec())]));
    }
}

#[test]
fn where_nothing_can_be_made_a_file_is_written_over_only_when_allowed() {
    for choice in [Choice::Skip, Choice::Go] {
        let from = Side::local("over-from");
        let to = Side::faulty("over-to", Faults { no_new_files: true, ..Faults::default() });
        from.write("f", b"new");
        from.write("g", b"new");
        to.write("f", b"older and longer");
        let mut in_place = 0;
        let (s, _) = run_with(job(Work::Copy, &from, &["f", "g"], &to, ""), |a| {
            in_place += usize::from(matches!(a, Ask::InPlace { .. }));
            (if matches!(a, Ask::InPlace { .. }) { choice } else { Choice::Go }, false)
        });
        assert_eq!(in_place, 1);
        // `g` is not there, so there is nothing to write over.
        assert_eq!(s.failed.len(), 1, "{s:?}");
        let want: &[u8] = if choice == Choice::Go { b"new" } else { b"older and longer" };
        assert_eq!(to.read("f").unwrap(), want);
    }
}

#[test]
fn a_source_that_cannot_be_read_leaves_what_is_there() {
    let from = Side::faulty("unread-from", Faults { unreadable: Some(b"f".to_vec()), ..Faults::default() });
    let to = Side::local("unread-to");
    from.write("f", b"secret");
    from.write("g", b"new");
    to.write("f", b"old");
    let (s, _) = run_with(job(Work::Move, &from, &["f", "g"], &to, ""), |a| {
        assert!(matches!(a, Ask::Exists { .. }), "{a:?}");
        (Choice::Go, false)
    });
    assert_eq!((s.files, s.failed.len()), (1, 1));
    assert_eq!(to.tree(), BTreeMap::from([("f".into(), b"old".to_vec()), ("g".into(), b"new".to_vec())]));
    assert_eq!(from.read("f").unwrap(), b"secret");
}

#[test]
fn a_full_disk_fails_one_file_and_leaves_no_piece_of_it() {
    let from = Side::local("full-from");
    let to = Side::faulty("full-to", Faults { full_after: Some(MB as u64), ..Faults::default() });
    from.write("d/a big one", &noise(3 * MB));
    from.write("d/small", b"small");
    to.write("d/a big one", b"old");
    let (s, _) = run_with(job(Work::Move, &from, &["d"], &to, ""), |_| (Choice::Go, true));
    assert_eq!((s.files, s.failed.len(), s.lost), (1, 1, false), "{s:?}");
    assert_eq!(s.failed[0].item, Item { path: from.at("d/a big one"), into: to.at("d") });
    assert_eq!(to.tree().keys().collect::<Vec<_>>(), ["d/", "d/a big one", "d/small"]);
    assert_eq!(to.read("d/a big one").unwrap(), b"old");
    assert_eq!(from.tree().keys().collect::<Vec<_>>(), ["d/", "d/a big one"]);
}

fn pieces(side: &Side) -> Vec<String> {
    side.tree().into_keys().filter(|k| k.ends_with(".ony-part")).collect()
}

/// A copy whose destination hangs up after about 56 of 60 MB, then `between`, then the try
/// again: what that carried.
fn interrupted(name: &str, between: impl FnOnce(&Side, &Side)) -> u64 {
    let from = Side::local(&format!("{name}-from"));
    let mut to = Side::faulty(&format!("{name}-to"), Faults { hang_up_at: Some(1800), ..Faults::default() });
    from.write("big", &noise(60 * MB));
    from.write("later", b"later");
    let s = run(job(Work::Move, &from, &["big", "later"], &to, ""));
    assert!(s.lost, "{s:?}");
    assert_eq!(s.failed.len(), 2, "also what was not tried");
    assert_eq!(pieces(&to).len(), 1);
    assert!(to.read("big").is_none());
    assert!(from.read("big").is_some() && from.read("later").is_some());

    to.place = server(&to.dir.0, Faults::default());
    between(&from, &to);
    let want = from.read("big").unwrap();
    let items: Vec<Item> = s.failed.into_iter().map(|Failed { item, .. }| item).collect();
    let (s, p) = run_with(Job { items, ..job(Work::Move, &from, &[], &to, "") }, |a| panic!("{a:?}"));
    whole(&s);
    assert!(to.read("big").unwrap() == want);
    assert_eq!(to.read("later").unwrap(), b"later");
    assert!(from.tree().is_empty());
    p.carried
}

#[test]
fn an_interrupted_copy_goes_on_where_it_was() {
    let carried = interrupted("resume", |_, to| assert_eq!(pieces(to).len(), 1));
    assert!(carried < 50 * MB as u64, "{carried}");
}

#[test]
fn a_changed_source_is_copied_from_the_start() {
    let carried = interrupted("changed", |from, _| {
        from.write("big", &noise(60 * MB + 1));
    });
    assert_eq!(carried, (60 * MB + 1 + 5) as u64);
}

#[test]
fn a_piece_that_is_not_the_sources_is_not_gone_on_with() {
    let carried = interrupted("damaged", |_, to| {
        let piece = pieces(to).remove(0);
        let mut data = to.read(&piece).unwrap();
        data.iter_mut().for_each(|b| *b = 0);
        to.write(&piece, &data);
    });
    assert_eq!(carried, (60 * MB + 5) as u64);
}

#[test]
fn a_lost_source_is_told_and_nothing_half_done_has_the_name() {
    let from = Side::faulty("gone-from", Faults { hang_up_at: Some(60), ..Faults::default() });
    let to = Side::local("gone-to");
    from.write("f", &noise(10 * MB));
    let s = run(job(Work::Copy, &from, &["f"], &to, ""));
    assert!(s.lost && to.read("f").is_none(), "{s:?}");
}

#[test]
fn cancelling_ends_a_copy_and_takes_its_piece_away() {
    // Written to as over a network, so the file is still on its way when the first progress
    // is told, however fast this machine is (an Apple silicon Mac took 100 MB through the
    // pipe before the first report, and there was nothing left to cancel).
    let slow = Faults { write_delay: Some(Duration::from_millis(1)), ..Faults::default() };
    let (from, to) = (Side::local("cancel-from"), Side::faulty("cancel-to", slow));
    from.write("big", &noise(20 * MB));
    from.write("later", b"later");
    let (transfers, id, events) = start(job(Work::Move, &from, &["big", "later"], &to, ""));
    let waiting = transfers.add(job(Work::Copy, &from, &["later"], &to, ""));
    let mut ended = Vec::new();
    while ended.len() < 2 {
        match next(&events) {
            Event::Progress(p) if p.file_done > 0 => {
                transfers.cancel(id);
                transfers.cancel(waiting);
            }
            Event::Done(s) => ended.push(s.cancelled),
            _ => {}
        }
    }
    assert_eq!(ended, [true, true]);
    assert!(to.tree().is_empty(), "{:?}", to.tree().keys());
    assert_eq!(from.tree().len(), 2);
    assert_eq!(transfers.busy(), 0);
}

#[test]
fn a_question_nobody_answers_cancels() {
    let (from, to) = (Side::local("drop-from"), Side::server("drop-to"));
    from.write("f", b"new");
    to.write("f", b"old");
    let (_transfers, _, events) = start(job(Work::Copy, &from, &["f"], &to, ""));
    loop {
        match next(&events) {
            Event::Question(q) => drop(q),
            Event::Done(s) => break assert!(s.cancelled),
            _ => {}
        }
    }
    assert_eq!(to.read("f").unwrap(), b"old");
}

#[cfg(windows)]
#[test]
fn a_name_windows_cannot_hold_is_asked_about() {
    let from = Side::faulty("names-from", Faults { extra_names: vec![b"a:b".to_vec()], ..Faults::default() });
    let to = Side::local("names-to");
    from.write("f", b"x");
    let mut asked = Vec::new();
    let mut j = job(Work::Copy, &from, &[], &to, "");
    j.items = vec![Item { path: PlacePath::new("/"), into: to.top.clone() }];
    let (_, _) = run_with(j, |a| {
        asked.push(a.clone());
        (Choice::Go, false)
    });
    assert!(matches!(&asked[..], [Ask::Name { suggested, .. }] if suggested.display() == "a_b"), "{asked:?}");
    assert!(to.dir.0.join("root/a_b").is_dir());
}

/// A link to a folder, as a program without special rights can make one.
fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

#[test]
fn links_are_not_followed() {
    let (side, outside, to) = (Side::local("links"), Side::local("links-out"), Side::server("links-to"));
    outside.write("precious", b"precious");
    side.write("d/f", b"x");
    link(&outside.dir.0, &side.dir.0.join("d").join("link"));
    let s = run(job(Work::Copy, &side, &["d"], &to, ""));
    assert_eq!((s.files, s.skipped.len(), s.failed.len()), (1, 1, 0), "{s:?}");
    assert_eq!(to.tree().keys().collect::<Vec<_>>(), ["d/", "d/f"]);

    // A move leaves the link, and so the folder it is in.
    let to = Side::server("links-to2");
    run(job(Work::Move, &side, &["d"], &to, ""));
    assert!(side.dir.0.join("d/link").exists() && !side.dir.0.join("d/f").exists());

    // Deleting takes the link, and nothing it points to.
    side.write("d/e/g", b"y");
    whole(&run(Job::delete(side.place.clone(), vec![side.at("d")])));
    assert!(side.tree().is_empty());
    assert_eq!(outside.read("precious").unwrap(), b"precious");
}

#[test]
fn deleting_takes_a_tree_and_says_what_it_could_not() {
    let side = Side::server("delete");
    tree(&side);
    let s = run(Job::delete(side.place.clone(), vec![side.at("site")]));
    whole(&s);
    assert_eq!(s.files, 4);
    assert_eq!(side.tree().keys().collect::<Vec<_>>(), ["other"]);

    let side = Side::faulty("delete-no", Faults { read_only: true, ..Faults::default() });
    tree(&side);
    let before = side.tree();
    let s = run(Job::delete(side.place.clone(), vec![side.at("site"), side.at("other")]));
    assert_eq!(s.files, 0);
    // Each file, and the empty folder; not again every folder around them.
    assert_eq!(s.failed.len(), 6, "{s:?}");
    assert!(side.tree() == before);
}
