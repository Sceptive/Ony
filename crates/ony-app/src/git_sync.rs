// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Git sync for a connection file kept in a Git working copy (`ony-git` does the Git part):
//! the toolbar's Sync button and its menu (by hand, or every few minutes), the question when
//! the file was changed here and on the remote, and reading the file again after a pull.
//!
//! The setting is the computer's, per file, in the preferences (`gitSync`, path to minutes,
//! 0 for by hand): the file itself is not changed by it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui_kit::component::*;
use gpui_kit::*;
use ony_git::{Git, Repo, SyncError, Synced};

use crate::dialogs::{self, Choice, Style};
use crate::prefs::Prefs;
use crate::strings::{t, tf};
use crate::workspace::Workspace;

/// The intervals the menu offers, in minutes; 0 is by hand.
pub(crate) const INTERVALS: [u64; 4] = [0, 5, 15, 30];

/// The git the tests run, with a configuration of their own; otherwise the system's.
static GIT_FOR_TESTS: Mutex<Option<Git>> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn use_git_for_tests(git: Git) {
    *GIT_FOR_TESTS.lock().unwrap() = Some(git);
}

fn git() -> Option<Git> {
    if let Some(git) = GIT_FOR_TESTS.lock().ok().and_then(|g| g.clone()) {
        return Some(git);
    }
    Git::find()
}

/// A window's file in a working copy.
pub(crate) struct GitSync {
    pub(crate) repo: Repo,
    /// The remote branch, as `origin/main`; `None` when the branch follows none.
    pub(crate) upstream: Option<String>,
    pub(crate) state: SyncState,
    /// Syncs every few minutes, when the file says so; dropped to stop.
    timer: Option<Task<()>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SyncState {
    /// Not synced since the file opened.
    Idle,
    Running,
    Done(Instant),
    /// Changed here and on the remote: waiting for Keep mine or Take theirs.
    Conflict,
    Failed(String),
}

/// The commit message for a sync of `file`: what changed is in the diff, who in the author.
fn message(file: &Path) -> String {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    format!("Ony: {name} from {}", computer_name())
}

fn computer_name() -> String {
    if let Ok(name) = std::env::var("COMPUTERNAME") {
        return name;
    }
    let mut command = std::process::Command::new("hostname");
    if cfg!(not(windows)) {
        command.arg("-s");
    }
    ony_ssh::exec::without_window(&mut command);
    command
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "this computer".to_owned())
}

impl Workspace {
    /// Looks for the working copy the file is in, off the window's thread, and starts the
    /// timer the file's setting asks for.
    pub(crate) fn find_git_repo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git = None;
        let Some(path) = self.path.clone() else { return };
        let found = cx.background_spawn(async move {
            let repo = git()?.repo_of(&path)?;
            let upstream = repo.upstream().ok();
            Some((repo, upstream))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some((repo, upstream)) = found.await else { return };
            let _ = this.update_in(cx, |w, window, cx| {
                w.git = Some(GitSync { repo, upstream, state: SyncState::Idle, timer: None });
                w.start_git_timer(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Syncs every few minutes, as the file's setting says, or not at all.
    fn start_git_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else { return };
        let minutes = Prefs::global(cx).git_sync_minutes(&path);
        let Some(git) = self.git.as_mut() else { return };
        git.timer = None;
        if minutes == 0 {
            return;
        }
        git.timer = Some(cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(minutes * 60)).await;
            let Ok(()) = this.update_in(cx, |w, window, cx| w.sync_by_timer(window, cx)) else { return };
        }));
    }

    /// The timer's sync: not while the window is locked or a question is up, and not over a
    /// conflict still waiting for its answer.
    fn sync_by_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.git.as_ref().is_some_and(|g| g.state == SyncState::Conflict);
        if self.doc.is_none() || waiting || window.has_active_dialog(cx) {
            return;
        }
        self.sync_now(window, cx);
    }

    pub(crate) fn set_git_sync_minutes(&mut self, minutes: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else { return };
        Prefs::update(cx, |p| p.set_git_sync_minutes(&path, minutes));
        self.start_git_timer(window, cx);
        cx.notify();
    }

