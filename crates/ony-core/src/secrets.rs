// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's StoredSecrets.swift, Copyright (c) 2026 Razvan Cremenescu.

//! The secrets a document keeps under its master password, and moving them to a new
//! password or out of the scheme of mRemoteNG 1.75 and older.

use crate::crypto::{self, Scheme};
use crate::model::{ConfCons, NodeId};

/// The node attributes mRemoteNG keeps encrypted (the four its deserializer decrypts).
/// Re-encrypting a document has to take all of them.
pub const ENCRYPTED_ATTRIBUTES: [&str; 4] =
    ["Password", "RDGatewayPassword", "VNCProxyPassword", "RDGatewayAccessToken"];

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

    /// Whether `candidate` opens the root `Protected` value, in whichever scheme the file is.
    pub fn accepts_master_password(&self, candidate: &str) -> bool {
        if self.uses_legacy_encryption() {
            crypto::legacy_password_is_correct(&self.protected, candidate)
        } else {
            crypto::password_is_correct_in(self.scheme(), &self.protected, candidate, self.kdf_iterations)
        }
    }

    /// Every stored secret, opened with `open` and sealed under `new_password` in `scheme`.
    /// Nothing changes here; `None` when encrypting failed.
    pub fn reseal_secrets(
        &self,
        open: impl Fn(&str) -> Option<String>,
        new_password: &str,
        iterations: i64,
        scheme: Scheme,
    ) -> Option<ResealPlan> {
        let mut plan = ResealPlan::default();
        for node in self.all_nodes() {
            for key in ENCRYPTED_ATTRIBUTES {
                let Some(enc) = self.get(node).and_then(|n| n.attr(key)).filter(|v| !v.is_empty()) else {
                    continue;
                };
                match open(enc) {
                    Some(plain) => plan.resealed.push(Resealed {
                        node,
                        attribute: key,
                        sealed: crypto::encrypt_in(scheme, &plain, new_password, iterations)?,
                    }),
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
        self.move_secrets(password, password, 1000, true, Scheme::AesGcm)
    }

    /// Opens every secret with `old`, in the file's scheme, and seals it, and the
    /// `Protected` marker, under `new` in `scheme`. Secrets that do not open are emptied and
    /// returned.
    pub(crate) fn move_secrets(
        &mut self,
        old: &str,
        new: &str,
        iterations: i64,
        legacy: bool,
        scheme: Scheme,
    ) -> Option<Vec<(NodeId, &'static str)>> {
        let current = self.kdf_iterations;
        let current_scheme = self.scheme();
        let open = |enc: &str| -> Option<String> {
            if legacy {
                // mRemoteNG 1.75 stored a value that is only white space as it was.
                if enc.trim().is_empty() {
                    return Some(enc.to_owned());
                }
                crypto::legacy_decrypt(enc, old)
            } else {
                crypto::decrypt_in(current_scheme, enc, old, current)
            }
        };
        let plan = self.reseal_secrets(open, new, iterations, scheme)?;
        let protected = crypto::make_protected_in(scheme, new, iterations)?;
        plan.apply(self);
        for (node, key) in &plan.unreadable {
            if let Some(n) = self.get_mut(*node) {
                n.set_attr(*key, "");
            }
        }
        self.encryption_engine = scheme.engine().into();
        self.block_cipher_mode = scheme.mode().into();
        self.kdf_iterations = iterations;
        self.protected = protected;
        if legacy {
            self.conf_version = "2.6".into();
        }
        Some(plan.unreadable)
    }
}
