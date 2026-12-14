// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! OpenSSH's client configuration (`~/.ssh/config`, `/etc/ssh/ssh_config` and what they
//! include), read for its hosts: each name a `Host` line gives without a wildcard, with the
//! host name, user, port, key and jump hosts ssh would use for it.
//!
//! The rules are ssh_config(5)'s: keywords are case-insensitive and take their arguments after
//! spaces or one `=`; for each setting the first value that applies wins; a `Host` block
//! applies when one of its patterns matches (`*` and `?`) and none of its `!` patterns does;
//! lines before the first `Host` apply to every host; `Include` reads more files in place,
//! with `~` and the wildcards `*` and `?` in the file name, relative ones from `~/.ssh` (or
//! from `/etc/ssh` for the system's file). `Match` blocks depend on things known only when ssh
//! runs (the local user, the result of a command), so nothing in them is used.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// How deep `Include` may go, as in OpenSSH (`READCONF_MAX_DEPTH`).
const MAX_DEPTH: usize = 16;

/// A host the configuration names, with what ssh would use to reach it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SshHost {
    /// The name in the `Host` line, which `ssh <alias>` takes.
    pub alias: String,
    /// `HostName`, with `%h` filled in; the alias when there is none.
    pub hostname: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// The first `IdentityFile`, as written (`~` and ssh's `%` tokens left for ssh), and only
    /// when a block naming this host gives it: a key set for every host (`Host *`) is one ssh
    /// offers along with the others, not the one key this host takes.
    pub identity_file: Option<String>,
    /// `ProxyJump`, outermost first; empty for none.
    pub jump: Vec<Hop>,
    /// The host is reached through a `ProxyCommand`, which a connection cannot hold.
    pub proxy_command: bool,
    /// The file whose `Host` line named it first.
    pub file: PathBuf,
}

/// One jump host of `ProxyJump`: `[user@]host[:port]`, or the same as an `ssh://` URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hop {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
}

/// What reading a configuration found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SshConfig {
    pub hosts: Vec<SshHost>,
    /// Every file read, the first one included, in the order they were read.
    pub files: Vec<PathBuf>,
    /// `Match` blocks, which are left out.
    pub match_blocks: usize,
    /// Files an `Include` names that could not be read (a wildcard that matches nothing is
    /// not one: ssh ignores it too).
    pub unreadable: Vec<PathBuf>,
}

/// Where a line applies.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Scope {
    All,
    Host(Vec<String>),
    Match,
}

#[derive(Debug)]
struct Line {
    scope: Scope,
    keyword: String,
    args: Vec<String>,
}

struct Reader<'a> {
    home: Option<&'a Path>,
    /// Where a relative `Include` is looked for, then the including file's own folder.
    base: PathBuf,
    lines: Vec<Line>,
    /// The names `Host` lines give without wildcards, first appearance first, with the file.
    aliases: Vec<(String, usize)>,
    seen: HashSet<String>,
    files: Vec<PathBuf>,
    match_blocks: usize,
    unreadable: Vec<PathBuf>,
}

/// Reads the configuration in `path` and everything it includes. `home` is the folder `~`
/// stands for. Fails only when `path` itself cannot be read.
pub fn read(path: &Path, home: Option<&Path>) -> std::io::Result<SshConfig> {
    let text = std::fs::read_to_string(path)?;
    Ok(parse(&text, path, home))
}

/// The same as [`read`], for a configuration already in memory; `path` names it, and decides
/// where its relative `Include`s are looked for.
pub fn parse(text: &str, path: &Path, home: Option<&Path>) -> SshConfig {
    let system = path.starts_with("/etc/ssh") || path.starts_with("/private/etc/ssh");
    let base = if system {
        PathBuf::from("/etc/ssh")
    } else {
        home.map(|h| h.join(".ssh")).unwrap_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default())
    };
    let mut r = Reader {
        home,
        base,
        lines: Vec::new(),
        aliases: Vec::new(),
        seen: HashSet::new(),
        files: Vec::new(),
        match_blocks: 0,
        unreadable: Vec::new(),
    };
    r.files.push(path.to_path_buf());
    r.read_text(text, 0, Scope::All, 0);
    r.finish()
}