    /// Saves, then commits the file, pulls and pushes. A pull reads the file again.
    pub(crate) fn sync_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else { return };
        let Some(git) = self.git.as_mut() else { return };
        if git.state == SyncState::Running {
            return;
        }
        if self.dirty && !self.save_now(cx) {
            return;
        }
        let Some(git) = self.git.as_mut() else { return };
        git.state = SyncState::Running;
        let repo = git.repo.clone();
        let task = cx.background_spawn(async move { repo.sync(&message(&path)) });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |w, window, cx| w.synced(result, window, cx));
        })
        .detach();
    }

    /// After a conflict: keeps this file (`keep_mine`) or takes the remote's, then pushes.
    pub(crate) fn resolve_git_conflict(&mut self, keep_mine: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else { return };
        let Some(git) = self.git.as_mut() else { return };
        git.state = SyncState::Running;
        let repo = git.repo.clone();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = if keep_mine {
            format!("Ony: kept {name} from {}", computer_name())
        } else {
            format!("Ony: took the remote's {name} on {}", computer_name())
        };
        let task = cx.background_spawn(async move { repo.resolve(keep_mine, &text) });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |w, window, cx| w.synced(result, window, cx));
        })
        .detach();
    }

    fn synced(&mut self, result: Result<Synced, SyncError>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(git) = self.git.as_mut() else { return };
        match result {
            Ok(done) => {
                git.state = SyncState::Done(Instant::now());
                if self.save_error.as_deref().is_some_and(|e| e.starts_with(&git_error_prefix())) {
                    self.save_error = None;
                }
                if done.pulled {
                    self.read_file_again(window, cx);
                }
            }
            Err(SyncError::Conflict) => {
                git.state = SyncState::Conflict;
                self.ask_git_conflict(window, cx);
            }
            Err(e) => {
                let why = match e {
                    SyncError::NoUpstream => t("Ony.Git.NoUpstream").to_owned(),
                    other => other.to_string(),
                };
                git.state = SyncState::Failed(why.clone());
                self.save_error = Some(tf("Ony.Git.Failed", &[&why]));
            }
        }
        cx.notify();
    }

    fn ask_git_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let answer = move |keep_mine: Option<bool>| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |w, cx| match keep_mine {
                    Some(keep) => w.resolve_git_conflict(keep, window, cx),
                    None => {
                        if let Some(g) = w.git.as_mut() {
                            g.state = SyncState::Failed(t("Ony.Git.ConflictWaiting").to_owned());
                        }
                        cx.notify();
                    }
                });
            }
        };
        dialogs::ask(
            window,
            cx,
            t("Ony.Git.ConflictTitle"),
            t("Ony.Git.ConflictBody"),
            vec![
                Choice::new(t("Delete.Cancel"), Style::Plain, answer(None)).on_escape(),
                Choice::new(t("Ony.Git.TakeTheirs"), Style::Plain, answer(Some(false))),
                Choice::new(t("Ony.Git.KeepMine"), Style::Primary, answer(Some(true))),
            ],
        );
    }

    /// Reads the file again after a pull, with the password it is open with, as unlocking
    /// does: the tabs follow their connections, the open folders stay open. If the password
    /// changed on the remote, the window asks for the new one.
    pub(crate) fn read_file_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(path), Some(doc)) = (self.path.clone(), self.doc.as_ref()) else { return };
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(e) => {
                self.save_error = Some(e.to_string());
                return;
            }
        };
        let password = zeroize::Zeroizing::new(doc.master_password().to_owned());
        let c = doc.cons();
        self.before_lock = c.all_nodes().into_iter().filter_map(|n| Some((n, c.get(n)?.id().to_owned()))).collect();
        // An editor open on a node would edit what the file read again numbers otherwise.
        self.editor_open = false;
        self.editor = None;
        let expanded = self.expanded.clone();
        self.doc = None;
        self.locked = Some(data);
        // As over sessions: unlocking leaves the tabs as they are, and reopens none.
        self.relocked = true;
        if self.try_unlock(&password, false, window, cx) {
            self.expanded = expanded;
            self.dirty = false;
            self.refresh_tree(cx);
        } else {
            self.save_error = Some(t("Ony.Git.PasswordChanged").to_owned());
            self.ask_unlock(window, cx);
        }
        cx.notify();
    }

    /// The Sync button's tooltip: where the file syncs to, and how it went last.
    pub(crate) fn git_status_text(&self, cx: &App) -> Option<String> {
        let git = self.git.as_ref()?;
        let to = git.upstream.clone().unwrap_or_else(|| t("Ony.Git.NoUpstreamShort").to_owned());
        let every = self.path.as_deref().map(|p| Prefs::global(cx).git_sync_minutes(p)).unwrap_or(0);
        let when = if every == 0 { t("Ony.Git.ByHand").to_owned() } else { tf("Ony.Git.Every", &[&every.to_string()]) };
        let state = match &git.state {
            SyncState::Idle => t("Ony.Git.NotYet").to_owned(),
            SyncState::Running => t("Ony.Git.Running").to_owned(),
            SyncState::Done(at) => {
                let minutes = at.elapsed().as_secs() / 60;
                if minutes == 0 {
                    t("Ony.Git.JustNow").to_owned()
                } else {
                    tf("Ony.Git.MinutesAgo", &[&minutes.to_string()])
                }
            }
            SyncState::Conflict => t("Ony.Git.ConflictWaiting").to_owned(),
            SyncState::Failed(why) => tf("Ony.Git.Failed", &[why]),
        };
        Some(format!("{}\n{state}\n{when}", tf("Ony.Git.Tooltip", &[&to])))
    }

    /// The working copy's top, for tests and the menu.
    #[allow(dead_code)]
    pub(crate) fn git_root(&self) -> Option<PathBuf> {
        self.git.as_ref().map(|g| g.repo.root().to_path_buf())
    }
}

