// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: what a place must do, whichever it is. Run on this computer, the test server and
// OpenSSH's own.
#![allow(dead_code)]

use std::path::PathBuf;

use ony_sftp::{Entry, Error, Kind, Name, Place, PlacePath, WriteMode};

/// A folder of its own per test, removed with it.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ony-sftp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}

/// Bytes that show a lost, doubled or misplaced block, and a pipe in text mode.
pub fn noise(length: usize) -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    (0..length)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

pub fn put(place: &dyn Place, path: &PlacePath, how: WriteMode, data: &[u8]) -> Result<(), Error> {
    let mut w = place.write(path, how, Some(0o640))?;
    for part in data.chunks(100_000) {
        w.write(part)?;
    }
    w.finish(true)
}

pub fn get(place: &dyn Place, path: &PlacePath, from: u64) -> Result<Vec<u8>, Error> {
    let mut r = place.read(path, from)?;
    let mut all = Vec::new();
    while let Some(b) = r.next()? {
        assert!(!b.is_empty());
        all.extend(b);
    }
    Ok(all)
}

pub fn list(place: &dyn Place, folder: &PlacePath) -> Vec<Entry> {
    let mut all = Vec::new();
    let end = place
        .list(folder, &mut |batch| {
            all.extend(batch);
            true
        })
        .unwrap();
    assert!(!end.stopped);
    all.sort_by(|a: &Entry, b| a.name.cmp(&b.name));
    all
}

/// Everything a pane and a copy ask of a place, in an empty folder of it.
pub fn behaves(place: &dyn Place, top: &PlacePath) {
    let at = |n: &str| place.join(top, &name(n)).unwrap();
    assert!(list(place, top).is_empty());
    assert!(matches!(place.stat(&at("none"), true), Err(Error::NotFound)));
    assert!(matches!(place.read(&at("none"), 0), Err(Error::NotFound)));

    // Around the size of a block, where an end is easily missed, and past the window.
    for n in [0, 1, 32_767, 32_768, 32_769, 3_000_000] {
        let data = noise(n);
        put(place, &at("f"), WriteMode::Over, &data).unwrap();
        assert!(get(place, &at("f"), 0).unwrap() == data, "{n} bytes");
        assert_eq!(place.stat(&at("f"), true).unwrap().size, n as u64);
    }
    let data = noise(3_000_000);
    assert!(get(place, &at("f"), 2_900_001).unwrap() == data[2_900_001..]);

    // New never touches what is there.
    assert!(matches!(put(place, &at("f"), WriteMode::New, b"x"), Err(Error::Exists)));
    assert!(get(place, &at("f"), 0).unwrap() == data);

    // Going on: what is past the point is dropped, and a shorter file is refused.
    put(place, &at("f"), WriteMode::From(1_000_000), &data[1_000_000..1_200_000]).unwrap();
    assert!(get(place, &at("f"), 0).unwrap() == data[..1_200_000]);
    assert!(matches!(put(place, &at("f"), WriteMode::From(1_200_001), b"x"), Err(Error::ShorterThanExpected)));

    place.make_folder(&at("d")).unwrap();
    assert!(matches!(place.make_folder(&at("d")), Err(Error::Exists)));
    place.set(&at("f"), Some(0o600), Some(1_700_000_000)).unwrap();
    let all = list(place, top);
    let seen: Vec<_> = all.iter().map(|e| (e.name.display(), e.kind)).collect();
    assert_eq!(seen, [("d".into(), Kind::Folder), ("f".into(), Kind::File)]);
    assert_eq!((all[1].size, all[1].modified), (1_200_000, Some(1_700_000_000)));

    // A taken name is refused and stays; replacing is asked for.
    put(place, &at("g"), WriteMode::New, b"old").unwrap();
    assert!(matches!(place.rename(&at("f"), &at("g"), false), Err(Error::Exists)));
    assert_eq!(get(place, &at("g"), 0).unwrap(), b"old");
    place.rename(&at("f"), &at("g"), true).unwrap();
    assert!(get(place, &at("g"), 0).unwrap() == data[..1_200_000]);
    assert!(matches!(place.stat(&at("f"), true), Err(Error::NotFound)));
    place.rename(&at("g"), &at("h é"), false).unwrap();

    // A folder with something in it is not removed.
    let inner = place.join(&at("d"), &name("x")).unwrap();
    put(place, &inner, WriteMode::New, b"x").unwrap();
    assert_eq!(place.parent(&inner), Some(at("d")));
    assert!(place.remove_folder(&at("d")).is_err());
    place.remove_file(&inner).unwrap();
    place.remove_folder(&at("d")).unwrap();

    // More than one reply's worth of names; and a listing that is stopped.
    for i in 0..230 {
        put(place, &at(&format!("n{i:03}")), WriteMode::New, b"").unwrap();
    }
    assert_eq!(list(place, top).len(), 231);
    assert!(place.list(top, &mut |_| false).unwrap().stopped);
}
