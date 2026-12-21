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
//! - Every save is signed (`integrity`, see `crate::keys`); a `.ony` whose signature does not
//!   match opens **read-only** until the person accepts it as it is.

use zeroize::Zeroizing;

use crate::crypto::{self, Scheme, DEFAULT_PASSWORD, PROTECTED_MARKER, SIGNED_MARKER};
use crate::format::Format;
use crate::keys::{self, Kdf, KeySpec, Keys};
use crate::master_password::{self, PolicyError};
use crate::model::{ConfCons, NodeId};
use crate::ony_serializer;
use crate::parser::{ConfConsError, PasswordCheck};
use crate::serializer::SerializeError;

/// Why a document cannot be changed or saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnlyReason {
    /// Sealed with mRemoteNG's built-in password (or with no `Protected` value at all).
    BuiltInPassword,
    /// The file's signature does not match: it was changed by something that did not have the
    /// password. See [`Document::accept_as_is`].
    Tampered,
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
    #[error("the file was changed outside Ony; accept it as it is first")]
    Tampered,
}

/// The result of opening a file.
#[derive(Debug)]
// Made once per file opened and unpacked at once: boxing the document would only add a step.
#[allow(clippy::large_enum_variant)]
pub enum Opened {
    Ready(Document),
    /// The file has a master password of its own and it was not given, or not this one.
    NeedsPassword(PasswordCheck),
}

/// A secret that did not open with the file's password and was emptied when the secrets
/// moved to a new password or scheme.
pub type Unreadable = Vec<(NodeId, &'static str)>;

/// What the file's signature said when it was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integrity {
    /// Signed, and the signature matches.
    Verified,
    /// Not signed: a `confCons.xml`, a `.ony` from before Ony signed its files, or a file
    /// opened read-only under the built-in password. Signed from its next save on.
    Unsigned,
    /// The signature does not match, or a file that says it is signed has none.
    Tampered,
}

#[derive(Debug)]
pub struct Document {
    cons: ConfCons,
    master: Zeroizing<String>,
    /// The keys `master` and the header make: made once, since Argon2id is slow on purpose.
    /// `None` only for a read-only file whose header cannot make any.
    keys: Option<Keys>,
    read_only: Option<ReadOnlyReason>,
    unreadable: Unreadable,
    opened_as: Format,
    integrity: Integrity,
}

impl Document {
    /// Opens a file's bytes, with its master password if the person has given one.
    pub fn open(data: &[u8], password: Option<&str>) -> Result<Opened, ConfConsError> {
        let opened_as = Format::detect(data);
        let cons = match crate::format::read(data, password.unwrap_or(DEFAULT_PASSWORD)) {
            Ok(cons) => cons,
            Err(ConfConsError::PasswordRequired(check)) => return Ok(Opened::NeedsPassword(check)),
            Err(e) => return Err(e),
        };
        if cons.protected.is_empty() || cons.accepts_master_password(DEFAULT_PASSWORD) {
            let keys =
                if cons.uses_legacy_encryption() { None } else { Keys::derive(&cons.key_spec(), DEFAULT_PASSWORD) };
            return Ok(Opened::Ready(Document {
                cons,
                master: Zeroizing::new(DEFAULT_PASSWORD.into()),
                keys,
                read_only: Some(ReadOnlyReason::BuiltInPassword),
                unreadable: Vec::new(),
                opened_as,
                integrity: Integrity::Unsigned,
            }));
        }
        let Some(p) = password else { return Ok(Opened::NeedsPassword(Self::check_for(&cons))) };
        if cons.uses_legacy_encryption() {
            if !cons.accepts_master_password(p) {
                return Ok(Opened::NeedsPassword(Self::check_for(&cons)));
            }
            let mut cons = cons;
            let unreadable = cons
                .upgrade_legacy_encryption(p)
                .ok_or_else(|| ConfConsError::Malformed("the stored passwords could not be moved".into()))?;
            let keys = Keys::derive(&cons.key_spec(), p);
            return Ok(Opened::Ready(Document {
                cons,
                master: Zeroizing::new(p.to_owned()),
                keys,
                read_only: None,
                unreadable,
                opened_as,
                integrity: Integrity::Unsigned,
            }));
        }
        // One derivation for both the check and the document: for Argon2id it is the slow part.
        let Some(keys) = Keys::derive(&cons.key_spec(), p) else {
            return Ok(Opened::NeedsPassword(Self::check_for(&cons)));
        };
        let Some(marker) = keys.open(&cons.protected) else {
            return Ok(Opened::NeedsPassword(Self::check_for(&cons)));
        };
        let integrity = match opened_as {
            Format::Ony => {
                let (covered, signature) = keys::split_signature(data);
                match signature {
                    Some(sig) if keys.verify(covered, sig) => Integrity::Verified,
                    Some(_) => Integrity::Tampered,
                    // Only the password makes the marker, so a stripped line is caught.
                    None if marker == SIGNED_MARKER => Integrity::Tampered,
                    None => Integrity::Unsigned,
                }
            }
            Format::Xml => Integrity::Unsigned,
        };
        let mut doc = Document {
            cons,
            master: Zeroizing::new(p.to_owned()),
            keys: Some(keys),
            read_only: (integrity == Integrity::Tampered).then_some(ReadOnlyReason::Tampered),
            unreadable: Vec::new(),
            opened_as,
            integrity,
        };
        if integrity == Integrity::Unsigned {
            doc.make_signable()
                .map_err(|_| ConfConsError::Malformed("the file could not be prepared for signing".into()))?;
        }
        Ok(Opened::Ready(doc))
    }

