// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! An open connection file and the rules for saving it. This is the only way the app writes
//! a file, and it never writes one under mRemoteNG's built-in password:
//!
//! - A new file gets a random master password.
//! - A file sealed with the built-in password opens **read-only**. It can be connected from,
//!   not changed, until the person protects it with a new password ([`Document::protect_with_generated`]
//!   or [`Document::protect_with_chosen`]), which re-seals every stored secret.
//! - A file from mRemoteNG 1.75 or older is moved to the current scheme in memory once its
//!   password is known; the file on disk changes only when it is saved.

use crate::crypto::{self, DEFAULT_PASSWORD};
use crate::master_password::{self, PolicyError};
use crate::model::{ConfCons, NodeId};
use crate::parser::{self, ConfConsError, PasswordCheck};
use crate::serializer::{self, SerializeError};

/// Why a document cannot be changed or saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnlyReason {
    /// Sealed with mRemoteNG's built-in password (or with no `Protected` value at all).
    BuiltInPassword,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SaveError {
    #[error("the file is open read-only")]
    ReadOnly(ReadOnlyReason),
    #[error("Ony does not save a file under mRemoteNG's built-in password")]
    BuiltInPassword,
    #[error(transparent)]
    Serialize(#[from] SerializeError),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtectError {
    #[error(transparent)]
    Policy(#[from] PolicyError),
    #[error("the stored passwords could not be encrypted")]
    EncryptionFailed,
}

/// The result of opening a file.
#[derive(Debug)]
pub enum Opened {
    Ready(Document),
    /// The file has a master password of its own and it was not given, or not this one.
    NeedsPassword(PasswordCheck),
}

/// A secret that did not open with the file's password and was emptied when the secrets
/// moved to a new password or scheme.
pub type Unreadable = Vec<(NodeId, &'static str)>;

#[derive(Debug)]
pub struct Document {
    cons: ConfCons,
    master: String,
    read_only: Option<ReadOnlyReason>,
    unreadable: Unreadable,
}

impl Document {
    /// Opens a file's bytes, with its master password if the person has given one.
    pub fn open(data: &[u8], password: Option<&str>) -> Result<Opened, ConfConsError> {
        let cons = match parser::parse(data, password.unwrap_or(DEFAULT_PASSWORD)) {
            Ok(cons) => cons,
            Err(ConfConsError::PasswordRequired(check)) => return Ok(Opened::NeedsPassword(check)),
            Err(e) => return Err(e),
        };
        if cons.protected.is_empty() || cons.accepts_master_password(DEFAULT_PASSWORD) {
            return Ok(Opened::Ready(Document {
                cons,
                master: DEFAULT_PASSWORD.into(),
                read_only: Some(ReadOnlyReason::BuiltInPassword),
                unreadable: Vec::new(),
            }));
        }
        match password {
            Some(p) if cons.accepts_master_password(p) => {
                let mut doc = Document { cons, master: p.to_owned(), read_only: None, unreadable: Vec::new() };
                if doc.cons.uses_legacy_encryption() {
                    doc.unreadable = doc
                        .cons
                        .upgrade_legacy_encryption(p)
                        .ok_or_else(|| ConfConsError::Malformed("the stored passwords could not be moved".into()))?;
                }
                Ok(Opened::Ready(doc))
            }
            _ => Ok(Opened::NeedsPassword(if cons.uses_legacy_encryption() {
                PasswordCheck::LegacySealed { protected: cons.protected.clone() }
            } else {
                PasswordCheck::Sealed { protected: cons.protected.clone(), iterations: cons.kdf_iterations }
            })),
        }
    }

    /// A new, empty file with a random master password, which is returned so it can be
    /// shown to the person once and kept in the system's secret store.
    pub fn new_empty() -> Result<(Document, String), ProtectError> {
        let password = master_password::generate()?;
        let doc = Self::sealed_empty(&password)?;
        Ok((doc, password))
    }

    /// A new, empty file with the master password the person settled on: the random one
    /// offered, or one of their own that passes the rules (no built-in password, at least
    /// [`master_password::MIN_ENTROPY_BITS`] bits).
    pub fn new_empty_with(password: &str) -> Result<Document, ProtectError> {
        master_password::validate_chosen(password)?;
        Self::sealed_empty(password)
    }

    fn sealed_empty(password: &str) -> Result<Document, ProtectError> {
        let protected = crypto::make_protected(password, 1000).ok_or(ProtectError::EncryptionFailed)?;
        let cons = ConfCons::new("AES", "GCM", 1000, false, protected, "2.6");
        Ok(Document { cons, master: password.to_owned(), read_only: None, unreadable: Vec::new() })
    }

    pub fn cons(&self) -> &ConfCons {
        &self.cons
    }

    /// The tree, for changing it. Refused while the file is read-only.
    pub fn cons_mut(&mut self) -> Result<&mut ConfCons, ReadOnlyReason> {
        match self.read_only {
            Some(reason) => Err(reason),
            None => Ok(&mut self.cons),
        }
    }

    pub fn read_only(&self) -> Option<ReadOnlyReason> {
        self.read_only
    }

    /// The master password, for the system's secret store. mRemoteNG's built-in one for a
    /// read-only file.
    pub fn master_password(&self) -> &str {
        &self.master
    }

    /// Secrets that did not open with the file's password when they were moved, and were emptied.
    pub fn unreadable_secrets(&self) -> &Unreadable {
        &self.unreadable
    }

    /// The plain text of a stored secret (a `Password` attribute and the like).
    pub fn decrypt_secret(&self, sealed: &str) -> Option<String> {
        if sealed.is_empty() {
            return Some(String::new());
        }
        if self.cons.uses_legacy_encryption() {
            crypto::legacy_decrypt(sealed, &self.master)
        } else {
            crypto::decrypt(sealed, &self.master, self.cons.kdf_iterations)
        }
    }

    /// A secret sealed under the file's password, to store in an attribute.
    pub fn encrypt_secret(&self, plain: &str) -> Result<String, SaveError> {
        if let Some(reason) = self.read_only {
            return Err(SaveError::ReadOnly(reason));
        }
        crypto::encrypt(plain, &self.master, self.cons.kdf_iterations)
            .ok_or(SaveError::Serialize(SerializeError::EncryptionFailed))
    }

    /// Protects the file with a new random password and makes it editable. Returns the
    /// password, to show once and keep, and the secrets that did not open.
    pub fn protect_with_generated(&mut self) -> Result<(String, Unreadable), ProtectError> {
        let password = master_password::generate()?;
        let unreadable = self.rekey(&password)?;
        Ok((password, unreadable))
    }

    /// Protects the file with a password the person chose, if it passes the rules.
    pub fn protect_with_chosen(&mut self, password: &str) -> Result<Unreadable, ProtectError> {
        master_password::validate_chosen(password)?;
        self.rekey(password)
    }

    fn rekey(&mut self, new: &str) -> Result<Unreadable, ProtectError> {
        let legacy = self.cons.uses_legacy_encryption();
        let iterations = if legacy { 1000 } else { self.cons.kdf_iterations };
        let old = self.master.clone();
        let unreadable = self.cons.move_secrets(&old, new, iterations, legacy).ok_or(ProtectError::EncryptionFailed)?;
        self.master = new.to_owned();
        self.read_only = None;
        self.unreadable.extend(unreadable.iter().copied());
        Ok(unreadable)
    }

    /// The file's new text. Refused while read-only, and for anything that would still open
    /// with the built-in password.
    pub fn save(&self) -> Result<String, SaveError> {
        if let Some(reason) = self.read_only {
            return Err(SaveError::ReadOnly(reason));
        }
        if self.master == DEFAULT_PASSWORD || self.cons.accepts_master_password(DEFAULT_PASSWORD) {
            return Err(SaveError::BuiltInPassword);
        }
        Ok(serializer::serialize(&self.cons, &self.master)?)
    }
}