/// How a sync error starts in the error bar, so a later good sync clears only its own.
fn git_error_prefix() -> String {
    tf("Ony.Git.Failed", &[""])
}

impl Workspace {
    /// The Sync button and its menu, for a file in a working copy.
    pub(crate) fn render_git_sync(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::assets::Lucide;
        use gpui_kit::component::button::{Button, ButtonVariants};
        use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};

        let (Some(git), Some(tip), Some(path)) = (self.git.as_ref(), self.git_status_text(cx), self.path.clone())
        else {
            return Vec::new();
        };
        let running = git.state == SyncState::Running;
        let icon = match git.state {
            SyncState::Running => Lucide::LoaderCircle,
            SyncState::Conflict | SyncState::Failed(_) => Lucide::TriangleAlert,
            _ => Lucide::RefreshCw,
        };
        let every = Prefs::global(cx).git_sync_minutes(&path);
        let this = cx.entity().downgrade();
        let menu = move |mut menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            let now = this.clone();
            menu = menu
                .item(PopupMenuItem::new(t("Ony.Git.SyncNow")).disabled(running).on_click(move |_, window, cx| {
                    let _ = now.update(cx, |w, cx| w.sync_now(window, cx));
                }))
                .separator();
            for minutes in INTERVALS {
                let this = this.clone();
                let label = if minutes == 0 {
                    t("Ony.Git.ByHand").to_owned()
                } else {
                    tf("Ony.Git.Every", &[&minutes.to_string()])
                };
                menu = menu.item(PopupMenuItem::new(label).checked(every == minutes).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |w, cx| w.set_git_sync_minutes(minutes, window, cx));
                }));
            }
            menu
        };
        vec![
            Button::new("git-sync")
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tip)
                .disabled(running)
                .on_click(cx.listener(|w, _, window, cx| w.sync_now(window, cx)))
                .into_any_element(),
            Button::new("git-sync-when")
                .ghost()
                .small()
                .icon(IconName::ChevronDown)
                .tooltip(t("Ony.Git.When"))
                .dropdown_menu(menu)
                .into_any_element(),
        ]
    }
}
