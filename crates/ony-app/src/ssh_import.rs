// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! File > Import SSH Configuration…: OpenSSH's hosts (`~/.ssh/config`, `/etc/ssh/ssh_config`,
//! a file or a folder such as `ssh_config.d` chosen by hand) as SSH connections, in a folder
//! of their own.

use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt;
use gpui_kit::*;
use ony_core::ssh_config::{self, SshConfig};
use ony_ssh::auth::home_dir;
use ony_ssh::import::{import, Imported};

use crate::dialogs::{self, Choice, Style};
use crate::strings::{t, tf};
use crate::workspace::Workspace;

/// The person's own configuration and the system's, those of them that exist.
pub(crate) fn standard_files(home: Option<&Path>) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = home.map(|h| h.join(".ssh").join("config")).into_iter().collect();
    files.push(PathBuf::from(if cfg!(windows) { "C:/ProgramData/ssh/ssh_config" } else { "/etc/ssh/ssh_config" }));
    files.retain(|f| f.is_file());
    files
}

/// A path as people write it: the home folder as `~`.
fn shown(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A folder's name for what was imported: the path for the standard files, otherwise the
/// file with the folder it is in, which is enough to tell one team's `config` from another's.
fn short(path: &Path, home: Option<&Path>) -> String {
    let full = shown(path, home);
    if full.starts_with("~/.ssh/") || full.starts_with("/etc/ssh/") {
        return full;
    }
    let parts: Vec<String> =
        path.components().rev().take(2).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// Reads a configuration file, or every file in a folder as `Include <folder>/*` would.
pub(crate) fn read(path: &Path, home: Option<&Path>) -> std::io::Result<SshConfig> {
    if path.is_dir() {
        let include = format!("Include \"{}/*\"", path.display());
        let mut config = ssh_config::parse(&include, &path.join("*"), home);
        config.files.remove(0);
        Ok(config)
    } else {
        ssh_config::read(path, home)
    }
}

impl Workspace {
    /// Asks which configuration to import: the person's, the system's, or one chosen.
    pub(crate) fn ask_import_ssh_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable() || window.has_active_dialog(cx) {
            return;
        }
        let home = home_dir();
        let this = cx.entity().downgrade();
        let mut choices: Vec<Choice> = standard_files(home.as_deref())
            .into_iter()
            .enumerate()
            .map(|(i, path)| {
                let this = this.clone();
                let label = shown(&path, home.as_deref());
                Choice::new(label, if i == 0 { Style::Primary } else { Style::Plain }, move |window, cx| {
                    let path = path.clone();
                    let _ = this.update(cx, |w, cx| w.import_ssh_config(&path, window, cx));
                })
            })
            .collect();
        choices.push(Choice::new(t("Ony.SshImport.Choose"), Style::Plain, move |window, cx| {
            let chosen = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: true,
                multiple: false,
                prompt: Some(t("Ony.SshImport.Import").into()),
            });
            let this = this.clone();
            let window = window.window_handle();
            cx.spawn(async move |cx| {
                let Ok(Ok(Some(paths))) = chosen.await else { return };
                let Some(path) = paths.into_iter().next() else { return };
                let _ = window.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |w, cx| w.import_ssh_config(&path, window, cx));
                });
            })
            .detach();
        }));
        choices.push(Choice::cancel(t("Ony.SshImport.Cancel")));
        dialogs::ask(window, cx, t("Ony.SshImport.Title"), t("Ony.SshImport.Body"), choices);
    }

    /// Imports the hosts of `path` into a new folder at the top of the file, and says what
    /// was added and what was left out.
    pub(crate) fn import_ssh_config(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable() {
            return;
        }
        let home = home_dir();
        let name = shown(path, home.as_deref());
        let config = match read(path, home.as_deref()) {
            Ok(c) => c,
            Err(e) => {
                let body = tf("Ony.SshImport.Unreadable", &[&name, &e.to_string()]);
                return dialogs::ask(
                    window,
                    cx,
                    t("Ony.SshImport.Title"),
                    body,
                    vec![Choice::cancel(t("Ony.SshImport.OK"))],
                );
            }
        };
        if config.hosts.is_empty() {
            let body = tf("Ony.SshImport.NoHosts", &[&name]);
            return dialogs::ask(
                window,
                cx,
                t("Ony.SshImport.Title"),
                body,
                vec![Choice::cancel(t("Ony.SshImport.OK"))],
            );
        }
        let folder_name = tf("Ony.SshImport.Folder", &[&short(path, home.as_deref())]);
        let mut done = Imported::default();
        self.change(|cons| done = import(cons, &config.hosts, &folder_name, None), cx);
        if let Some(folder) = done.folder {
            if let Some(id) = self.doc.as_ref().and_then(|d| d.cons().get(folder)).map(|n| n.id().to_owned()) {
                self.expanded.insert(id);
            }
            self.refresh_tree(cx);
            self.select(folder, cx);
        }
        let body = summary(&name, &config, &done, home.as_deref());
        dialogs::ask(window, cx, t("Ony.SshImport.Done"), body, vec![Choice::cancel(t("Ony.SshImport.OK"))]);
    }
}

/// What the import did, a sentence per thing worth knowing.
fn summary(name: &str, config: &SshConfig, done: &Imported, home: Option<&Path>) -> String {
    let mut lines = Vec::new();
    if done.added == 0 {
        lines.push(tf("Ony.SshImport.AllThere", &[name]));
    } else {
        let files = config.files.len().max(1).to_string();
        lines.push(tf("Ony.SshImport.Added", &[&done.added.to_string(), &files]));
        if done.jump_hosts > 0 {
            lines.push(tf("Ony.SshImport.JumpHosts", &[&done.jump_hosts.to_string()]));
        }
        if !done.already_there.is_empty() {
            lines.push(tf("Ony.SshImport.AlreadyThere", &[&done.already_there.join(", ")]));
        }
    }
    if !done.proxy_command.is_empty() {
        lines.push(tf("Ony.SshImport.ProxyCommand", &[&done.proxy_command.join(", ")]));
    }
    if config.match_blocks > 0 {
        lines.push(tf("Ony.SshImport.Match", &[&config.match_blocks.to_string()]));
    }
    if !config.unreadable.is_empty() {
        let list: Vec<String> = config.unreadable.iter().map(|p| shown(p, home)).collect();
        lines.push(tf("Ony.SshImport.SkippedFiles", &[&list.join(", ")]));
    }
    lines.join("\n\n")
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would shadow std's.
    use std::path::Path;

    use super::{read, short, shown};

    #[test]
    fn a_folder_is_read_as_every_file_in_it() {
        let dir = std::env::temp_dir().join(format!("ony-ssh-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.conf"), "Host a\n  HostName a.example\n").unwrap();
        std::fs::write(dir.join("b"), "Host b\n").unwrap();
        let config = read(&dir, None).unwrap();
        assert_eq!(config.hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(config.files, [dir.join("a.conf"), dir.join("b")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn paths_under_home_are_shown_with_a_tilde() {
        let home = Path::new("/Users/someone");
        assert_eq!(shown(Path::new("/Users/someone/.ssh/config"), Some(home)), "~/.ssh/config");
        assert_eq!(shown(Path::new("/etc/ssh/ssh_config"), Some(home)), "/etc/ssh/ssh_config");
        assert_eq!(short(Path::new("/Users/someone/.ssh/config"), Some(home)), "~/.ssh/config");
        assert_eq!(short(Path::new("/Users/someone/work/team/ssh_config"), Some(home)), "team/ssh_config");
    }
}
