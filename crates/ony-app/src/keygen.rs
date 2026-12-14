// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Generate key… in the editor: an ed25519 key from the system's `ssh-keygen`. ssh-keygen
//! reads the passphrase from its terminal, never from standard input, so it runs in a
//! pseudo-terminal and the passphrase is typed at its prompts; it is never on a command line,
//! where other processes could read it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ony_term::{Command, Session, Size};

/// Where a new key for a connection goes by default: `~/.ssh/id_ed25519_<name>`, with the
/// name reduced to letters, digits, `-` and `_`.
pub fn default_path(connection: &str) -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let name: String =
        connection.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let name = if name.trim_matches('_').is_empty() { "ony".to_owned() } else { name };
    Some(PathBuf::from(home).join(".ssh").join(format!("id_ed25519_{name}")))
}

/// Makes a key at `path` (and `path.pub`). Refuses to replace an existing key.
pub fn generate(path: &Path, passphrase: &str, comment: &str) -> Result<(), String> {
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    if let Some(dir) = path.parent() {
        ony_platform::paths::create_private_dir(dir).map_err(|e| e.to_string())?;
    }
    let command = Command {
        program: ssh_keygen(),
        args: vec![
            "-q".into(),
            "-t".into(),
            "ed25519".into(),
            "-C".into(),
            comment.into(),
            "-f".into(),
            path.display().to_string(),
        ],
        ..Default::default()
    };
    let size = Size { columns: 200, lines: 10, cell_width: 8, cell_height: 16 };
    let mut session =
        Session::spawn(&command, size, 0, Arc::new(|| {})).map_err(|e| format!("could not start ssh-keygen: {e}"))?;
    let start = Instant::now();
    let mut answered = 0;
    let mut exit = None;
    while start.elapsed() < Duration::from_secs(20) {
        for n in session.notices() {
            if let ony_term::Notice::Exited(code) = n {
                exit = Some(code);
            }
        }
        if exit.is_some() {
            break;
        }
        // "Enter passphrase (empty for no passphrase):" then "Enter same passphrase again:".
        let prompts = session.screen().text().matches("passphrase").count();
        if prompts > answered {
            session.write(format!("{passphrase}\r").into_bytes());
            answered = prompts;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    match exit {
        Some(Some(0)) | Some(None) if path.exists() => Ok(()),
        Some(_) => Err(format!("ssh-keygen failed: {}", session.screen().text().trim())),
        None => Err("ssh-keygen did not finish".into()),
    }
}

/// The ssh-keygen of the OpenSSH that Ony's connections use (`ony_ssh::exec::find`: on Windows
/// the system's, before any other on PATH), or the name alone for the system to look up.
fn ssh_keygen() -> PathBuf {
    ony_ssh::exec::find("ssh-keygen").unwrap_or_else(|| PathBuf::from("ssh-keygen"))
}

/// A key path as typed: `~/` is the home folder.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        Some(rest) => std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(|h| PathBuf::from(h).join(rest))
            .unwrap_or_else(|| PathBuf::from(path)),
        None => PathBuf::from(path),
    }
}

/// The public key of a private key file: its `.pub` beside it.
pub fn public_key(path: &Path) -> Result<String, String> {
    let mut public = path.as_os_str().to_owned();
    public.push(".pub");
    std::fs::read_to_string(&public)
        .map(|s| s.trim().to_owned())
        .map_err(|e| format!("{}: {e}", PathBuf::from(public).display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_a_key_with_a_passphrase_typed_at_the_prompt() {
        let dir = std::env::temp_dir().join(format!("ony-keygen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = dir.join("id_test");
        generate(&key, "correct horse battery", "ony-test").unwrap();
        let public = public_key(&key).unwrap();
        assert!(public.starts_with("ssh-ed25519 ") && public.ends_with(" ony-test"), "{public}");
        // The passphrase is the one typed: ssh-keygen -y opens the key with it.
        let out = std::process::Command::new(ssh_keygen())
            .args(["-y", "-P", "correct horse battery", "-f"])
            .arg(&key)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let wrong = std::process::Command::new(ssh_keygen()).args(["-y", "-P", "", "-f"]).arg(&key).output().unwrap();
        assert!(!wrong.status.success());
        assert!(generate(&key, "", "again").is_err(), "an existing key is never replaced");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(default_path("db / prod").unwrap().file_name().unwrap(), "id_ed25519_db___prod");
    }
}
