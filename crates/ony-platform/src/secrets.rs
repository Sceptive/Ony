// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Secrets in the system's secret store (Keychain, Credential Manager or Secret Service):
//! master passwords, one per connection file, and the passphrases of ssh keys the person
//! asked Ony to remember, one per key file. Under `ONY_TEST_PROFILE` a file in the profile
//! stands in for it, so tests neither prompt nor leave entries behind.
//!
//! Using the store is a choice ([`set_enabled`]), off unless the person turns it on on
//! macOS, where the Keychain asks about every build that is signed differently. Off,
//! nothing is read from it or written to it: Ony asks for a file's master password each time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the store is used when nothing says otherwise.
pub const DEFAULT_ENABLED: bool = !cfg!(target_os = "macos");

static ENABLED: AtomicBool = AtomicBool::new(DEFAULT_ENABLED);

/// Uses the store, or leaves it alone. Set at launch from the preferences.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

const SERVICE: &str = "Ony.masterPassword";
const PASSPHRASES: &str = "Ony.sshPassphrase";

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the system's secret store refused: {0}")]
    Store(String),
    /// The item exists but this build of Ony may not use it. On macOS the keychain ties an
    /// item to the signature of the program that stored it; a build signed differently (every
    /// unsigned or ad-hoc-signed build is) is refused, or has to be allowed when macOS asks.
    #[error(
        "macOS did not let this build of Ony use the keychain item \"{service}\" for {account}. \
         An earlier build of Ony stored it and this one is signed differently. Choose Always \
         Allow when macOS asks, or delete that item in Keychain Access so Ony can store it \
         again. Builds signed with the same certificate (ONY_SIGN_IDENTITY) keep access."
    )]
    Denied { service: String, account: String },
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The person chose not to keep secrets in the store.
    #[error("Ony is set not to keep passwords in the system's secret store")]
    Off,
}

/// The key a file's password is kept under: its absolute path.
fn account(file: &Path) -> String {
    std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf()).to_string_lossy().into_owned()
}

/// Held while the test store is read or rewritten. Tests run on several threads and each
/// rewrite reads the whole file first, so without it two saves at once lost one of them,
/// and a read could find the file half written.
static TEST_STORE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_test_store() -> std::sync::MutexGuard<'static, ()> {
    TEST_STORE.lock().unwrap_or_else(|e| e.into_inner())
}

fn test_store() -> Option<PathBuf> {
    std::env::var_os("ONY_TEST_PROFILE").filter(|v| !v.is_empty()).map(|p| PathBuf::from(p).join("test-secrets"))
}

/// The stored master password of `file`, if there is one.
pub fn master_password(file: &Path) -> Result<Option<String>, SecretError> {
    get(SERVICE, &account(file))
}

/// Keeps `password` as the master password of `file`, replacing any kept before.
pub fn set_master_password(file: &Path, password: &str) -> Result<(), SecretError> {
    set(SERVICE, &account(file), password)
}

/// The remembered passphrase of an ssh key file.
pub fn key_passphrase(key: &Path) -> Result<Option<String>, SecretError> {
    get(PASSPHRASES, &account(key))
}

/// Remembers the passphrase of an ssh key file.
pub fn set_key_passphrase(key: &Path, passphrase: &str) -> Result<(), SecretError> {
    set(PASSPHRASES, &account(key), passphrase)
}

/// Forgets the passphrase of an ssh key file, when it turned out wrong.
pub fn forget_key_passphrase(key: &Path) -> Result<(), SecretError> {
    if !enabled() {
        return Ok(());
    }
    let account = account(key);
    if let Some(store) = test_store() {
        let account = format!("{PASSPHRASES}:{account}");
        return rewrite_test_store(&store, &account, None);
    }
    let entry = keyring::Entry::new(PASSPHRASES, &account).map_err(|e| SecretError::Store(e.to_string()))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(store_error(PASSPHRASES, &account, e)),
    }
}

/// The store's error, with the macOS refusals said in words a person can act on: macOS
/// reports a refused read as "User canceled the operation" (or that no user interaction
/// was allowed) and a refused update as "already exists", since the item it may not see is
/// still there.
fn store_error(service: &str, account: &str, e: keyring::Error) -> SecretError {
    let text = e.to_string();
    let lower = text.to_lowercase();
    let denied =
        ["already exists", "user canceled", "user cancelled", "interaction is not allowed", "interaction not allowed"];
    if cfg!(target_os = "macos") && denied.iter().any(|d| lower.contains(d)) {
        SecretError::Denied { service: service.to_owned(), account: account.to_owned() }
    } else {
        SecretError::Store(text)
    }
}

/// In the test store, master passwords keep the plain file path as their account, as
/// before; other services prefix theirs.
fn test_account(service: &str, account: &str) -> String {
    if service == SERVICE {
        account.to_owned()
    } else {
        format!("{service}:{account}")
    }
}

fn get(service: &str, account: &str) -> Result<Option<String>, SecretError> {
    if !enabled() {
        return Ok(None);
    }
    if let Some(store) = test_store() {
        let account = test_account(service, account);
        let account = account.as_str();
        let _held = lock_test_store();
        let text = match std::fs::read_to_string(store) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        return Ok(text.lines().filter_map(|l| l.split_once('\t')).find(|(a, _)| *a == account).map(|(_, p)| p.into()));
    }
    let entry = keyring::Entry::new(service, account).map_err(|e| SecretError::Store(e.to_string()))?;
    match entry.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(store_error(service, account, e)),
    }
}

fn set(service: &str, account: &str, password: &str) -> Result<(), SecretError> {
    if !enabled() {
        return Err(SecretError::Off);
    }
    if let Some(store) = test_store() {
        return rewrite_test_store(&store, &test_account(service, account), Some(password));
    }
    let entry = keyring::Entry::new(service, account).map_err(|e| SecretError::Store(e.to_string()))?;
    entry.set_password(password).map_err(|e| store_error(service, account, e))
}

/// Replaces or removes one account's line of the test store, written 0600.
fn rewrite_test_store(store: &Path, account: &str, password: Option<&str>) -> Result<(), SecretError> {
    let _held = lock_test_store();
    {
        let old = std::fs::read_to_string(store).unwrap_or_default();
        let mut text: String = old
            .lines()
            .filter(|l| l.split_once('\t').is_none_or(|(a, _)| a != account))
            .map(|l| format!("{l}\n"))
            .collect();
        if let Some(password) = password {
            text.push_str(&format!("{account}\t{password}\n"));
        }
        if let Some(dir) = store.parent() {
            crate::paths::create_private_dir(dir)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        // Written beside it and moved over it, so the store is never seen half written.
        let fresh = store.with_extension("new");
        std::io::Write::write_all(&mut options.open(&fresh)?, text.as_bytes())?;
        std::fs::rename(&fresh, store)?;
    }
    Ok(())
}
