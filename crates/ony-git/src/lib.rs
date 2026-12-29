// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Git sync for a connection file in a Git working copy, through the system's `git`, as Ony
//! runs the system's `ssh`. Logging in to the remote is the person's own Git setup (SSH keys
//! and agent, credential helpers); nothing asks on a terminal, and a command that hangs is
//! stopped.
//!
//! A sync:
//!
//! 1. commits the file, and only the file, when it changed (`git commit -- <file>`): other
//!    changes in the working copy are the person's, and stay as they are;
//! 2. fetches the branch's upstream;
//! 3. then fast-forwards (only the remote changed), pushes (only this copy changed), or
//!    merges and pushes (both changed, as long as the merge does not conflict).
//!
//! A conflict in the file is never merged line by line: a `.ony` file is signed as a whole,
//! so a mix of two versions would open read-only as changed outside Ony. The person keeps
//! their version or takes the remote's ([`Repo::resolve`]); the other stays in the history.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long one git command may take before it is stopped: a fetch or push that waits for a
/// password nobody can type would otherwise hang the sync for good.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The `git` program, and anything to add to its environment.
#[derive(Clone, Debug)]
pub struct Git {
    program: PathBuf,
    env: Vec<(String, String)>,
}

impl Git {
    /// The system's git, from the usual places of this operating system, then PATH.
    pub fn find() -> Option<Git> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let dirs = usual_places().into_iter().chain(std::env::split_paths(&path).filter(|d| !is_apple_shim_dir(d)));
        ony_ssh::exec::find_in("git", dirs).map(Git::at)
    }

    pub fn at(program: impl Into<PathBuf>) -> Git {
        Git { program: program.into(), env: Vec::new() }
    }

    /// Adds `name=value` to every command's environment (tests: a configuration of their own).
    pub fn with_env(mut self, name: &str, value: &str) -> Git {
        self.env.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// A command for this git, with its environment: for anything this crate does not do.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        for (name, value) in &self.env {
            command.env(name, value);
        }
        command
    }

    /// The working copy `file` is in, if it is in one with a remote.
    ///
    /// Git runs in the file's own folder, and only says where that folder is inside the
    /// working copy (`--show-prefix`, always relative): no path of git's is ever opened here.
    /// MSYS2's git on Windows gives the working copy's top as `/home/…`, which Windows cannot
    /// open.
    pub fn repo_of(&self, file: &Path) -> Option<Repo> {
        let dir = file.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let name = file.file_name()?.to_string_lossy().into_owned();
        let prefix = run(self, dir, &["rev-parse", "--show-prefix"]).ok()?;
        let remotes = run(self, dir, &["remote"]).ok()?;
        if remotes.trim().is_empty() {
            return None;
        }
        // From the working copy's top, with `/`, as git names files in its own output.
        let file = format!("{}{name}", prefix.trim());
        Some(Repo { git: self.clone(), dir: dir.to_path_buf(), name, file })
    }
}

/// `path` with links resolved, in the form any git reads. On Windows, canonicalizing gives
/// the long-path form `\\?\C:\…`, which MSYS2's git cannot read: the prefix is dropped from a
/// drive path. Elsewhere it is `canonicalize` as it stands.
pub fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let real = path.canonicalize()?;
    Ok(without_verbatim_prefix(real))
}

fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    let plain = match path.to_string_lossy().strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => Some(PathBuf::from(rest)),
        _ => None,
    };
    plain.unwrap_or(path)
}

/// The places looked in before PATH. On macOS, /usr/bin/git without Apple's command line
/// tools is a stand-in that asks to install them, so it counts only when they are there.
fn usual_places() -> Vec<PathBuf> {
    if cfg!(windows) {
        let mut dirs = Vec::new();
        for var in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                dirs.push(base.join("Git").join("cmd"));
                dirs.push(base.join("Programs").join("Git").join("cmd"));
            }
        }
        dirs
    } else if cfg!(target_os = "macos") {
        let mut dirs: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect();
        if apple_tools_installed() {
            dirs.push(PathBuf::from("/usr/bin"));
        }
        dirs
    } else {
        ["/usr/bin", "/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect()
    }
}

fn apple_tools_installed() -> bool {
    Path::new("/Library/Developer/CommandLineTools/usr/bin/git").exists()
        || Path::new("/Applications/Xcode.app/Contents/Developer/usr/bin/git").exists()
}

