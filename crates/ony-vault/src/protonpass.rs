// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Proton Pass, through its command line tool `pass-cli`, signed in once by the person
//! (`pass-cli login`, in a browser). Proton Pass's own sign-in (SRP, a CAPTCHA at times, and
//! security keys) is not something another program can do directly, so Ony asks the tool, as
//! it asks `op` for 1Password, and keeps nothing of Proton's.
//!
//! A connection names its item in `UserViaAPI` as `pass://<share id>/<item id>`, the form
//! pass-cli itself takes; the item's title is noted beside it for people only.
//!
//! Listing reads only the items' titles and ids, never their contents; a connection reads its
//! one item when it opens.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use crate::cli::Ran;
use crate::entries::Entry;
use crate::Secret;

/// The scheme of a Proton Pass reference, pass-cli's own.
pub const SCHEME: &str = "pass://";

/// How long one pass-cli command may take: it talks to Proton's servers.
pub const WAIT: Duration = Duration::from_secs(60);

/// An item, by the ids pass-cli gives it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemRef {
    pub share_id: String,
    pub item_id: String,
}

impl ItemRef {
    /// `pass://<share id>/<item id>`. Proton's ids are URL-safe base64; anything else (a vault
    /// or item name, a field) is refused, so a reference always names one item.
    pub fn parse(text: &str) -> Option<ItemRef> {
        let rest = text.trim().strip_prefix(SCHEME)?;
        let (share_id, item_id) = rest.split_once('/')?;
        let id =
            |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '='));
        (id(share_id) && id(item_id)).then(|| ItemRef { share_id: share_id.to_owned(), item_id: item_id.to_owned() })
    }

    /// The text of an entry's id: what [`parse`](Self::parse) reads.
    pub fn text(&self) -> String {
        format!("{SCHEME}{}/{}", self.share_id, self.item_id)
    }
}

impl std::fmt::Display for ItemRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

/// Why Proton Pass did not answer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the Proton Pass command line tool, pass-cli, is not installed")]
    NotInstalled,
    #[error("pass-cli is not signed in to Proton Pass")]
    NotLoggedIn,
    #[error("the pass-cli session is locked")]
    Locked,
    #[error("Proton Pass did not answer in time")]
    TimedOut,
    #[error("Proton Pass has no such item")]
    NotFound,
    #[error("the item has no password")]
    NoPassword,
    #[error("pass-cli answered something else: {0}")]
    Format(String),
    #[error("stopped")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

impl Error {
    /// Sorts pass-cli's message into the cases above. Its messages are not a documented
    /// contract, so one that matches nothing is passed on as it said it.
    pub fn classify(stderr: &str) -> Error {
        let message = clean(stderr);
        let low = message.to_lowercase();
        let has = |needles: &[&str]| needles.iter().any(|n| low.contains(n));
        if has(&["requires an authenticated client", "there is no session", "not logged in"]) {
            Error::NotLoggedIn
        } else if low.contains("session") && low.contains("locked") && !has(&["not locked", "no lock"]) {
            Error::Locked
        } else if has(&["item not found", "no item found", "could not find", "secret not found", "not found"]) {
            Error::NotFound
        } else {
            Error::Failed(message)
        }
    }
}

/// pass-cli's message without its log lines' colors, times and source places, at a readable
/// length: `2026-12-22T03:16:11Z ERROR pass-cli/src/main.rs:378: text` → `text`.
fn clean(stderr: &str) -> String {
    let mut plain = String::with_capacity(stderr.len());
    let mut chars = stderr.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // An ANSI sequence: ESC [ … letter.
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        plain.push(c);
    }
    let lines: Vec<String> = plain
        .lines()
        .map(|l| {
            let l = l.trim();
            let mut words = l.splitn(4, ' ');
            let (time, level, place) =
                (words.next().unwrap_or(""), words.next().unwrap_or(""), words.next().unwrap_or(""));
            let logged = time.len() >= 20 && time.as_bytes().get(4) == Some(&b'-') && time.ends_with('Z');
            let l = if logged && level.chars().all(|c| c.is_ascii_uppercase()) && place.ends_with(':') {
                words.next().unwrap_or("").trim()
            } else {
                l
            };
            l.strip_prefix("Error: ").unwrap_or(l).to_owned()
        })
        .filter(|l| !l.is_empty())
        .collect();
    // The same complaint logged, then printed as the error, once.
    let mut unique: Vec<String> = Vec::new();
    for l in lines {
        if !unique.iter().any(|u| u == &l || l.starts_with(u.as_str()) || u.starts_with(l.as_str())) {
            unique.push(l);
        }
    }
    unique.join("\n").chars().take(600).collect()
}

