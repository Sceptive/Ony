// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! This computer's files.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::place::{Entry, Kind, Listing, Name, Place, PlacePath, ReadFile, WriteFile, WriteMode};
use crate::{Error, Result};

/// How much is read at once, and how many entries are handed over at once.
const BLOCK: usize = 256 * 1024;
const BATCH: usize = 500;

pub struct Local;

#[cfg(unix)]
fn os(path: &PlacePath) -> Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(path.0.clone())))
}

#[cfg(not(unix))]
fn os(path: &PlacePath) -> Result<PathBuf> {
    String::from_utf8(path.0.clone()).map(PathBuf::from).map_err(|_| Error::BadName(path.display()))
}

#[cfg(unix)]
fn bytes(s: &std::ffi::OsStr) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    Some(s.as_bytes().to_vec())
}

/// None for a name that is not text (an unpaired surrogate), which Ony could show but not
/// find again.
#[cfg(not(unix))]
fn bytes(s: &std::ffi::OsStr) -> Option<Vec<u8>> {
    s.to_str().map(|s| s.as_bytes().to_vec())
}

impl PlacePath {
    /// A path of this computer, from a dialog or a drag.
    pub fn local(path: &Path) -> Result<PlacePath> {
        bytes(path.as_os_str()).map(PlacePath).ok_or_else(|| Error::BadName(path.display().to_string()))
    }
}

fn entry(name: Name, m: &Metadata) -> Entry {
    let t = m.file_type();
    let kind = match () {
        _ if t.is_symlink() => Kind::Link,
        _ if t.is_dir() => Kind::Folder,
        _ if t.is_file() => Kind::File,
        _ => Kind::Other,
    };
    let modified = m.modified().ok().map(|t| match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    });
    #[cfg(unix)]
    let mode = Some(std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o7777);
    #[cfg(not(unix))]
    let mode = None;
    Entry { name, kind, size: m.len(), modified, mode }
}

/// Whether Windows can hold a name, and hold it as itself: `a:b` is a stream of `a`, `CON`
/// the console, and a trailing dot or space is dropped.
fn windows_holds(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |p: &str| {
        stem.strip_prefix(p)
            .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
    };
    let device =
        matches!(&stem[..], "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT");
    !device && !name.ends_with(['.', ' ']) && !name.contains(|c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c))
}

/// The nearest name Windows holds.
fn for_windows(name: &str) -> String {
    let swapped: String = name.chars().map(|c| if c < ' ' || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let trimmed = swapped.trim_end_matches(['.', ' ']);
    let kept = if trimmed.is_empty() { "_" } else { trimmed };
    if windows_holds(kept) {
        kept.to_owned()
    } else {
        format!("_{kept}")
    }
}

/// Whether two paths are one file: then a rename is a change of its name's case.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| fs::symlink_metadata(p).map(|m| (m.dev(), m.ino())).ok();
        id(a).is_some() && id(a) == id(b)
    }
    #[cfg(not(unix))]
    {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    }
}

impl Place for Local {
    fn home(&self) -> Result<PlacePath> {
        PlacePath::local(&ony_ssh::auth::home_dir().ok_or(Error::NotFound)?)
    }

    #[cfg(windows)]
    fn roots(&self) -> Vec<PlacePath> {
        // SAFETY: takes nothing, returns a bit for each drive letter in use.
        let drives = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        (0..26u8).filter(|i| drives & (1 << i) != 0).map(|i| PlacePath(vec![b'A' + i, b':', b'\\'])).collect()
    }

    #[cfg(not(windows))]
    fn roots(&self) -> Vec<PlacePath> {
        vec![PlacePath(b"/".to_vec())]
    }

    fn parent(&self, path: &PlacePath) -> Option<PlacePath> {
        PlacePath::local(os(path).ok()?.parent()?).ok().filter(|p| !p.0.is_empty())
    }

    fn join(&self, folder: &PlacePath, name: &Name) -> Result<PlacePath> {
        if cfg!(windows) && !std::str::from_utf8(name.bytes()).is_ok_and(windows_holds) {
            return Err(Error::BadName(name.display()));
        }
        PlacePath::local(&os(folder)?.join(os(&PlacePath(name.bytes().to_vec()))?))
    }

    fn usable_name(&self, name: &Name) -> Name {
        if !cfg!(windows) {
            return name.clone();
        }
        Name::new(for_windows(&name.display())).unwrap_or_else(|_| name.clone())
    }

    fn list(&self, folder: &PlacePath, take: &mut dyn FnMut(Vec<Entry>) -> bool) -> Result<Listing> {
        let mut listing = Listing::default();
        let mut batch = Vec::new();
        for item in fs::read_dir(os(folder)?)? {
            let item = item?;
            let Some(name) = bytes(&item.file_name()).and_then(|b| Name::new(b).ok()) else {
                listing.refused.push(item.file_name().to_string_lossy().into_owned());
                continue;
            };
            // Without following links. One that went away meanwhile is left out.
            let Ok(m) = item.metadata() else { continue };
            batch.push(entry(name, &m));
            if batch.len() == BATCH && !take(std::mem::take(&mut batch)) {
                listing.stopped = true;
                return Ok(listing);
            }
        }
        listing.stopped = !batch.is_empty() && !take(batch);
        Ok(listing)
    }