fn is_apple_shim_dir(dir: &Path) -> bool {
    cfg!(target_os = "macos") && dir == Path::new("/usr/bin") && !apple_tools_installed()
}

/// A connection file in a working copy.
#[derive(Clone, Debug)]
pub struct Repo {
    git: Git,
    /// The file's folder, where git runs.
    dir: PathBuf,
    /// The file's name: how commands, run in `dir`, name it.
    name: String,
    /// The file, from the working copy's top, with `/`: how git's output names it.
    file: String,
}

/// What a sync did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    /// The file was committed.
    pub committed: bool,
    /// Commits came from the remote: the file may be another now, and is read again.
    pub pulled: bool,
    /// Commits went to the remote.
    pub pushed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// The branch follows no remote branch (`git push -u` sets one).
    NoUpstream,
    /// This copy and the remote both changed the file: [`Repo::resolve`].
    Conflict,
    /// Git said no: its own words.
    Failed(String),
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::NoUpstream => f.write_str("the branch follows no remote branch"),
            SyncError::Conflict => f.write_str("the file was changed here and on the remote"),
            SyncError::Failed(why) => f.write_str(why),
        }
    }
}

impl Repo {
    /// The file's folder, where git runs.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file, from the working copy's top.
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The remote branch this one follows, as `origin/main`.
    pub fn upstream(&self) -> Result<String, SyncError> {
        self.git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
            .map(|s| s.trim().to_owned())
            .map_err(|_| SyncError::NoUpstream)
    }

    /// Commits the file if it changed, then brings this copy and the remote together.
    pub fn sync(&self, message: &str) -> Result<Synced, SyncError> {
        let mut done = Synced { committed: self.commit(message)?, ..Synced::default() };
        self.upstream()?;
        self.git(&["fetch", "--quiet"]).map_err(SyncError::Failed)?;
        // Twice: a push refused because someone pushed in between fetches and goes again.
        for _ in 0..2 {
            let (ahead, behind) = self.ahead_behind()?;
            match (ahead, behind) {
                (0, 0) => return Ok(done),
                (0, _) => {
                    self.git(&["merge", "--ff-only", "--quiet", "@{u}"]).map_err(SyncError::Failed)?;
                    done.pulled = true;
                    return Ok(done);
                }
                (_, 0) => {}
                (_, _) => {
                    if let Err(why) = self.git(&["merge", "--no-edit", "--quiet", "@{u}"]) {
                        return Err(self.abandon_merge(why));
                    }
                    done.pulled = true;
                }
            }
            match self.git(&["push", "--quiet"]) {
                Ok(_) => {
                    done.pushed = true;
                    return Ok(done);
                }
                Err(why) => {
                    // Refused because the remote moved on: fetch and go again. Refused for
                    // anything else (logging in, a protected branch): say why.
                    self.git(&["fetch", "--quiet"]).map_err(SyncError::Failed)?;
                    if self.ahead_behind()?.1 == 0 {
                        return Err(SyncError::Failed(why));
                    }
                }
            }
        }
        Err(SyncError::Failed("the remote kept changing while sending; sync again".into()))
    }

