// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's StoredSecrets.swift, Copyright (c) 2026 Razvan Cremenescu.

//! The secrets a document keeps under its master password, and moving them to a new
//! password or out of the scheme of mRemoteNG 1.75 and older.

use crate::crypto::{self, Scheme};
use crate::keys::{Kdf, KeySpec, Keys};
use crate::model::{ConfCons, NodeId};

/// The node attributes mRemoteNG keeps encrypted (the four its deserializer decrypts).
/// Re-encrypting a document has to take all of them.
pub const ENCRYPTED_ATTRIBUTES: [&str; 7] = [
    "Password",
    "RDGatewayPassword",
    "VNCProxyPassword",
    "RDGatewayAccessToken",
    KEEPASS_ATTRIBUTE,
    BITWARDEN_ATTRIBUTE,
    PASSBOLT_ATTRIBUTE,
];

/// Ony's own: the KeePass database a connection reads its password from, its key file and
/// master password, sealed like a password (see ony-vault's `keepass::Details`). An attribute,
/// not a header setting, so that every Ony release keeps it, as it keeps every attribute.
pub const KEEPASS_ATTRIBUTE: &str = "OnyKeePass";

/// Ony's own, the same for a Bitwarden account: its server, email, API key and master password
/// (ony-vault's `bitwarden::Details`).
pub const BITWARDEN_ATTRIBUTE: &str = "OnyBitwarden";

/// Ony's own, the same for a Passbolt account: its server, the person's OpenPGP private key and
/// its passphrase (ony-vault's `passbolt::Details`).
pub const PASSBOLT_ATTRIBUTE: &str = "OnyPassbolt";

/// One stored secret, sealed again; see [`ConfCons::reseal_secrets`].
#[derive(Clone, Debug)]
pub struct Resealed {
    pub node: NodeId,
    pub attribute: &'static str,
    pub sealed: String,
}

/// What `reseal_secrets` worked out, not yet applied.
#[derive(Clone, Debug, Default)]
pub struct ResealPlan {
    pub resealed: Vec<Resealed>,
    /// The secrets that did not open.
    pub unreadable: Vec<(NodeId, &'static str)>,
}

impl ResealPlan {
    pub fn apply(&self, doc: &mut ConfCons) {
        for r in &self.resealed {
            if let Some(n) = doc.get_mut(r.node) {
                n.set_attr(r.attribute, r.sealed.clone());
            }
        }
    }
}

impl ConfCons {
    /// Written by mRemoteNG 1.75 or older: ConfVersion below 2.6, or none at all.
    pub fn uses_legacy_encryption(&self) -> bool {
        let v = self.conf_version.trim();
        if v.is_empty() {
            return true;
        }
        v.replace(',', ".").parse::<f64>().is_ok_and(|n| n < 2.6)
    }

    /// The cipher the file's secrets are sealed with, from its `EncryptionEngine` and
    /// `BlockCipherMode`. (A file of mRemoteNG 1.75 or older is neither; see
    /// [`uses_legacy_encryption`](Self::uses_legacy_encryption).)
    pub fn scheme(&self) -> Scheme {
        Scheme::of(&self.encryption_engine, &self.block_cipher_mode)
    }

    /// How the file's keys are made, from its header.
    pub fn key_spec(&self) -> KeySpec {
        KeySpec { scheme: self.scheme(), kdf: self.kdf, iterations: self.kdf_iterations, key_salt: self.key_salt }
    }

    /// Whether `candidate` opens the root `Protected` value, in whichever scheme the file is.
    pub fn accepts_master_password(&self, candidate: &str) -> bool {
        if self.uses_legacy_encryption() {
            crypto::legacy_password_is_correct(&self.protected, candidate)
        } else {
            Keys::derive(&self.key_spec(), candidate).and_then(|k| k.open(&self.protected)).is_some()
        }
    }

    /// Every stored secret, opened with `open` and sealed with `keys`. Nothing changes here;
    /// `None` when encrypting failed.
    pub fn reseal_secrets(&self, open: impl Fn(&str) -> Option<String>, keys: &Keys) -> Option<ResealPlan> {
        let mut plan = ResealPlan::default();
        for node in self.all_nodes() {
            for key in ENCRYPTED_ATTRIBUTES {
                let Some(enc) = self.get(node).and_then(|n| n.attr(key)).filter(|v| !v.is_empty()) else {
                    continue;
                };
                match open(enc) {
                    Some(plain) => plan.resealed.push(Resealed { node, attribute: key, sealed: keys.seal(&plain)? }),
                    None => plan.unreadable.push((node, key)),
                }
            }
        }
        Some(plan)
    }

    /// Moves a document saved by mRemoteNG 1.75 or older, opened with `password`, to the
    /// scheme mRemoteNG writes since 1.76: AES-GCM, 1,000 iterations, ConfVersion 2.6.
    /// Returns the secrets that did not open, which are emptied: a legacy blob left in an
    /// AES-GCM file makes mRemoteNG stop reading that connection. `None`, with nothing
    /// changed, when encrypting failed.
    pub fn upgrade_legacy_encryption(&mut self, password: &str) -> Option<Vec<(NodeId, &'static str)>> {
        let spec =
            KeySpec { scheme: Scheme::AesGcm, kdf: Kdf::Pbkdf2Sha1, iterations: 1000, key_salt: KeySpec::new_salt() };
        let open = |enc: &str| -> Option<String> {
            // mRemoteNG 1.75 stored a value that is only white space as it was.
            if enc.trim().is_empty() {
                return Some(enc.to_owned());
            }
            crypto::legacy_decrypt(enc, password)
        };
        let (unreadable, _) = self.move_secrets(open, password, spec)?;
        self.conf_version = "2.6".into();
        Some(unreadable)
    }

    /// Opens every secret with `open` and seals it, and the `Protected` marker, with the keys
    /// `new_password` and `spec` make, which are returned. Secrets that do not open are emptied
    /// and returned. `None`, with nothing changed, when the keys could not be made or
    /// encrypting failed.
    pub(crate) fn move_secrets(
        &mut self,
        open: impl Fn(&str) -> Option<String>,
        new_password: &str,
        spec: KeySpec,
    ) -> Option<(Vec<(NodeId, &'static str)>, Keys)> {
        let keys = Keys::derive(&spec, new_password)?;
        let plan = self.reseal_secrets(open, &keys)?;
        let marker = if !keys.can_sign() {
            crypto::PROTECTED_MARKER
        } else if new_password == crypto::DEFAULT_PASSWORD {
            crypto::UNPROTECTED_MARKER
        } else {
            crypto::SIGNED_MARKER
        };
        let protected = keys.seal(marker)?;
        plan.apply(self);
        for (node, key) in &plan.unreadable {
            if let Some(n) = self.get_mut(*node) {
                n.set_attr(*key, "");
            }
        }
        self.encryption_engine = spec.scheme.engine().into();
        self.block_cipher_mode = spec.scheme.mode().into();
        self.kdf_iterations = spec.iterations;
        self.kdf = spec.kdf;
        self.key_salt = spec.key_salt;
        self.protected = protected;
        Some((plan.unreadable, keys))
    }
}