// --- Finding and running pass-cli ----------------------------------------------------------------

static INSTEAD: Mutex<Option<PathBuf>> = Mutex::new(None);

/// For tests: run this program instead of looking for pass-cli.
#[doc(hidden)]
pub fn use_program(program: Option<PathBuf>) {
    *INSTEAD.lock().unwrap_or_else(|e| e.into_inner()) = program;
}

/// Where pass-cli is: where Homebrew and Proton's installer put it, then along PATH.
pub fn program() -> Option<PathBuf> {
    if let Some(p) = INSTEAD.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(p);
    }
    let name = if cfg!(windows) { "pass-cli.exe" } else { "pass-cli" };
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut places: Vec<PathBuf> = if cfg!(target_os = "macos") {
        ["/opt/homebrew/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect()
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|root| vec![root.join(r"Microsoft\WinGet\Links"), root.join(r"Programs\ProtonPass")])
            .unwrap_or_default()
    } else {
        ["/usr/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect()
    };
    places.extend(home.map(|h| h.join(".local").join("bin")));
    crate::cli::find(name, &places)
}

/// One pass-cli at a time: it keeps one session, and connections opened together would
/// otherwise each refresh it.
static TURN: Mutex<()> = Mutex::new(());

/// Runs pass-cli with `args` and returns what it printed. Telemetry and colors are off.
fn run(args: &[&str], cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Error> {
    let program = program().ok_or(Error::NotInstalled)?;
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let env = [("PROTON_PASS_DISABLE_TELEMETRY", "1"), ("NO_COLOR", "1")];
    match crate::cli::run(&program, args, &env, WAIT, cancelled) {
        Ran::Exited { success: true, out, .. } => Ok(out),
        Ran::Exited { err, out, .. } => {
            // Some complaints go to the output instead.
            let mut said = String::from_utf8_lossy(&err).to_string();
            if said.trim().is_empty() {
                said = String::from_utf8_lossy(&out).to_string();
            }
            Err(Error::classify(&said))
        }
        Ran::Missing => Err(Error::NotInstalled),
        Ran::Cancelled => Err(Error::Cancelled),
        Ran::TimedOut => Err(Error::TimedOut),
        Ran::Failed(why) => Err(Error::Failed(why)),
    }
}

fn json(out: &[u8], what: &str) -> Result<Value, Error> {
    serde_json::from_slice(out).map_err(|_| Error::Format(what.to_owned()))
}

/// Whether pass-cli is signed in: `Ok` with the account's name or email when it is.
pub fn signed_in(cancelled: &dyn Fn() -> bool) -> Result<String, Error> {
    let info = json(&run(&["info", "--output", "json"], cancelled)?, "info")?;
    let field = |k: &str| {
        info.as_object()
            .and_then(|o| o.iter().find(|(key, _)| key.eq_ignore_ascii_case(k)))
            .and_then(|(_, v)| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    Ok(field("email").or_else(|| field("username")).unwrap_or_default())
}

/// A vault: its name and the share id that names it to pass-cli.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vault {
    pub name: String,
    pub share_id: String,
}

/// The vaults, from `pass-cli vault list --output json`: `{"vaults": [{"name", "share_id", …}]}`.
pub fn vaults_of(out: &[u8]) -> Result<Vec<Vault>, Error> {
    let v = json(out, "the vaults")?;
    let list = v.get("vaults").and_then(|l| l.as_array()).ok_or_else(|| Error::Format("the vaults".into()))?;
    Ok(list
        .iter()
        .filter_map(|x| {
            Some(Vault { name: x.get("name")?.as_str()?.to_owned(), share_id: x.get("share_id")?.as_str()?.to_owned() })
        })
        .collect())
}

/// A vault's login items, from `pass-cli item list --output json`: `{"items": [{"id",
/// "share_id", "title", "folder_id"?, "item_type", "state"}], "folders": [{"folder_id",
/// "folder_name"}]}`. Only titles and ids: the list carries no item's contents.
pub fn items_of(out: &[u8], vault: &Vault) -> Result<Vec<Entry>, Error> {
    let v = json(out, "the items")?;
    let items = v.get("items").and_then(|l| l.as_array()).ok_or_else(|| Error::Format("the items".into()))?;
    let folders: std::collections::HashMap<&str, &str> = v
        .get("folders")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| Some((f.get("folder_id")?.as_str()?, f.get("folder_name")?.as_str()?)))
        .collect();
    let text = |x: &Value, k: &str| x.get(k).and_then(|s| s.as_str()).unwrap_or_default().to_owned();
    Ok(items
        .iter()
        .filter(|x| x.get("item_type").and_then(|t| t.as_str()).is_none_or(|t| t == "login"))
        .filter(|x| x.get("state").and_then(|t| t.as_str()).is_none_or(|t| t.eq_ignore_ascii_case("active")))
        .filter_map(|x| {
            let share_id = x.get("share_id").and_then(|s| s.as_str()).unwrap_or(&vault.share_id);
            let item = ItemRef { share_id: share_id.to_owned(), item_id: x.get("id")?.as_str()?.to_owned() };
            // The reference must read back: an id of another form is left out.
            let item = ItemRef::parse(&item.text())?;
            let mut group = vec![vault.name.clone()];
            group.extend(
                x.get("folder_id").and_then(|f| f.as_str()).and_then(|f| folders.get(f)).map(|n| n.to_string()),
            );
            Some(Entry {
                id: item.text(),
                title: text(x, "title"),
                username: String::new(),
                url: String::new(),
                group,
                tags: Vec::new(),
            })
        })
        .collect())
}

/// Every vault's login items, sorted by title.
pub fn items(cancelled: &dyn Fn() -> bool) -> Result<Vec<Entry>, Error> {
    let vaults = vaults_of(&run(&["vault", "list", "--output", "json"], cancelled)?)?;
    let mut all = Vec::new();
    for vault in &vaults {
        let args = [
            "item",
            "list",
            "--share-id",
            &vault.share_id,
            "--filter-type",
            "login",
            "--filter-state",
            "active",
            "--output",
            "json",
        ];
        all.extend(items_of(&run(&args, cancelled)?, vault)?);
    }
    all.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.id.cmp(&b.id)));
    Ok(all)
}

