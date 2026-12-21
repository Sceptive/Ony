// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! 1Password, through its command line tool `op` and the 1Password app's sign-in: a connection
//! names an item as mRemoteNG does, `op://<vault>/<item>[?account=<account>]` in `UserViaAPI`
//! ([`ItemRef`]), and `op` reads it when the connection opens. The 1Password app asks the
//! person to allow it (Touch ID, or its own password); Ony keeps nothing of 1Password's.
//!
//! `op` needs Settings › Developer › "Integrate with 1Password CLI" in the 1Password app.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::entries::Entry;
use crate::Secret;

/// The scheme of a 1Password reference.
pub const SCHEME: &str = "op://";

/// How long `op` may take: it waits for the person to answer the 1Password app, and gives up
/// by itself after about two minutes.
pub const WAIT: Duration = Duration::from_secs(150);

/// An item, as `UserViaAPI` names it. `vault` and `item` are names or 1Password's ids; `op`
/// takes either. `account` is empty unless the reference names one, which only matters with
/// several accounts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRef {
    pub vault: String,
    pub item: String,
    pub account: String,
}

impl ItemRef {
    /// Reads a reference as mRemoteNG writes it, and decodes it as mRemoteNG does (percent
    /// escapes, `+` for a space), so both look for the same item. Everything after the vault is
    /// the item: an item may have a slash in its name.
    pub fn parse(text: &str) -> Option<ItemRef> {
        let text = text.trim();
        if text.len() < SCHEME.len() || !text[..SCHEME.len()].eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        let rest = &text[SCHEME.len()..];
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (vault, item) = path.split_once('/')?;
        let (vault, item) = (decode(vault)?, decode(item)?);
        let mut account = String::new();
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k.eq_ignore_ascii_case("account") {
                account = decode(v)?;
            }
        }
        let bad = |s: &str| s.chars().any(char::is_control);
        // A lone dash would have op read the item's name from its standard input.
        if vault.trim().is_empty()
            || item.trim().is_empty()
            || item == "-"
            || bad(&vault)
            || bad(&item)
            || bad(&account)
        {
            return None;
        }
        Some(ItemRef { vault, item, account })
    }
}

impl std::fmt::Display for ItemRef {
    /// As `UserViaAPI` holds it; what would read back as something else is escaped.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{SCHEME}{}/{}", encode(&self.vault, true), encode(&self.item, false))?;
        if !self.account.is_empty() {
            write!(f, "?account={}", encode(&self.account, true))?;
        }
        Ok(())
    }
}

fn encode(text: &str, slash: bool) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '%' | '+' | '?' | '#' | '&' | '=' => out.push_str(&format!("%{:02X}", c as u32)),
            '/' if slash => out.push_str("%2F"),
            c => out.push(c),
        }
    }
    out
}

fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = text.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Why 1Password did not answer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the 1Password command line tool, op, is not installed")]
    NotInstalled,
    #[error("op cannot reach the 1Password app: {0}")]
    NotIntegrated(String),
    #[error("the request was declined in 1Password")]
    Declined,
    #[error("1Password did not answer in time")]
    TimedOut,
    #[error("1Password has no such item: {0}")]
    NotFound(String),
    #[error("several 1Password items match: {0}")]
    Ambiguous(String),
    #[error("the item has no password")]
    NoPassword,
    #[error("stopped")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

impl Error {
    /// Sorts op's message into the cases above. op's messages are not a documented contract,
    /// so one that matches nothing is passed on as op said it.
    pub fn classify(stderr: &str) -> Error {
        let message = clean(stderr);
        let low = message.to_lowercase();
        let has = |needles: &[&str]| needles.iter().any(|n| low.contains(n));
        if has(&["prompt dismissed", "authorization denied", "user denied", "was cancelled", "was canceled"]) {
            Error::Declined
        } else if has(&["authorization timeout", "timed out", "timeout waiting"]) {
            Error::TimedOut
        } else if has(&[
            "no accounts configured",
            "connecting to desktop app",
            "not currently signed in",
            "desktop app integration",
            "cannot connect to 1password app",
            "account is not signed in",
        ]) {
            Error::NotIntegrated(message)
        } else if has(&["more than one item matches"]) {
            Error::Ambiguous(message)
        } else if has(&[
            "isn't an item",
            "isn't a vault",
            "isn\u{2019}t an item",
            "isn\u{2019}t a vault",
            "no item found",
            "found no accounts",
            "no account found",
            "item not found",
        ]) {
            Error::NotFound(message)
        } else {
            Error::Failed(message)
        }
    }
}

