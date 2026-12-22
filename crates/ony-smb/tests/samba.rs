// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: SMB against Samba in Docker (scripts/smb-test-server.sh), which sets ONY_TEST_SMB,
// ONY_TEST_SMB_PLAIN, ONY_TEST_SMB_USER and ONY_TEST_SMB_PASSWORD_FILE. Without them every
// test here says it was skipped and passes. Each test works in a folder of its own.

use std::collections::BTreeMap;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;

use ony_sftp::test_server::{connect as sftp_server, Faults};
use ony_sftp::{
    Ask, Choice, Error, Event, Item, Job, Kind, Local, Name, Place, PlacePath, Remote, Summary, Transfers, Work,
    WriteMode,
};
use ony_smb::{Config, ConnectError, Encrypt, Smb};

struct Server {
    addr: String,
    plain: String,
    user: String,
    password: String,
}

fn server() -> Option<Server> {
    let (Ok(addr), Ok(plain), Ok(user), Ok(file)) = (
        std::env::var("ONY_TEST_SMB"),
        std::env::var("ONY_TEST_SMB_PLAIN"),
        std::env::var("ONY_TEST_SMB_USER"),
        std::env::var("ONY_TEST_SMB_PASSWORD_FILE"),
    ) else {
        eprintln!("skipped: ONY_TEST_SMB is not set (see scripts/smb-test-server.sh)");
        return None;
    };
    let password = std::fs::read_to_string(file).ok()?.trim().to_owned();
    Some(Server { addr, plain, user, password })
}

fn config(addr: &str, s: &Server, encrypt: Encrypt) -> Config {
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    Config {
        host: host.into(),
        port: port.parse().expect("a port"),
        username: s.user.clone(),
        password: s.password.clone(),
        encrypt,
        timeout: Duration::from_secs(10),
        ..Default::default()
    }
}

fn open(s: &Server) -> Arc<Smb> {
    Arc::new(Smb::connect(&config(&s.addr, s, Encrypt::Require)).expect("signed in"))
}

fn name(n: &str) -> Name {
    Name::new(n.as_bytes().to_vec()).unwrap()
}

fn p(text: &str) -> PlacePath {
    PlacePath::new(text)
}

/// A new folder in `share`, removed with everything in it when dropped.
struct Folder {
    smb: Arc<Smb>,
    path: PlacePath,
}

impl Folder {
    fn new(smb: &Arc<Smb>, share: &str, test: &str) -> Folder {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = p(&format!("/{share}/{test}-{nonce}"));
        smb.make_folder(&path).expect("a folder for the test");
        Folder { smb: smb.clone(), path }
    }

    fn at(&self, rest: &str) -> PlacePath {
        p(&format!("{}/{rest}", self.path.display()))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fn wipe(smb: &Smb, path: &PlacePath) {
            let mut entries = Vec::new();
            let _ = smb.list(path, &mut |batch| {
                entries.extend(batch);
                true
            });
            for e in entries {
                let child = smb.join(path, &e.name).unwrap();
                if e.kind == Kind::Folder {
                    wipe(smb, &child);
                } else {
                    let _ = smb.remove_file(&child);
                }
            }
            let _ = smb.remove_folder(path);
        }
        wipe(&self.smb, &self.path);
    }
}

fn put(place: &dyn Place, path: &PlacePath, data: &[u8], how: WriteMode) -> Result<(), Error> {
    let mut w = place.write(path, how, None)?;
    for block in data.chunks(1 << 20) {
        w.write(block)?;
    }
    w.finish(true)
}

fn get(place: &dyn Place, path: &PlacePath, from: u64) -> Result<Vec<u8>, Error> {
    let mut r = place.read(path, from)?;
    let mut all = Vec::new();
    while let Some(block) = r.next()? {
        all.extend(block);
    }
    Ok(all)
}

fn names(place: &dyn Place, folder: &PlacePath) -> Vec<String> {
    let mut all = Vec::new();
    place
        .list(folder, &mut |batch| {
            all.extend(batch.into_iter().map(|e| e.name.display()));
            true
        })
        .unwrap();
    all.sort();
    all
}

fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