    fn check_for(cons: &ConfCons) -> PasswordCheck {
        if cons.uses_legacy_encryption() {
            PasswordCheck::LegacySealed { protected: cons.protected.clone() }
        } else {
            PasswordCheck::Sealed { protected: cons.protected.clone(), spec: cons.key_spec() }
        }
    }

    /// Gives an unsigned file what a signature needs, in memory: a `keySalt` and the marker
    /// that says it is signed. Its stored passwords do not change.
    fn make_signable(&mut self) -> Result<(), ProtectError> {
        if self.keys.as_ref().is_some_and(|k| k.can_sign()) && self.marker().as_deref() == Some(SIGNED_MARKER) {
            return Ok(());
        }
        let mut spec = self.cons.key_spec();
        if spec.key_salt.is_none() {
            // A PBKDF2 file's stored values do not depend on the file key; Argon2id files
            // always have a salt.
            spec.key_salt = Some(KeySpec::new_salt().ok_or(ProtectError::EncryptionFailed)?);
        }
        let keys = Keys::derive(&spec, &self.master).ok_or(ProtectError::EncryptionFailed)?;
        self.cons.protected = keys.seal(SIGNED_MARKER).ok_or(ProtectError::EncryptionFailed)?;
        self.cons.key_salt = spec.key_salt;
        self.keys = Some(keys);
        Ok(())
    }