    /// After a [`SyncError::Conflict`]: the file as this copy has it (`keep_mine`) or as the
    /// remote has it, the rest of the remote's changes merged as usual, and the result pushed.
    pub fn resolve(&self, keep_mine: bool, message: &str) -> Result<Synced, SyncError> {
        self.upstream()?;
        let merge = self.git(&["merge", "--no-commit", "--no-ff", "@{u}"]);
        if self.git(&["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_err() {
            // Nothing to merge any more (already up to date, or the merge failed outright).
            if let Err(why) = merge {
                return Err(SyncError::Failed(why));
            }
            return self.sync(message);
        }
        let others: Vec<String> = self.conflicted().into_iter().filter(|f| *f != self.file).collect();
        if !others.is_empty() {
            let _ = self.git(&["merge", "--abort"]);
            return Err(SyncError::Failed(format!("other files conflict too: {}", others.join(", "))));
        }
        let side = if keep_mine { "--ours" } else { "--theirs" };
        let fail = |why: String| {
            let _ = self.git(&["merge", "--abort"]);
            SyncError::Failed(why)
        };
        self.git(&["checkout", side, "--", &self.name]).map_err(fail)?;
        self.git(&["add", "--", &self.name]).map_err(fail)?;
        self.git(&["commit", "--quiet", "--no-edit", "-m", message]).map_err(fail)?;
        self.git(&["push", "--quiet"]).map_err(SyncError::Failed)?;
        Ok(Synced { committed: true, pulled: true, pushed: true })
    }

    /// Commits the file alone, if it differs from the last commit. Returns whether it did.
    fn commit(&self, message: &str) -> Result<bool, SyncError> {
        let status = self.git(&["status", "--porcelain", "--", &self.name]).map_err(SyncError::Failed)?;
        if status.trim().is_empty() {
            return Ok(false);
        }
        self.git(&["add", "--", &self.name]).map_err(SyncError::Failed)?;
        self.git(&["commit", "--quiet", "-m", message, "--", &self.name]).map_err(SyncError::Failed)?;
        Ok(true)
    }

    fn ahead_behind(&self) -> Result<(u64, u64), SyncError> {
        let counts = self.git(&["rev-list", "--left-right", "--count", "HEAD...@{u}"]).map_err(SyncError::Failed)?;
        let mut n = counts.split_whitespace().map(|c| c.parse::<u64>().unwrap_or(0));
        Ok((n.next().unwrap_or(0), n.next().unwrap_or(0)))
    }

    /// A merge that stopped: the files in conflict, then the working copy as it was.
    fn abandon_merge(&self, why: String) -> SyncError {
        let conflicted = self.conflicted();
        let _ = self.git(&["merge", "--abort"]);
        if conflicted.contains(&self.file) {
            SyncError::Conflict
        } else if !conflicted.is_empty() {
            SyncError::Failed(format!("other files conflict: {}", conflicted.join(", ")))
        } else {
            SyncError::Failed(why)
        }
    }

    fn conflicted(&self) -> Vec<String> {
        self.git(&["diff", "--name-only", "--diff-filter=U"])
            .map(|s| s.lines().map(str::to_owned).filter(|l| !l.is_empty()).collect())
            .unwrap_or_default()
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        run(&self.git, &self.dir, args)
    }
}

/// Runs git in `dir`: its output, or what it said when it failed.
fn run(git: &Git, dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new(&git.program);
    command
        .args(args)
        .current_dir(dir)
        // Nobody can answer a terminal prompt here: fail instead of waiting.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in &git.env {
        command.env(name, value);
    }
    ony_ssh::exec::without_window(&mut command);
    let mut child = command.spawn().map_err(|e| format!("git could not start: {e}"))?;
    // Read both pipes on threads, so a long output cannot fill one and stall git.
    let mut out = child.stdout.take().expect("piped");
    let mut err = child.stderr.take().expect("piped");
    let reading_out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let reading_err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("git {} took too long and was stopped", args.first().unwrap_or(&"")));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let stdout = reading_out.join().unwrap_or_default();
    let stderr = reading_err.join().unwrap_or_default();
    if status.success() {
        Ok(stdout)
    } else {
        let said = if stderr.trim().is_empty() { stdout } else { stderr };
        Err(last_words(&said).unwrap_or_else(|| format!("git {} failed", args.first().unwrap_or(&""))))
    }
}

/// What git said that matters: its last lines, without hints.
fn last_words(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("hint:")).collect();
    if lines.is_empty() {
        return None;
    }
    let from = lines.len().saturating_sub(3);
    Some(lines[from..].join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_path_prefix_is_dropped_from_a_drive_path_only() {
        assert_eq!(without_verbatim_prefix(PathBuf::from(r"\\?\C:\Users\x")), PathBuf::from(r"C:\Users\x"));
        assert_eq!(
            without_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\?\UNC\server\share"),
            "a network path keeps it: without it, it would be another path"
        );
        assert_eq!(without_verbatim_prefix(PathBuf::from("/private/var/x")), PathBuf::from("/private/var/x"));
    }

    #[test]
    fn last_words_leave_out_hints() {
        let said = "hint: Updates were rejected\nerror: failed to push some refs\n";
        assert_eq!(last_words(said).as_deref(), Some("error: failed to push some refs"));
        assert_eq!(last_words("  \n"), None);
    }
}