/// op's message without its `[ERROR] 2026/11/24 19:00:00 ` prefixes, at a readable length.
fn clean(stderr: &str) -> String {
    let lines: Vec<String> = stderr
        .lines()
        .map(|l| {
            let l = l.trim();
            match l.strip_prefix('[').and_then(|r| r.split_once(']')) {
                // `[ERROR] date time message`
                Some((level, rest)) if level.chars().all(|c| c.is_ascii_uppercase()) => {
                    let mut words = rest.trim_start().splitn(3, ' ');
                    let (date, time) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
                    let dated = date.len() == 10 && date.as_bytes()[4] == b'/' && time.len() == 8;
                    if dated {
                        words.next().unwrap_or("").trim().to_owned()
                    } else {
                        rest.trim().to_owned()
                    }
                }
                _ => l.to_owned(),
            }
        })
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n").chars().take(600).collect()
}

// --- Finding and running op ----------------------------------------------------------------------

static INSTEAD: Mutex<Option<PathBuf>> = Mutex::new(None);

/// For tests: run this program instead of looking for op.
#[doc(hidden)]
pub fn use_program(program: Option<PathBuf>) {
    *INSTEAD.lock().unwrap_or_else(|e| e.into_inner()) = program;
}

/// Where op is: where Homebrew and 1Password's installers put it, then along PATH, which an app
/// started from the macOS Finder has short.
pub fn program() -> Option<PathBuf> {
    if let Some(p) = INSTEAD.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(p);
    }
    let name = if cfg!(windows) { "op.exe" } else { "op" };
    let mut places: Vec<PathBuf> = if cfg!(target_os = "macos") {
        ["/opt/homebrew/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect()
    } else if cfg!(windows) {
        ["LOCALAPPDATA", "ProgramFiles"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .flat_map(|root| [root.join(r"Microsoft\WinGet\Links"), root.join("1Password CLI")])
            .collect()
    } else {
        ["/usr/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect()
    };
    places.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    places.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// One op at a time: connections opened together would otherwise put up a prompt each.
static TURN: Mutex<()> = Mutex::new(());

/// Runs op with `args` and returns what it printed. Its standard input is empty: op reads an
/// item's name from it when there is one. `cancelled` stops it.
fn run(args: &[String], cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Error> {
    let program = program().ok_or(Error::NotInstalled)?;
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let mut command = Command::new(&program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::NotInstalled,
        _ => Error::Failed(e.to_string()),
    })?;
    // Both pipes drained as op goes: reading one to the end first hangs a tool that fills the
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
        if let Some(status) = child.try_wait().map_err(|e| Error::Failed(e.to_string()))? {
            break status;
        }
        if cancelled() || started.elapsed() > WAIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled() { Error::Cancelled } else { Error::TimedOut });
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() {
        Ok(out)
    } else {
        Err(Error::classify(&String::from_utf8_lossy(&err)))
    }
}

/// The options every command takes. op's cache is off, so a password changed in 1Password is
/// the one the next connection uses. Values come from a file anyone may have written, so each
/// is joined to its flag and can never be taken for another option.
fn options(account: &str) -> Vec<String> {
    let mut args = vec!["--format=json".to_owned(), "--cache=false".to_owned(), "--no-color".to_owned()];
    if !account.is_empty() {
        args.push(format!("--account={account}"));
    }
    args
}

/// The arguments that read `item`: the item last, after `--`.
pub fn get_arguments(item: &ItemRef) -> Vec<String> {
    let mut args = vec!["item".to_owned(), "get".to_owned()];
    args.extend(options(&item.account));
    args.push(format!("--vault={}", item.vault));
    args.push("--".to_owned());
    args.push(item.item.clone());
    args
}

/// An item's password and user name.
pub fn login(item: &ItemRef, cancelled: &dyn Fn() -> bool) -> Result<(Secret, String), Error> {
    let out = Secret::new(
        String::from_utf8(run(&get_arguments(item), cancelled)?).map_err(|e| Error::Failed(e.to_string()))?,
    );
    login_of(&out)
}

/// The password and user name in `op item get`'s answer, by mRemoteNG's rules: a field by its
/// purpose, which Login items have, then by id, then by label. The password of a Server item
/// has no purpose: its field is found by id or label.
pub fn login_of(json: &str) -> Result<(Secret, String), Error> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|_| Error::Failed("op answered something else".into()))?;
    let fields = v.get("fields").and_then(|f| f.as_array()).cloned().unwrap_or_default();
    let find = |purpose: &str, names: &[&str]| -> Option<String> {
        let value = |f: &serde_json::Value| f.get("value").and_then(|x| x.as_str()).map(str::to_owned);
        let text = |f: &&serde_json::Value| {
            matches!(f.get("type").and_then(|t| t.as_str()), Some("STRING" | "CONCEALED") | None)
        };
        let named = |f: &&serde_json::Value, key: &str| {
            f.get(key).and_then(|x| x.as_str()).is_some_and(|s| names.iter().any(|n| s.eq_ignore_ascii_case(n)))
        };
        fields
            .iter()
            .find(|f| f.get("purpose").and_then(|p| p.as_str()) == Some(purpose))
            .or_else(|| fields.iter().filter(text).find(|f| named(f, "id")))
            .or_else(|| fields.iter().filter(text).find(|f| named(f, "label")))
            .and_then(value)
    };
    let password = find("PASSWORD", &["password"]).ok_or(Error::NoPassword)?;
    let username = find("USERNAME", &["username", "user name", "user"]).unwrap_or_default();
    Ok((Secret::new(password), username))
}