impl Reader<'_> {
    fn read_text(&mut self, text: &str, file: usize, outer: Scope, depth: usize) {
        let mut scope = outer;
        for raw in text.lines() {
            let Some((keyword, args)) = split_line(raw) else { continue };
            match keyword.as_str() {
                "host" => {
                    for p in &args {
                        if is_concrete(p) && self.seen.insert(p.to_lowercase()) {
                            self.aliases.push((p.clone(), file));
                        }
                    }
                    scope = Scope::Host(args);
                }
                "match" => {
                    // `Match all` is the one condition known without running ssh.
                    scope = if args.len() == 1 && args[0].eq_ignore_ascii_case("all") {
                        Scope::All
                    } else {
                        self.match_blocks += 1;
                        Scope::Match
                    };
                }
                "include" => {
                    if depth >= MAX_DEPTH {
                        continue;
                    }
                    for pattern in &args {
                        for path in self.expand(pattern, file) {
                            if self.files.contains(&path) {
                                continue;
                            }
                            match std::fs::read_to_string(&path) {
                                Ok(text) => {
                                    self.files.push(path);
                                    let index = self.files.len() - 1;
                                    self.read_text(&text, index, scope.clone(), depth + 1);
                                }
                                Err(_) if path.is_dir() => {}
                                Err(_) => self.unreadable.push(path),
                            }
                        }
                    }
                }
                _ => self.lines.push(Line { scope: scope.clone(), keyword, args }),
            }
        }
    }

    /// The files an `Include` argument names, sorted as ssh's glob sorts them.
    fn expand(&self, pattern: &str, from: usize) -> Vec<PathBuf> {
        let pattern = match (pattern.strip_prefix('~'), self.home) {
            (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => h.join(rest.trim_start_matches('/')),
            _ => PathBuf::from(pattern),
        };
        let candidates = if pattern.is_absolute() {
            vec![pattern]
        } else {
            let own = self.files[from].parent().map(|p| p.join(&pattern));
            std::iter::once(self.base.join(&pattern)).chain(own).collect()
        };
        for candidate in candidates {
            let found = glob(&candidate);
            if !found.is_empty() {
                return found;
            }
        }
        Vec::new()
    }

    fn finish(self) -> SshConfig {
        let hosts = self.aliases.iter().map(|(alias, file)| self.host(alias.clone(), &self.files[*file])).collect();
        SshConfig { hosts, files: self.files, match_blocks: self.match_blocks, unreadable: self.unreadable }
    }

    fn host(&self, alias: String, file: &Path) -> SshHost {
        let mut host = SshHost { alias: alias.clone(), file: file.to_path_buf(), ..SshHost::default() };
        let mut done: HashSet<&str> = HashSet::new();
        let mut hostname = None;
        for line in &self.lines {
            let (applies, named) = match &line.scope {
                Scope::All => (true, false),
                Scope::Match => (false, false),
                Scope::Host(patterns) => {
                    (matches(patterns, &alias), patterns.iter().any(|p| p.eq_ignore_ascii_case(&alias)))
                }
            };
            if !applies || line.args.is_empty() || done.contains(line.keyword.as_str()) {
                continue;
            }
            let value = &line.args[0];
            match line.keyword.as_str() {
                "hostname" => hostname = Some(value.clone()),
                "user" => host.user = Some(value.clone()),
                "port" => host.port = value.parse().ok().filter(|p| *p > 0),
                // A key from a block for every host is left out (see `identity_file`), but it
                // is still the first value: a later block's key would not be the one ssh uses.
                "identityfile" => {
                    if named && !value.eq_ignore_ascii_case("none") {
                        host.identity_file = Some(value.clone());
                    }
                }
                "proxyjump" => {
                    if !value.eq_ignore_ascii_case("none") {
                        host.jump = value.split(',').filter_map(hop).collect();
                    }
                }
                "proxycommand" => host.proxy_command = !value.eq_ignore_ascii_case("none"),
                _ => continue,
            }
            done.insert(line.keyword.as_str());
            // ssh takes whichever of the two comes first and ignores the other.
            if matches!(line.keyword.as_str(), "proxyjump" | "proxycommand") {
                done.insert("proxyjump");
                done.insert("proxycommand");
            }
        }
        host.hostname = match hostname {
            Some(h) => h.replace("%h", &alias).replace("%%", "%"),
            None => alias,
        };
        host
    }
}

/// The keyword, lower-cased, and the arguments of one line; None for a blank line or a
/// comment.
fn split_line(raw: &str) -> Option<(String, Vec<String>)> {
    let line = raw.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
    let keyword = line[..end].to_lowercase();
    let mut rest = line[end..].trim_start();
    if let Some(r) = rest.strip_prefix('=') {
        rest = r.trim_start();
    }
    Some((keyword, words(rest)))
}