#[test]
fn the_top_lists_the_shares_without_the_hidden_ones_and_a_pane_starts_where_it_is_told() {
    let Some(s) = server() else { return };
    let smb = open(&s);
    let shares = names(&*smb, &p("/"));
    for share in ["enc", "signed", "public", "hostile"] {
        assert!(shares.contains(&share.to_owned()), "{shares:?}");
    }
    assert!(!shares.iter().any(|n| n.ends_with('$')), "{shares:?}");
    assert_eq!(smb.roots(), vec![p("/")]);
    assert_eq!(smb.home().unwrap(), p("/"));
    assert_eq!(smb.parent(&p("/enc/a/b")), Some(p("/enc/a")));
    assert_eq!(smb.parent(&p("/enc")), Some(p("/")));
    assert_eq!(smb.parent(&p("/")), None);
    assert_eq!(smb.stat(&p("/enc"), false).unwrap().kind, Kind::Folder);
    assert!(smb.stat(&p("/no-such-share"), false).is_err());

    let mut c = config(&s.addr, &s, Encrypt::Require);
    c.share = Some("hostile".into());
    c.folder = Some("nested\\deeper".into());
    let started = Smb::connect(&c).unwrap();
    let home = started.home().unwrap();
    assert_eq!(home, p("/hostile/nested/deeper"));
    assert_eq!(names(&started, &home), vec!["file.txt"]);
}

#[test]
fn files_are_written_read_from_anywhere_renamed_timed_and_removed() {
    let Some(s) = server() else { return };
    let smb = open(&s);
    let dir = Folder::new(&smb, "enc", "files");
    let file = dir.at("a.txt");
    let data = noise(3 << 20, 1);

    put(&*smb, &file, &data, WriteMode::New).unwrap();
    assert!(matches!(put(&*smb, &file, b"x", WriteMode::New), Err(Error::Exists)));
    assert_eq!(get(&*smb, &file, 0).unwrap(), data);
    assert_eq!(get(&*smb, &file, 1000).unwrap(), &data[1000..]);
    assert_eq!(get(&*smb, &file, data.len() as u64).unwrap(), b"");

    // Going on with a file from where it stopped.
    put(&*smb, &file, b"tail", WriteMode::From(data.len() as u64)).unwrap();
    let mut longer = data.clone();
    longer.extend(b"tail");
    assert_eq!(get(&*smb, &file, 0).unwrap(), longer);
    put(&*smb, &file, b"short", WriteMode::Over).unwrap();
    assert_eq!(get(&*smb, &file, 0).unwrap(), b"short");

    let e = smb.stat(&file, false).unwrap();
    assert_eq!((e.kind, e.size, e.mode, e.name.display().as_str()), (Kind::File, 5, None, "a.txt"));
    smb.set(&file, Some(0o600), Some(1_500_000_000)).unwrap();
    assert_eq!(smb.stat(&file, true).unwrap().modified, Some(1_500_000_000));

    // Shares do not tell case apart: the copy of a.txt and A.txt into one folder is a
    // conflict, which the transfers ask about.
    assert_eq!(smb.stat(&dir.at("A.TXT"), false).unwrap().size, 5);

    let other = dir.at("b.txt");
    put(&*smb, &other, b"b", WriteMode::New).unwrap();
    assert!(matches!(smb.rename(&file, &other, false), Err(Error::Exists)));
    assert_eq!(get(&*smb, &other, 0).unwrap(), b"b");
    smb.rename(&file, &other, true).unwrap();
    assert_eq!(get(&*smb, &other, 0).unwrap(), b"short");
    assert!(matches!(smb.stat(&file, false), Err(Error::NotFound)));

    // A rename to another share is another disk: the move copies instead.
    match smb.rename(&other, &p("/signed/x.txt"), false) {
        Err(Error::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::CrossesDevices),
        r => panic!("{r:?}"),
    }

    let sub = dir.at("sub");
    smb.make_folder(&sub).unwrap();
    assert!(matches!(smb.make_folder(&sub), Err(Error::Exists)));
    put(&*smb, &dir.at("sub/in.txt"), b"in", WriteMode::New).unwrap();
    assert!(smb.remove_folder(&sub).is_err(), "not empty");
    assert_eq!(names(&*smb, &dir.path), vec!["b.txt", "sub"]);
    smb.remove_file(&dir.at("sub/in.txt")).unwrap();
    smb.remove_folder(&sub).unwrap();
    smb.remove_file(&other).unwrap();
    assert!(names(&*smb, &dir.path).is_empty());
    assert!(matches!(smb.remove_file(&other), Err(Error::NotFound)));

    // Nothing can be written at the top, which holds only shares, or as a share.
    assert!(matches!(put(&*smb, &p("/x.txt"), b"x", WriteMode::New), Err(Error::Denied)));
    assert!(matches!(smb.make_folder(&p("/newshare")), Err(Error::Denied)));
    assert!(matches!(smb.remove_folder(&p("/enc")), Err(Error::Denied)));
}