/// A 1Password account op knows. The default is op's own choice of account, as with a
/// service account (`OP_SERVICE_ACCOUNT_TOKEN`), which `op account list` does not list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    /// What `--account` takes: the account's id.
    pub id: String,
    /// Its sign-in address, such as my.1password.com, and the person's email there.
    pub url: String,
    pub email: String,
}

/// The accounts op knows, from the 1Password app; op's own choice alone when it lists none.
pub fn accounts(cancelled: &dyn Fn() -> bool) -> Result<Vec<Account>, Error> {
    let mut args = vec!["account".to_owned(), "list".to_owned()];
    args.extend(options(""));
    let out = run(&args, cancelled)?;
    let accounts = accounts_of(&String::from_utf8_lossy(&out))?;
    Ok(if accounts.is_empty() { vec![Account::default()] } else { accounts })
}

pub fn accounts_of(json: &str) -> Result<Vec<Account>, Error> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|_| Error::Failed("op answered something else".into()))?;
    let s = |a: &serde_json::Value, k: &str| a.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|a| Account { id: s(a, "account_uuid"), url: s(a, "url"), email: s(a, "email") })
        .filter(|a| !a.id.is_empty())
        .collect())
}

/// The items of `account` ("" for op's default), without secrets: `op item list` gives none.
/// Each entry's id is its reference, by 1Password's ids, so renaming the item or its vault
/// keeps it; `account` goes into it when there are several (`named`).
pub fn items(account: &Account, named: bool, cancelled: &dyn Fn() -> bool) -> Result<Vec<Entry>, Error> {
    let mut args = vec!["item".to_owned(), "list".to_owned()];
    args.extend(options(&account.id));
    let out = run(&args, cancelled)?;
    items_of(&String::from_utf8_lossy(&out), if named { Some(account) } else { None })
}