/// Arguments split at spaces, a double-quoted one kept whole; a `#` outside quotes starts a
/// comment.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '#' {
            break;
        }
        let mut word = String::new();
        if c == '"' {
            chars.next();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                word.push(c);
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                word.push(c);
                chars.next();
            }
        }
        out.push(word);
    }
    out
}

fn is_concrete(pattern: &str) -> bool {
    !pattern.is_empty() && !pattern.contains(['*', '?', '!'])
}

/// Whether a `Host` line's patterns take `name`: one plain pattern matches, and no negated one.
fn matches(patterns: &[String], name: &str) -> bool {
    let mut hit = false;
    for p in patterns {
        if let Some(negated) = p.strip_prefix('!') {
            if wildcard(negated, name) {
                return false;
            }
        } else if wildcard(p, name) {
            hit = true;
        }
    }
    hit
}

/// `*` and `?` as ssh matches host names: without regard to case.
fn wildcard(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn hop(text: &str) -> Option<Hop> {
    let text = text.trim();
    let text = text.strip_prefix("ssh://").unwrap_or(text);
    let (user, rest) = match text.rsplit_once('@') {
        Some((u, r)) => (Some(u.to_owned()), r),
        None => (None, text),
    };
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        // [v6]:port
        let (h, after) = inner.split_once(']')?;
        (h.to_owned(), after.strip_prefix(':').and_then(|p| p.parse().ok()))
    } else {
        match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h.to_owned(), p.parse().ok()),
            _ => (rest.to_owned(), None),
        }
    };
    (!host.is_empty()).then_some(Hop { user, host, port })
}

/// The files a path with `*` and `?` in its last part names, sorted; the path itself when it
/// has none and exists. Wildcards in a folder's name are not followed (ssh's own files put
/// them only in the file name: `ssh_config.d/*`, `config.d/*.conf`).
fn glob(path: &Path) -> Vec<PathBuf> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return Vec::new() };
    if !name.contains(['*', '?']) {
        return if path.exists() { vec![path.to_path_buf()] } else { Vec::new() };
    }
    let Some(dir) = path.parent() else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            // As the shell's glob: a wildcard does not match a leading dot.
            !(n.starts_with('.') && !name.starts_with('.')) && wildcard_exact(name, &n)
        })
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    found.sort();
    found
}

/// `*` and `?` in a file name, which compares with case, unlike a host name.
fn wildcard_exact(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    go(&pattern.chars().collect::<Vec<_>>(), &name.chars().collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_split_with_spaces_equals_and_quotes() {
        assert_eq!(split_line("  HostName = db.example # where"), Some(("hostname".into(), vec!["db.example".into()])));
        assert_eq!(
            split_line("IdentityFile \"~/My Keys/id\""),
            Some(("identityfile".into(), vec!["~/My Keys/id".into()]))
        );
        assert_eq!(split_line("Port=2222"), Some(("port".into(), vec!["2222".into()])));
        assert_eq!(split_line("# comment"), None);
        assert_eq!(split_line("   "), None);
    }

    #[test]
    fn patterns_match_as_ssh_matches_them() {
        assert!(wildcard("*.example", "db.EXAMPLE"));
        assert!(wildcard("web-??", "web-01"));
        assert!(!wildcard("web-??", "web-1"));
        assert!(matches(&["*.example".into(), "!secret.example".into()], "db.example"));
        assert!(!matches(&["*.example".into(), "!secret.example".into()], "secret.example"));
        assert!(!matches(&["!secret.example".into()], "db.example"), "a negation alone matches nothing");
    }

    #[test]
    fn jump_hosts_read_every_form() {
        let h =
            |u: Option<&str>, host: &str, p: Option<u16>| Hop { user: u.map(Into::into), host: host.into(), port: p };
        assert_eq!(hop("bastion"), Some(h(None, "bastion", None)));
        assert_eq!(hop("ops@bastion:2222"), Some(h(Some("ops"), "bastion", Some(2222))));
        assert_eq!(hop("ssh://ops@[2001:db8::1]:22"), Some(h(Some("ops"), "2001:db8::1", Some(22))));
        assert_eq!(hop("2001:db8::1"), Some(h(None, "2001:db8::1", None)));
    }
}