#[test]
fn a_listing_stops_when_asked_and_a_big_folder_comes_in_batches() {
    let Some(s) = server() else { return };
    let smb = open(&s);
    let dir = Folder::new(&smb, "enc", "many");
    // Names long enough that the server's answers, 64 KiB at most, cannot hold them all.
    for i in 0..1500 {
        put(&*smb, &dir.at(&format!("a-file-with-a-rather-long-name-{i:04}")), b"", WriteMode::New).unwrap();
    }
    let mut seen = 0;
    let listing = smb
        .list(&dir.path, &mut |batch| {
            seen += batch.len();
            false
        })
        .unwrap();
    assert!(listing.stopped && seen > 0 && seen < 1500, "{seen}");
    assert_eq!(names(&*smb, &dir.path).len(), 1500);
}

#[test]
fn names_windows_forbids_come_back_as_they_went() {
    let Some(s) = server() else { return };
    let smb = open(&s);
    let dir = Folder::new(&smb, "hostile", "names");
    let odd = ["who?", "a:b", "star*", "quote\"", "pipe|", "lt<gt>"];
    for n in odd {
        let path = smb.join(&dir.path, &name(n)).unwrap();
        put(&*smb, &path, n.as_bytes(), WriteMode::New).unwrap();
    }
    let listed = names(&*smb, &dir.path);
    let mut want: Vec<String> = odd.iter().map(|n| n.to_string()).collect();
    want.sort();
    assert_eq!(listed, want);
    for n in odd {
        assert_eq!(get(&*smb, &smb.join(&dir.path, &name(n)).unwrap(), 0).unwrap(), n.as_bytes());
    }
    assert!(matches!(smb.join(&dir.path, &name("back\\slash")), Err(Error::BadName(_))));
    // The names made on the server itself: listed, each a usable name, none a way out.
    let top = names(&*smb, &p("/hostile"));
    assert!(top.iter().any(|n| n.len() == 250), "{top:?}");
    assert!(top.iter().all(|n| n != "." && n != ".." && !n.contains('/')), "{top:?}");
}

#[test]
fn a_wrong_password_and_an_unknown_account_are_refused() {
    let Some(s) = server() else { return };
    let mut c = config(&s.addr, &s, Encrypt::Require);
    c.password = "not-the-password".into();
    let wrong = Smb::connect(&c).err().expect("refused");
    assert!(matches!(wrong, ConnectError::SignIn | ConnectError::Guest), "{wrong:?}");
    // Samba's `map to guest = bad user` answers an unknown account as a guest: refused, not
    // a connection with less than was asked for.
    c.username = "nobody_here".into();
    let unknown = Smb::connect(&c).err().expect("refused");
    assert!(matches!(unknown, ConnectError::Guest | ConnectError::SignIn | ConnectError::Encryption), "{unknown:?}");
    c.username = String::new();
    assert!(matches!(Smb::connect(&c), Err(ConnectError::NoUser)));
    c.host = "127.0.0.1".into();
    c.port = 1;
    c.username = s.user.clone();
    assert!(matches!(Smb::connect(&c), Err(ConnectError::Unreachable(_))));
}