pub fn items_of(json: &str, account: Option<&Account>) -> Result<Vec<Entry>, Error> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|_| Error::Failed("op answered something else".into()))?;
    let s = |a: &serde_json::Value, k: &str| a.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
    let mut out: Vec<Entry> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let vault = i.get("vault")?;
            let reference = ItemRef {
                vault: s(vault, "id"),
                item: s(i, "id"),
                account: account.map(|a| a.id.clone()).unwrap_or_default(),
            };
            if reference.vault.is_empty() || reference.item.is_empty() {
                return None;
            }
            let urls = i.get("urls").and_then(|u| u.as_array()).cloned().unwrap_or_default();
            let url = urls
                .iter()
                .find(|u| u.get("primary").and_then(|p| p.as_bool()) == Some(true))
                .or(urls.first())
                .map(|u| s(u, "href"))
                .unwrap_or_default();
            // op fills the line under the title with a lone dash when there is nothing to say.
            let username = s(i, "additional_information");
            let mut group: Vec<String> = account.map(|a| a.url.clone()).into_iter().filter(|u| !u.is_empty()).collect();
            group.push(s(vault, "name"));
            Some(Entry {
                id: reference.to_string(),
                title: s(i, "title"),
                username: if username == "-" { String::new() } else { username },
                url,
                group,
                tags: i
                    .get("tags")
                    .and_then(|t| t.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t.as_str().map(str::to_owned))
                    .collect(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.id.cmp(&b.id)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_read_as_mremoteng_reads_them() {
        let r = ItemRef::parse("op://Private/web+01%2Fprod?account=my.1password.com").unwrap();
        assert_eq!(
            r,
            ItemRef { vault: "Private".into(), item: "web 01/prod".into(), account: "my.1password.com".into() }
        );
        // Everything after the vault is the item.
        assert_eq!(ItemRef::parse("OP://Team Vault/a/b").unwrap().item, "a/b");
        for bad in [
            "",
            "op://",
            "op://vault",
            "op://vault/",
            "op:///item",
            "op://v/-",
            "op://v/%zz",
            "ssh://v/i",
            "op://v/a\nb",
        ] {
            assert_eq!(ItemRef::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn references_are_written_so_they_read_back() {
        for r in [
            ItemRef { vault: "a/b+c".into(), item: "x?y#z%".into(), account: String::new() },
            ItemRef { vault: "kqx3".into(), item: "Web 01/prod & co".into(), account: "ABC=1".into() },
        ] {
            assert_eq!(ItemRef::parse(&r.to_string()), Some(r.clone()), "{r}");
        }
        let plain = ItemRef { vault: "Private".into(), item: "web 01".into(), account: String::new() };
        assert_eq!(plain.to_string(), "op://Private/web 01");
    }

    #[test]
    fn the_item_cannot_be_taken_for_an_option() {
        let r = ItemRef { vault: "--reveal".into(), item: "--help".into(), account: "x --y".into() };
        let args = get_arguments(&r);
        assert_eq!(&args[args.len() - 2..], ["--", "--help"]);
        assert!(args.contains(&"--vault=--reveal".to_owned()) && args.contains(&"--account=x --y".to_owned()));
        assert!(args.contains(&"--cache=false".to_owned()));
    }

    #[test]
    fn fields_are_found_by_purpose_then_id_then_label() {
        let login = r#"{"fields":[{"id":"notesPlain","type":"STRING","purpose":"NOTES","value":"n"},
            {"id":"u","type":"STRING","purpose":"USERNAME","label":"username","value":"ops"},
            {"id":"p","type":"CONCEALED","purpose":"PASSWORD","label":"password","value":"s3cret"}]}"#;
        let (pw, user) = login_of(login).unwrap();
        assert_eq!((pw.as_str(), user.as_str()), ("s3cret", "ops"));
        // A Server item: no purposes, a concealed password found by its id.
        let server = r#"{"fields":[{"id":"url","type":"STRING","label":"URL","value":"h"},
            {"id":"username","type":"STRING","label":"username","value":"root"},
            {"id":"password","type":"CONCEALED","label":"password","value":"pw"}]}"#;
        let (pw, user) = login_of(server).unwrap();
        assert_eq!((pw.as_str(), user.as_str()), ("pw", "root"));
        // By label only.
        let labelled = r#"{"fields":[{"id":"x1","type":"CONCEALED","label":"Password","value":"lab"}]}"#;
        assert_eq!(login_of(labelled).unwrap().0.as_str(), "lab");
        assert_eq!(
            login_of(r#"{"fields":[{"id":"x","type":"STRING","label":"note","value":"v"}]}"#).err(),
            Some(Error::NoPassword)
        );
    }

    #[test]
    fn items_list_without_secrets_and_by_id() {
        let json = r#"[
          {"id":"itm2","title":"web-01","vault":{"id":"vlt1","name":"Servers"},"category":"SERVER",
           "additional_information":"ops","urls":[{"href":"ssh://other"},{"primary":true,"href":"ssh://web-01.example.test"}],"tags":["prod"]},
          {"id":"itm1","title":"Box","vault":{"id":"vlt1","name":"Servers"},"additional_information":"-"},
          {"id":"bad","title":"no vault"}
        ]"#;
        let items = items_of(json, None).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].title.as_str(), items[0].username.as_str(), items[0].id.as_str()),
            ("Box", "", "op://vlt1/itm1")
        );
        assert_eq!(items[1].url, "ssh://web-01.example.test");
        assert_eq!(
            (items[1].group.clone(), items[1].tags.clone()),
            (vec!["Servers".to_owned()], vec!["prod".to_owned()])
        );
        let acct = Account { id: "ACC1".into(), url: "team.1password.com".into(), email: "a@b".into() };
        let named = items_of(json, Some(&acct)).unwrap();
        assert_eq!(named[0].id, "op://vlt1/itm1?account=ACC1");
        assert_eq!(named[0].group, ["team.1password.com", "Servers"]);
    }

    #[test]
    fn accounts_are_read() {
        let json = r#"[{"url":"my.1password.com","email":"a@example.test","user_uuid":"U1","account_uuid":"A1"}]"#;
        assert_eq!(
            accounts_of(json).unwrap(),
            [Account { id: "A1".into(), url: "my.1password.com".into(), email: "a@example.test".into() }]
        );
    }

    #[test]
    fn ops_messages_are_sorted() {
        let e = |m: &str| Error::classify(m);
        assert_eq!(e("[ERROR] 2026/11/24 19:00:00 authorization prompt dismissed, please try again"), Error::Declined);
        assert_eq!(e("[ERROR] 2026/11/24 19:00:00 authorization timeout"), Error::TimedOut);
        assert!(
            matches!(e("[ERROR] 2026/11/24 19:00:00 error initializing client: connecting to desktop app: ..."), Error::NotIntegrated(m) if m.starts_with("error initializing client"))
        );
        assert!(matches!(e("\"web\" isn't an item in the \"Private\" vault."), Error::NotFound(_)));
        assert!(matches!(e("More than one item matches \"web\"."), Error::Ambiguous(_)));
        assert_eq!(e("[ERROR] 2026/11/24 19:00:00 something new"), Error::Failed("something new".into()));
    }
}