    fn marker(&self) -> Option<String> {
        self.keys.as_ref()?.open(&self.cons.protected)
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

    /// A new file: AES-GCM, as mRemoteNG; its key from Argon2id; signed.
    fn sealed_empty(password: &str) -> Result<Document, ProtectError> {
        let spec = KeySpec {
            scheme: Scheme::AesGcm,
            kdf: Kdf::DEFAULT,
            iterations: 1000,
            key_salt: Some(KeySpec::new_salt().ok_or(ProtectError::EncryptionFailed)?),
        };
        let keys = Keys::derive(&spec, password).ok_or(ProtectError::EncryptionFailed)?;
        let protected = keys.seal(SIGNED_MARKER).ok_or(ProtectError::EncryptionFailed)?;
        let mut cons =
            ConfCons::new(spec.scheme.engine(), spec.scheme.mode(), spec.iterations, false, protected, "2.6");
        cons.kdf = spec.kdf;
        cons.key_salt = spec.key_salt;
        // A file Ony makes is Ony's own format.
        Ok(Document {
            cons,
            master: Zeroizing::new(password.to_owned()),
            keys: Some(keys),
            read_only: None,
            unreadable: Vec::new(),
            opened_as: Format::Ony,
            integrity: Integrity::Unsigned,
        })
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

    /// What the file's signature said when it was opened.
    pub fn integrity(&self) -> Integrity {
        self.integrity
    }

    /// Takes a file whose signature did not match as it is, after the person has looked at
    /// its connections: it becomes editable and is signed anew on the next save.
    pub fn accept_as_is(&mut self) -> Result<(), ProtectError> {
        if self.read_only != Some(ReadOnlyReason::Tampered) {
            return Ok(());
        }
        self.read_only = None;
        self.integrity = Integrity::Unsigned;
        self.make_signable()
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
            self.keys.as_ref()?.open(sealed)
        }
    }

    /// A secret sealed under the file's password, to store in an attribute.
    pub fn encrypt_secret(&self, plain: &str) -> Result<String, SaveError> {
        if let Some(reason) = self.read_only {
            return Err(SaveError::ReadOnly(reason));
        }
        self.keys.as_ref().and_then(|k| k.seal(plain)).ok_or(SaveError::Serialize(SerializeError::EncryptionFailed))
    }

    /// What the file keeps for a password manager (`passwordManagers`), opened; `None` when it
    /// keeps nothing for it or it does not open.
    pub fn password_manager(&self, name: &str) -> Option<Zeroizing<String>> {
        let sealed = self.cons.password_managers.get(name)?;
        self.decrypt_secret(sealed).filter(|s| !s.is_empty()).map(Zeroizing::new)
    }

    /// Keeps `details` for a password manager, sealed under the file's password, or forgets
    /// what was kept with `None`.
    pub fn set_password_manager(&mut self, name: &str, details: Option<&str>) -> Result<(), SaveError> {
        let sealed = details.map(|d| self.encrypt_secret(d)).transpose()?;
        let cons = self.cons_mut().map_err(SaveError::ReadOnly)?;
        match sealed {
            Some(sealed) => cons.password_managers.insert(name.to_owned(), sealed),
            None => cons.password_managers.remove(name),
        };
        Ok(())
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

    /// The cipher the file's secrets are sealed with. A file of mRemoteNG 1.75 or older counts
    /// as AES-GCM, which is what it moves to on its first change.
    pub fn scheme(&self) -> Scheme {
        if self.cons.uses_legacy_encryption() {
            Scheme::AesGcm
        } else {
            self.cons.scheme()
        }
    }

    /// How the file's keys are made from its master password.
    pub fn kdf(&self) -> Kdf {
        if self.cons.uses_legacy_encryption() {
            Kdf::Pbkdf2Sha1
        } else {
            self.cons.kdf
        }
    }

    /// Seals every stored secret, and the password check, again in `scheme` with keys made by
    /// `kdf`, under the same master password, and makes the file editable. Returns the
    /// secrets that did not open, which are emptied; nothing changes when encrypting fails.
    pub fn change_encryption(&mut self, scheme: Scheme, kdf: Kdf) -> Result<Unreadable, ProtectError> {
        let master = self.master.clone();
        self.rekey_in(&master, scheme, kdf)
    }

    /// Whether the whole file is encrypted (`fullFileEncryption`): the tree, names, hosts and
    /// user names included, not only the stored passwords.
    pub fn whole_file_encrypted(&self) -> bool {
        self.cons.full_file_encryption
    }

    /// [`change_encryption`](Self::change_encryption), and encrypting the whole file or only its
    /// stored passwords from the next save on. Nothing changes when encrypting fails.
    pub fn change_encryption_of(
        &mut self,
        scheme: Scheme,
        kdf: Kdf,
        whole_file: bool,
    ) -> Result<Unreadable, ProtectError> {
        let unreadable = self.change_encryption(scheme, kdf)?;
        self.cons.full_file_encryption = whole_file;
        Ok(unreadable)
    }

    /// [`change_encryption`](Self::change_encryption) keeping the key derivation.
    pub fn change_scheme(&mut self, scheme: Scheme) -> Result<Unreadable, ProtectError> {
        let kdf = self.kdf();
        self.change_encryption(scheme, kdf)
    }

    fn rekey(&mut self, new: &str) -> Result<Unreadable, ProtectError> {
        // A file protected for the first time gets what a new file gets; a new password for a
        // protected file keeps how its keys are made.
        let kdf = if self.read_only == Some(ReadOnlyReason::BuiltInPassword) { Kdf::DEFAULT } else { self.kdf() };
        let scheme = self.scheme();
        self.rekey_in(new, scheme, kdf)
    }

    fn rekey_in(&mut self, new: &str, scheme: Scheme, kdf: Kdf) -> Result<Unreadable, ProtectError> {
        if self.read_only == Some(ReadOnlyReason::Tampered) {
            return Err(ProtectError::Tampered);
        }
        let legacy = self.cons.uses_legacy_encryption();
        let iterations = if legacy { 1000 } else { self.cons.kdf_iterations };
        let spec = KeySpec {
            scheme,
            kdf,
            iterations,
            key_salt: Some(KeySpec::new_salt().ok_or(ProtectError::EncryptionFailed)?),
        };
        let old = self.master.clone();
        let old_keys = self.keys.take();
        let open = |enc: &str| -> Option<String> {
            if legacy {
                // mRemoteNG 1.75 stored a value that is only white space as it was.
                if enc.trim().is_empty() {
                    return Some(enc.to_owned());
                }
                crypto::legacy_decrypt(enc, &old)
            } else {
                old_keys.as_ref()?.open(enc)
            }
        };
        let moved = self.cons.move_secrets(open, new, spec);
        let Some((unreadable, keys)) = moved else {
            self.keys = old_keys;
            return Err(ProtectError::EncryptionFailed);
        };
        if legacy {
            self.cons.conf_version = "2.6".into();
        }
        self.keys = Some(keys);
        self.master = Zeroizing::new(new.to_owned());
        self.read_only = None;
        self.unreadable.extend(unreadable.iter().copied());
        Ok(unreadable)
    }

    /// The format of the file this document is in: what it was read from, until a save puts
    /// it in a `.ony`. Provenance, to tell the person what happened and to work out where a
    /// converted document should be saved. It is never a save target:
    /// [`save`](Self::save) writes `.ony` whatever this says.
    pub fn opened_as(&self) -> Format {
        self.opened_as
    }

    /// Records that the document's text has been written somewhere, which is always as
    /// `.ony`. Without this the document would still call itself an import after being
    /// converted, and whatever asks next would try to convert it a second time.
    pub fn mark_written(&mut self) {
        self.opened_as = Format::Ony;
    }

    /// The file's new text, as `.ony`, signed. Refused while read-only, and for anything that
    /// would still open with the built-in password.
    ///
    /// There is no path from here to `confCons.xml`. Ony reads that format and does not write
    /// it, so an imported file cannot be damaged by a save: not by policy, which can be
    /// forgotten, but because the capability is absent.
    pub fn save(&self) -> Result<String, SaveError> {
        if let Some(reason) = self.read_only {
            return Err(SaveError::ReadOnly(reason));
        }
        if *self.master == DEFAULT_PASSWORD {
            return Err(SaveError::BuiltInPassword);
        }
        let keys = self.keys.as_ref().ok_or(SaveError::Serialize(SerializeError::EncryptionFailed))?;
        // The keys were made from `master`, which is not the built-in password; the marker
        // shows the `Protected` value is sealed with them and is not the built-in one's.
        match keys.open(&self.cons.protected).as_deref() {
            Some(SIGNED_MARKER) | Some(PROTECTED_MARKER) => {}
            _ => return Err(SaveError::BuiltInPassword),
        }
        let mut text = ony_serializer::serialize_with(&self.cons, keys)?;
        let signature = keys.sign(text.as_bytes()).ok_or(SaveError::Serialize(SerializeError::EncryptionFailed))?;
        text.push_str(&format!("{}: {signature}\n", keys::INTEGRITY_KEY));
        Ok(text)
    }
}