#[test]
fn a_server_that_cannot_encrypt_is_refused_unless_the_connection_allows_it() {
    let Some(s) = server() else { return };
    let refused = Smb::connect(&config(&s.plain, &s, Encrypt::Require)).err().expect("refused");
    assert!(matches!(refused, ConnectError::Encryption), "{refused:?}");

    let smb = Smb::connect(&config(&s.plain, &s, Encrypt::Prefer)).expect("allowed");
    assert!(smb.unencrypted().is_empty());
    let shares = names(&smb, &p("/"));
    assert!(shares.contains(&"signed".to_owned()), "{shares:?}");
    let dir = Folder::new(&Arc::new(smb), "signed", "plain");
    assert_eq!(dir.smb.unencrypted(), vec!["signed".to_owned()]);
    put(&*dir.smb, &dir.at("x"), b"in the clear", WriteMode::New).unwrap();
    assert_eq!(get(&*dir.smb, &dir.at("x"), 0).unwrap(), b"in the clear");

    let off = Smb::connect(&config(&s.plain, &s, Encrypt::Off)).expect("allowed");
    let _ = names(&off, &p("/signed"));
    assert!(off.unencrypted().is_empty(), "nothing said with off");
}

#[test]
fn every_share_of_an_encrypting_server_is_encrypted_when_required() {
    let Some(s) = server() else { return };
    let smb = open(&s);
    // Required by the client, the whole session is encrypted, the share that does not ask
    // for it too.
    let dir = Folder::new(&smb, "signed", "required");
    put(&*smb, &dir.at("x"), b"sealed", WriteMode::New).unwrap();
    assert_eq!(get(&*smb, &dir.at("x"), 0).unwrap(), b"sealed");
    assert!(smb.unencrypted().is_empty());
}

// The transfers: every direction through the file manager's queue.

fn run(job: Job, mut answer: impl FnMut(&Ask) -> (Choice, bool)) -> Summary {
    let (tx, events) = channel();
    let transfers = Transfers::new(move |_, e| drop(tx.send(e)));
    transfers.add(job);
    loop {
        match events.recv_timeout(Duration::from_secs(120)).expect("the job says nothing") {
            Event::Done(s) => return s,
            Event::Question(q) => q.reply.send(answer(&q.ask)).unwrap(),
            _ => {}
        }
    }
}

fn job(work: Work, from: Arc<dyn Place>, paths: &[PlacePath], to: Arc<dyn Place>, into: &PlacePath) -> Job {
    Job {
        work,
        same: Arc::ptr_eq(&from, &to),
        from,
        to,
        source: "smb-test".into(),
        items: paths.iter().map(|p| Item { path: p.clone(), into: into.clone() }).collect(),
    }
}

fn whole(s: &Summary) {
    assert!(s.failed.is_empty() && s.skipped.is_empty() && !s.cancelled && !s.lost, "{s:?}");
}

/// A folder's files and their contents, through any place.
fn contents(place: &dyn Place, folder: &PlacePath) -> BTreeMap<String, Vec<u8>> {
    fn walk(place: &dyn Place, folder: &PlacePath, at: &str, all: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries = Vec::new();
        place
            .list(folder, &mut |b| {
                entries.extend(b);
                true
            })
            .unwrap();
        for e in entries {
            let path = place.join(folder, &e.name).unwrap();
            let key = format!("{at}{}", e.name.display());
            if e.kind == Kind::Folder {
                all.insert(format!("{key}/"), Vec::new());
                walk(place, &path, &format!("{key}/"), all);
            } else {
                all.insert(key, get(place, &path, 0).unwrap());
            }
        }
    }
    let mut all = BTreeMap::new();
    walk(place, folder, "", &mut all);
    all
}

fn fill(place: &dyn Place, top: &PlacePath) {
    let site = place.join(top, &name("site")).unwrap();
    place.make_folder(&site).unwrap();
    let css = place.join(&site, &name("css")).unwrap();
    place.make_folder(&css).unwrap();
    put(place, &place.join(&site, &name("index.html")).unwrap(), b"<html>\r\n\x1a", WriteMode::New).unwrap();
    put(place, &place.join(&site, &name("empty")).unwrap(), b"", WriteMode::New).unwrap();
    put(place, &place.join(&css, &name("big.bin")).unwrap(), &noise(9 << 20, 7), WriteMode::New).unwrap();
}

