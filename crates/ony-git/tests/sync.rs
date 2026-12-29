// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Git sync against real working copies: a bare repository as the remote, and two clones as
//! two people. Nothing goes over the network. Skipped where git is not installed.

use ony_git::{Git, SyncError, Synced};
use std::path::{Path, PathBuf};

const FILE: &str = "team.ony";

struct Setup {
    _dir: TempDir,
    git: Git,
    alice: PathBuf,
    bob: PathBuf,
    remote: PathBuf,
}

/// A folder deleted when the test ends.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git_in(git: &Git, dir: &Path, args: &[&str]) -> String {
    let out = git.command().args(args).current_dir(dir).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A remote with the file on `main`, and Alice's and Bob's clones of it. None of the person's
/// own Git configuration applies (a commit signing key would get in the way).
fn setup(name: &str) -> Option<Setup> {
    let git = Git::find()?;
    let dir = std::env::temp_dir().join(format!("ony-git-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = ony_git::real_path(&dir).unwrap();
    let empty = dir.join("gitconfig");
    std::fs::write(&empty, "").unwrap();
    let git = git.with_env("GIT_CONFIG_GLOBAL", &empty.to_string_lossy()).with_env("GIT_CONFIG_NOSYSTEM", "1");
    let remote = dir.join("remote.git");
    let alice = dir.join("alice");
    let bob = dir.join("bob");
    git_in(&git, &dir, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    git_in(&git, &dir, &["init", "-q", "-b", "main", "alice"]);
    configure(&git, &alice, "Alice");
    std::fs::write(alice.join(FILE), "ony: 1\nfirst\n").unwrap();
    git_in(&git, &alice, &["add", FILE]);
    git_in(&git, &alice, &["commit", "-q", "-m", "first"]);
    git_in(&git, &alice, &["remote", "add", "origin", &remote.to_string_lossy()]);
    git_in(&git, &alice, &["push", "-q", "-u", "origin", "main"]);
    git_in(&git, &dir, &["clone", "-q", &remote.to_string_lossy(), "bob"]);
    configure(&git, &bob, "Bob");
    Some(Setup { _dir: TempDir(dir), git, alice, bob, remote })
}

fn configure(git: &Git, dir: &Path, who: &str) {
    git_in(git, dir, &["config", "user.name", who]);
    git_in(git, dir, &["config", "user.email", &format!("{}@example.test", who.to_lowercase())]);
    git_in(git, dir, &["config", "commit.gpgsign", "false"]);
}

fn read(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(FILE)).unwrap()
}

macro_rules! setup_or_skip {
    ($name:expr) => {
        match setup($name) {
            Some(s) => s,
            None => {
                eprintln!("git is not installed: skipped");
                return;
            }
        }
    };
}

#[test]
fn a_file_outside_a_working_copy_or_without_a_remote_has_no_sync() {
    let s = setup_or_skip!("outside");
    let lone = s.alice.parent().unwrap().join("lone");
    std::fs::create_dir_all(&lone).unwrap();
    std::fs::write(lone.join(FILE), "x").unwrap();
    assert!(s.git.repo_of(&lone.join(FILE)).is_none(), "no working copy");
    git_in(&s.git, &lone, &["init", "-q"]);
    assert!(s.git.repo_of(&lone.join(FILE)).is_none(), "a working copy without a remote");
    let repo = s.git.repo_of(&s.alice.join(FILE)).expect("Alice's file is in a working copy");
    assert_eq!(repo.file(), FILE);
    assert_eq!(repo.upstream().as_deref(), Ok("origin/main"));
}

#[test]
fn a_change_goes_to_the_remote_and_comes_to_the_other_copy() {
    let s = setup_or_skip!("roundtrip");
    let alice = s.git.repo_of(&s.alice.join(FILE)).unwrap();
    let bob = s.git.repo_of(&s.bob.join(FILE)).unwrap();
    assert_eq!(alice.sync("nothing").unwrap(), Synced::default(), "nothing to do");

    std::fs::write(s.alice.join(FILE), "ony: 1\nfrom alice\n").unwrap();
    assert_eq!(alice.sync("Ony: team.ony").unwrap(), Synced { committed: true, pulled: false, pushed: true });
    let subject = git_in(&s.git, &s.remote, &["log", "-1", "--format=%s %an", "main"]);
    assert_eq!(subject.trim(), "Ony: team.ony Alice");

    assert_eq!(bob.sync("x").unwrap(), Synced { committed: false, pulled: true, pushed: false });
    assert_eq!(read(&s.bob), "ony: 1\nfrom alice\n");
}

#[test]
fn only_the_file_is_committed() {
    let s = setup_or_skip!("only");
    let alice = s.git.repo_of(&s.alice.join(FILE)).unwrap();
    std::fs::write(s.alice.join("notes.txt"), "mine").unwrap();
    git_in(&s.git, &s.alice, &["add", "notes.txt"]);
    std::fs::write(s.alice.join(FILE), "ony: 1\nchanged\n").unwrap();
    alice.sync("Ony: team.ony").unwrap();
    let files = git_in(&s.git, &s.remote, &["show", "--name-only", "--format=", "main"]);
    assert_eq!(files.trim(), FILE);
    let status = git_in(&s.git, &s.alice, &["status", "--porcelain"]);
    assert_eq!(status.trim(), "A  notes.txt", "the other change is left staged as it was");
}

#[test]
fn changes_to_other_files_on_both_sides_merge() {
    let s = setup_or_skip!("others");
    let alice = s.git.repo_of(&s.alice.join(FILE)).unwrap();
    let bob = s.git.repo_of(&s.bob.join(FILE)).unwrap();
    std::fs::write(s.alice.join("other.ony"), "alice's team").unwrap();
    git_in(&s.git, &s.alice, &["add", "other.ony"]);
    git_in(&s.git, &s.alice, &["commit", "-q", "-m", "other file"]);
    alice.sync("x").unwrap();

    std::fs::write(s.bob.join(FILE), "ony: 1\nfrom bob\n").unwrap();
    assert_eq!(bob.sync("Ony: team.ony").unwrap(), Synced { committed: true, pulled: true, pushed: true });
    assert!(s.bob.join("other.ony").exists(), "Alice's file came");
    alice.sync("x").unwrap();
    assert_eq!(read(&s.alice), "ony: 1\nfrom bob\n");
}

#[test]
fn both_changing_the_file_is_a_conflict_resolved_by_keeping_one() {
    let s = setup_or_skip!("conflict");
    let alice = s.git.repo_of(&s.alice.join(FILE)).unwrap();
    let bob = s.git.repo_of(&s.bob.join(FILE)).unwrap();
    std::fs::write(s.alice.join(FILE), "ony: 1\nfrom alice\n").unwrap();
    alice.sync("Ony: alice").unwrap();
    std::fs::write(s.bob.join(FILE), "ony: 1\nfrom bob\n").unwrap();

    assert_eq!(bob.sync("Ony: bob"), Err(SyncError::Conflict));
    assert_eq!(read(&s.bob), "ony: 1\nfrom bob\n", "Bob's file is as he left it, not a mix");
    let status = git_in(&s.git, &s.bob, &["status", "--porcelain"]);
    assert!(status.trim().is_empty(), "no merge left half done: {status:?}");

    // Bob keeps his: the remote gets it, and Alice's stays in the history.
    assert!(bob.resolve(true, "Ony: kept bob's").unwrap().pushed);
    alice.sync("x").unwrap();
    assert_eq!(read(&s.alice), "ony: 1\nfrom bob\n");
    let history = git_in(&s.git, &s.remote, &["log", "--format=%s", "main"]);
    assert!(history.contains("Ony: alice"), "{history}");
}

#[test]
fn taking_theirs_replaces_the_file_with_the_remotes() {
    let s = setup_or_skip!("theirs");
    let alice = s.git.repo_of(&s.alice.join(FILE)).unwrap();
    let bob = s.git.repo_of(&s.bob.join(FILE)).unwrap();
    std::fs::write(s.alice.join(FILE), "ony: 1\nfrom alice\n").unwrap();
    alice.sync("Ony: alice").unwrap();
    std::fs::write(s.bob.join(FILE), "ony: 1\nfrom bob\n").unwrap();
    assert_eq!(bob.sync("Ony: bob"), Err(SyncError::Conflict));

    assert!(bob.resolve(false, "Ony: took alice's").unwrap().pulled);
    assert_eq!(read(&s.bob), "ony: 1\nfrom alice\n");
    assert_eq!(bob.sync("x").unwrap(), Synced::default(), "in step with the remote");
}

#[test]
fn a_branch_without_upstream_says_so() {
    let s = setup_or_skip!("upstream");
    git_in(&s.git, &s.alice, &["checkout", "-q", "-b", "local-only"]);
    let alice = s.git.repo_of(&s.alice.join(FILE)).unwrap();
    std::fs::write(s.alice.join(FILE), "ony: 1\nlocal\n").unwrap();
    assert_eq!(alice.sync("x"), Err(SyncError::NoUpstream));
}

#[test]
fn a_refused_push_says_why() {
    let s = setup_or_skip!("refused");
    let alice = s.git.repo_of(&s.alice.join(FILE)).unwrap();
    // The remote refuses every push, as a protected branch does.
    let hook = s.remote.join("hooks").join("pre-receive");
    std::fs::write(&hook, "#!/bin/sh\necho 'main is protected' >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(s.alice.join(FILE), "ony: 1\nrefused\n").unwrap();
    match alice.sync("x") {
        Err(SyncError::Failed(why)) => assert!(why.contains("main is protected") || why.contains("rejected"), "{why}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_file_in_a_subfolder_syncs_and_its_conflicts_are_seen() {
    let s = setup_or_skip!("subfolder");
    let teams = s.alice.join("teams");
    std::fs::create_dir_all(&teams).unwrap();
    std::fs::write(teams.join("ops.ony"), "ony: 1\nfirst\n").unwrap();
    let alice = s.git.repo_of(&teams.join("ops.ony")).expect("in the working copy");
    assert_eq!(alice.file(), "teams/ops.ony");
    assert!(alice.sync("Ony: ops.ony").unwrap().pushed, "a new file is added and sent");

    let bob_teams = s.bob.join("teams");
    let bob_top = s.git.repo_of(&s.bob.join(FILE)).unwrap();
    assert!(bob_top.sync("x").unwrap().pulled);
    let bob = s.git.repo_of(&bob_teams.join("ops.ony")).unwrap();
    std::fs::write(teams.join("ops.ony"), "ony: 1\nfrom alice\n").unwrap();
    alice.sync("Ony: alice").unwrap();
    std::fs::write(bob_teams.join("ops.ony"), "ony: 1\nfrom bob\n").unwrap();
    assert_eq!(bob.sync("Ony: bob"), Err(SyncError::Conflict), "the conflict is this file's");
    assert!(bob.resolve(false, "Ony: took alice's").unwrap().pulled);
    assert_eq!(std::fs::read_to_string(bob_teams.join("ops.ony")).unwrap(), "ony: 1\nfrom alice\n");
}