    fn stat(&self, path: &PlacePath, follow: bool) -> Result<Entry> {
        let p = os(path)?;
        let m = if follow { fs::metadata(&p)? } else { fs::symlink_metadata(&p)? };
        // A top has no name of its own.
        let name = p.file_name().and_then(bytes).unwrap_or_else(|| b"root".to_vec());
        Ok(entry(Name::new(name)?, &m))
    }

    fn read(&self, path: &PlacePath, from: u64) -> Result<Box<dyn ReadFile>> {
        let mut file = File::open(os(path)?)?;
        if from > 0 {
            file.seek(SeekFrom::Start(from))?;
        }
        Ok(Box::new(Reading(file)))
    }

    fn write(&self, path: &PlacePath, how: WriteMode, mode: Option<u32>) -> Result<Box<dyn WriteFile>> {
        let mut options = OpenOptions::new();
        options.write(true);
        match how {
            WriteMode::New => options.create_new(true),
            WriteMode::Over => options.create(true).truncate(true),
            WriteMode::From(_) => &mut options,
        };
        #[cfg(unix)]
        if let Some(mode) = mode {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode & 0o777);
        }
        #[cfg(not(unix))]
        let _ = mode;
        let mut file = options.open(os(path)?)?;
        if let WriteMode::From(at) = how {
            if file.metadata()?.len() < at {
                return Err(Error::ShorterThanExpected);
            }
            // Anything past it is not known to be right.
            file.set_len(at)?;
            file.seek(SeekFrom::Start(at))?;
        }
        Ok(Box::new(Writing(file)))
    }

    fn make_folder(&self, path: &PlacePath) -> Result<()> {
        Ok(fs::create_dir(os(path)?)?)
    }

    fn rename(&self, from: &PlacePath, to: &PlacePath, replace: bool) -> Result<()> {
        let (from, to) = (os(from)?, os(to)?);
        // The system's rename replaces without asking. Between the look and the rename there
        // is a moment in which another program could make the file; std has no call without it.
        if !replace && fs::symlink_metadata(&to).is_ok() && !same_file(&from, &to) {
            return Err(Error::Exists);
        }
        Ok(fs::rename(from, to)?)
    }

    fn remove_file(&self, path: &PlacePath) -> Result<()> {
        let p = os(path)?;
        // Windows removes a link to a folder as a folder: the link alone, not what is in it.
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTypeExt;
            if fs::symlink_metadata(&p)?.file_type().is_symlink_dir() {
                return Ok(fs::remove_dir(p)?);
            }
        }
        Ok(fs::remove_file(p)?)
    }

    fn remove_folder(&self, path: &PlacePath) -> Result<()> {
        Ok(fs::remove_dir(os(path)?)?)
    }

    fn set(&self, path: &PlacePath, mode: Option<u32>, modified: Option<i64>) -> Result<()> {
        let p = os(path)?;
        if let Some(secs) = modified {
            let d = Duration::from_secs(secs.unsigned_abs());
            let time = if secs < 0 { UNIX_EPOCH.checked_sub(d) } else { UNIX_EPOCH.checked_add(d) };
            let time: SystemTime = time.ok_or(Error::Protocol("a time out of range"))?;
            OpenOptions::new().write(true).open(&p)?.set_modified(time)?;
        }
        // After the time, which a file made read-only would not take.
        #[cfg(unix)]
        if let Some(mode) = mode {
            fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(mode & 0o777))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        Ok(())
    }
}

struct Reading(File);

impl ReadFile for Reading {
    fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let mut block = vec![0; BLOCK];
        let n = self.0.read(&mut block)?;
        block.truncate(n);
        Ok((n > 0).then_some(block))
    }
}

struct Writing(File);

impl WriteFile for Writing {
    fn write(&mut self, block: &[u8]) -> Result<()> {
        Ok(self.0.write_all(block)?)
    }

    fn checkpoint(&mut self) -> Result<()> {
        Ok(self.0.sync_all()?)
    }

    fn finish(mut self: Box<Self>, sync: bool) -> Result<()> {
        if sync {
            self.checkpoint()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{for_windows, windows_holds};

    #[test]
    fn windows_is_not_given_names_it_takes_for_something_else() {
        for bad in
            ["a:b", "CON", "con.txt", "Lpt1", "COM9.log", "nul", "end.", "end ", "a\\b", "..\\x", "what?", "a\tb"]
        {
            assert!(!windows_holds(bad), "{bad:?}");
            assert!(windows_holds(&for_windows(bad)), "{bad:?} became {:?}", for_windows(bad));
        }
        for good in ["a", ".profile", "console", "COM10", "a.b.c", "é"] {
            assert!(windows_holds(good), "{good:?}");
            assert_eq!(for_windows(good), good);
        }
        assert_eq!(for_windows("a:b"), "a_b");
        assert_eq!(for_windows("con.txt"), "_con.txt");
        assert_eq!(for_windows("..."), "_");
    }
}