#[test]
fn smb_and_sftp_copy_and_move_both_ways_through_the_queue() {
    let Some(s) = server() else { return };
    let smb: Arc<dyn Place> = open(&s);
    let dir = Folder::new(&open(&s), "enc", "sftp");
    let scratch = std::env::temp_dir().join(format!("ony-smb-sftp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let sftp: Arc<dyn Place> = Arc::new(Remote::new(Arc::new(sftp_server(&scratch, Faults::default()).unwrap())));
    let root = PlacePath::new("/");

    // SFTP → SMB.
    fill(&*sftp, &root);
    let want = contents(&*sftp, &root);
    whole(&run(job(Work::Copy, sftp.clone(), &[p("/site")], smb.clone(), &dir.path), |a| panic!("{a:?}")));
    assert_eq!(contents(&*smb, &dir.path), want);
    let modified = sftp.stat(&p("/site/index.html"), false).unwrap().modified;
    assert_eq!(smb.stat(&dir.at("site/index.html"), false).unwrap().modified, modified);

    // Again: every file is there, so each is asked about; skipped, nothing changes.
    let mut asked = 0;
    let s2 = run(job(Work::Copy, sftp.clone(), &[p("/site")], smb.clone(), &dir.path), |a| {
        assert!(matches!(a, Ask::Exists { .. }), "{a:?}");
        asked += 1;
        (Choice::Skip, false)
    });
    assert!(asked > 0 && !s2.skipped.is_empty(), "{s2:?}");

    // SMB → SFTP, moved: it leaves SMB.
    std::fs::remove_dir_all(scratch.join("site")).unwrap();
    whole(&run(job(Work::Move, smb.clone(), &[dir.at("site")], sftp.clone(), &root), |a| panic!("{a:?}")));
    assert_eq!(contents(&*sftp, &root), want);
    assert!(names(&*smb, &dir.path).is_empty());

    // A file differing only in case is a conflict on SMB.
    put(&*smb, &dir.at("README.md"), b"old", WriteMode::New).unwrap();
    put(&*sftp, &p("/readme.md"), b"new", WriteMode::New).unwrap();
    let mut conflict = false;
    whole(&run(job(Work::Copy, sftp.clone(), &[p("/readme.md")], smb.clone(), &dir.path), |a| {
        conflict = matches!(a, Ask::Exists { .. });
        (Choice::Go, false)
    }));
    assert!(conflict);
    assert_eq!(names(&*smb, &dir.path).len(), 1);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn smb_and_this_computer_and_two_shares_copy_through_the_queue() {
    let Some(s) = server() else { return };
    let smb: Arc<dyn Place> = open(&s);
    let enc = Folder::new(&open(&s), "enc", "local");
    let signed = Folder::new(&open(&s), "signed", "other-share");
    let scratch = std::env::temp_dir().join(format!("ony-smb-local-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let local: Arc<dyn Place> = Arc::new(Local);
    let top = PlacePath::local(&scratch).unwrap();

    fill(&*local, &top);
    let want = contents(&*local, &top);
    whole(&run(
        job(Work::Copy, local.clone(), &[local.join(&top, &name("site")).unwrap()], smb.clone(), &enc.path),
        |a| panic!("{a:?}"),
    ));
    assert_eq!(contents(&*smb, &enc.path), want);

    // Between two shares of one connection: a move is a copy, since a rename cannot cross.
    whole(&run(job(Work::Move, smb.clone(), &[enc.at("site")], smb.clone(), &signed.path), |a| panic!("{a:?}")));
    assert_eq!(contents(&*smb, &signed.path), want);
    assert!(names(&*smb, &enc.path).is_empty());

    // Back, then within the share, where a move is a rename.
    whole(&run(job(Work::Move, smb.clone(), &[signed.at("site")], smb.clone(), &enc.path), |a| panic!("{a:?}")));
    let sub = enc.at("sub");
    smb.make_folder(&sub).unwrap();
    let moved = run(job(Work::Move, smb.clone(), &[enc.at("site")], smb.clone(), &sub), |a| panic!("{a:?}"));
    whole(&moved);
    assert_eq!(moved.files, 1, "one rename");
    assert_eq!(contents(&*smb, &sub), want);

    // Back here, then deleted there.
    std::fs::remove_dir_all(scratch.join("site")).unwrap();
    whole(&run(job(Work::Copy, smb.clone(), &[enc.at("sub/site")], local.clone(), &top), |a| panic!("{a:?}")));
    assert_eq!(contents(&*local, &top), want);
    whole(&run(Job::delete(smb.clone(), vec![sub]), |a| panic!("{a:?}")));
    assert!(names(&*smb, &enc.path).is_empty());
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The processes smbd serves `share` from: one for each connection that has it open.
fn serving(container: &str, share: &str) -> Vec<String> {
    let out = std::process::Command::new("docker")
        .args(["exec", container, "smbstatus", "-S"])
        .output()
        .expect("docker runs");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            (words.next() == Some(share)).then(|| words.next().unwrap_or_default().to_owned())
        })
        .collect()
}

#[test]
fn a_copy_cut_off_by_the_server_goes_on_where_it_was() {
    let Some(s) = server() else { return };
    let Ok(container) = std::env::var("ONY_TEST_SMB_CONTAINER") else {
        eprintln!("skipped: ONY_TEST_SMB_CONTAINER is not set");
        return;
    };
    let scratch = std::env::temp_dir().join(format!("ony-smb-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let data = noise(120 << 20, 3);
    std::fs::write(scratch.join("big"), &data).unwrap();
    let here: Arc<dyn Place> = Arc::new(Local);
    let from = PlacePath::new(&format!("{}/big", scratch.display()));

    let smb = open(&s);
    let mut dir = Folder::new(&smb, "drop", "cut");
    let to: Arc<dyn Place> = smb.clone();
    // Found before the copy starts, so that cutting it off is one command, done well before
    // the copy could end.
    let pids = serving(&container, "drop");
    assert!(!pids.is_empty(), "smbstatus shows the connection");
    let (tx, events) = channel();
    let transfers = Transfers::new(move |_, e| drop(tx.send(e)));
    transfers.add(job(Work::Copy, here.clone(), std::slice::from_ref(&from), to, &dir.path));
    let mut cut = false;
    let first = loop {
        match events.recv_timeout(Duration::from_secs(120)).expect("the job says nothing") {
            Event::Progress(p) if !cut && p.bytes > 20 << 20 => {
                let mut kill = std::process::Command::new("docker");
                kill.args(["exec", &container, "kill", "-9"]).args(&pids);
                assert!(kill.status().unwrap().success());
                cut = true;
            }
            Event::Done(s) => break s,
            Event::Question(q) => panic!("{:?}", q.ask),
            _ => {}
        }
    };
    drop(transfers);
    assert!(cut && first.lost && first.failed.len() == 1, "{first:?}");

    // What was written is kept beside, under a name of its own, and the try again goes on from
    // it on a new connection.
    let again = open(&s);
    dir.smb = again.clone();
    let parts: Vec<_> = contents(&*again, &dir.path).into_keys().collect();
    assert!(parts.len() == 1 && parts[0].ends_with(".ony-part"), "{parts:?}");
    let to: Arc<dyn Place> = again.clone();
    let items: Vec<PlacePath> = first.failed.into_iter().map(|f| f.item.path).collect();
    let (tx, events) = channel();
    let transfers = Transfers::new(move |_, e| drop(tx.send(e)));
    transfers.add(job(Work::Copy, here, &items, to, &dir.path));
    let mut carried = 0;
    let second = loop {
        match events.recv_timeout(Duration::from_secs(120)).expect("the job says nothing") {
            Event::Progress(p) => carried = p.carried,
            Event::Done(s) => break s,
            Event::Question(q) => panic!("{:?}", q.ask),
            _ => {}
        }
    };
    whole(&second);
    assert!(carried < 110 << 20, "carried {carried} of {}", data.len());
    assert_eq!(contents(&*again, &dir.path), BTreeMap::from([("big".to_owned(), data)]));
    std::fs::remove_dir_all(&scratch).unwrap();
}