/// The arguments that print `item` as JSON. Each id is joined to its flag, so a value from the
/// file is never taken for another option.
pub fn view_arguments(item: &ItemRef) -> Vec<String> {
    vec![
        "item".into(),
        "view".into(),
        format!("--share-id={}", item.share_id),
        format!("--item-id={}", item.item_id),
        "--output=json".into(),
    ]
}

/// The item's password and user name (its email when it has no user name).
pub fn login(item: &ItemRef, cancelled: &dyn Fn() -> bool) -> Result<(Secret, String), Error> {
    let args = view_arguments(item);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = Secret::new(String::from_utf8(run(&args, cancelled)?).map_err(|_| Error::Format("the item".into()))?);
    login_of(&out)
}

/// The login in `pass-cli item view --output json`: `{"item": {"content": {…, "content":
/// <the login, with "username", "email", "password", "urls">}}}`. The login is found as the
/// object that has a `password` key, wherever pass-cli nests it.
pub fn login_of(out: &str) -> Result<(Secret, String), Error> {
    let v: Value = serde_json::from_str(out).map_err(|_| Error::Format("the item".into()))?;
    fn find(v: &Value) -> Option<&serde_json::Map<String, Value>> {
        match v {
            Value::Object(o) if o.get("password").is_some_and(Value::is_string) => Some(o),
            Value::Object(o) => o.values().find_map(find),
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    let start = v.get("item").unwrap_or(&v);
    let login = find(start).ok_or(Error::NoPassword)?;
    let text = |k: &str| login.get(k).and_then(|s| s.as_str()).unwrap_or_default();
    let password = text("password");
    if password.is_empty() {
        return Err(Error::NoPassword);
    }
    let user = if text("username").is_empty() { text("email") } else { text("username") };
    Ok((Secret::new(password.to_owned()), user.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_names_one_item_by_its_ids() {
        let r = ItemRef::parse("pass://aBc-_1==/Xy9_z").unwrap();
        assert_eq!((r.share_id.as_str(), r.item_id.as_str()), ("aBc-_1==", "Xy9_z"));
        assert_eq!(ItemRef::parse(&r.text()), Some(r));
        for bad in ["pass://a", "pass://a/", "pass:///b", "pass://a/b/password", "pass://My Vault/b", "op://a/b"] {
            assert_eq!(ItemRef::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn messages_are_sorted_and_cleaned() {
        let logged = "\u{1b}[2m2026-12-22T03:16:11.237380Z\u{1b}[0m \u{1b}[31mERROR\u{1b}[0m \u{1b}[2mpass-cli/src/main.rs\u{1b}[0m\u{1b}[2m:\u{1b}[0m\u{1b}[2m378:\u{1b}[0m Command is not logout there is no session\nError: This operation requires an authenticated client\n";
        assert_eq!(Error::classify(logged), Error::NotLoggedIn);
        assert_eq!(Error::classify("Error: Item not found: x"), Error::NotFound);
        assert_eq!(Error::classify("Error: Session is locked. Run pass-cli session unlock"), Error::Locked);
        assert_eq!(Error::classify("Error: Session has no lock"), Error::Failed("Session has no lock".into()));
        assert_eq!(
            Error::classify("2026-12-22T03:16:11Z ERROR pass-cli/src/x.rs:1: boom\nError: boom"),
            Error::Failed("boom".into())
        );
    }

    #[test]
    fn a_login_is_found_wherever_it_is_nested() {
        let json = r#"{"item":{"id":"i","share_id":"s","content":{"title":"web","note":"",
            "content":{"Login":{"email":"me@example.test","username":"","password":"pw","urls":["https://x"]}}}},"attachments":[]}"#;
        let (pw, user) = login_of(json).unwrap();
        assert_eq!((pw.as_str(), user.as_str()), ("pw", "me@example.test"));
        let json = r#"{"item":{"content":{"content":{"username":"admin","email":"e","password":"p"}}}}"#;
        assert_eq!(login_of(json).map(|(p, u)| (p.to_string(), u)), Ok(("p".into(), "admin".into())));
        assert_eq!(login_of(r#"{"item":{"content":{"content":{"Note":{}}}}}"#), Err(Error::NoPassword));
        assert_eq!(login_of(r#"{"item":{"content":{"content":{"password":""}}}}"#), Err(Error::NoPassword));
        assert!(matches!(login_of("nope"), Err(Error::Format(_))));
    }

    #[test]
    fn items_are_listed_with_their_vault_and_folder() {
        let vault = Vault { name: "Personal".into(), share_id: "S1".into() };
        let out = br#"{"items":[
            {"id":"I1","share_id":"S1","title":"web-01","folder_id":"F1","item_type":"login","state":"Active"},
            {"id":"I2","share_id":"S1","title":"old","item_type":"login","state":"Trashed"},
            {"id":"I3","share_id":"S1","title":"a note","item_type":"note","state":"Active"},
            {"id":"I4","title":"db","item_type":"login","state":"Active"}],
            "folders":[{"folder_id":"F1","folder_name":"Servers","parent_id":null}]}"#;
        let items = items_of(out, &vault).unwrap();
        let found: Vec<(&str, &str, Vec<String>)> =
            items.iter().map(|e| (e.id.as_str(), e.title.as_str(), e.group.clone())).collect();
        assert_eq!(
            found,
            [
                ("pass://S1/I1", "web-01", vec!["Personal".to_owned(), "Servers".to_owned()]),
                ("pass://S1/I4", "db", vec!["Personal".to_owned()]),
            ]
        );
        assert_eq!(vaults_of(br#"{"vaults":[{"name":"Personal","vault_id":"V","share_id":"S1"}]}"#).unwrap(), [vault]);
    }
}
