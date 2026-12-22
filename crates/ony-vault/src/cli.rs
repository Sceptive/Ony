// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Running a password manager's command line tool (1Password's `op`, Proton Pass's
//! `pass-cli`): finding it where an app started from the Finder does not look, and running it
//! with nothing on its input, both its outputs drained, a time limit, and a way to stop it.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How a run ended.
#[derive(Debug)]
pub(crate) enum Ran {
    /// It exited: whether it succeeded, and what it wrote to its output and its error output.
    Exited { success: bool, out: Vec<u8>, err: Vec<u8> },
    /// The program is not there.
    Missing,
    /// `cancelled` said so; the program was stopped.
    Cancelled,
    /// It took longer than allowed; the program was stopped.
    TimedOut,
    /// It could not be started or watched.
    Failed(String),
}

/// `name` in the usual places on this system, `extra` first, then along PATH, which an app
/// started from the macOS Finder has short.
pub(crate) fn find(name: &str, extra: &[PathBuf]) -> Option<PathBuf> {
    let mut places: Vec<PathBuf> = extra.to_vec();
    places.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    places.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// Runs `program` with `args` and `env` added to its environment. Its standard input is empty.
pub(crate) fn run<S: AsRef<OsStr>>(
    program: &Path,
    args: &[S],
    env: &[(&str, &str)],
    wait: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Ran {
    if cancelled() {
        return Ran::Cancelled;
    }
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env {
        command.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ran::Missing,
        Err(e) => return Ran::Failed(e.to_string()),
    };
    // Both pipes drained as it goes: reading one to the end first hangs a tool that fills the
    // other meanwhile.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut out);
            }
            out
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => return Ran::Failed(e.to_string()),
        }
        if cancelled() || started.elapsed() > wait {
            let _ = child.kill();
            let _ = child.wait();
            return if cancelled() { Ran::Cancelled } else { Ran::TimedOut };
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Ran::Exited { success: status.success(), out: out.join().unwrap_or_default(), err: err.join().unwrap_or_default() }
}
