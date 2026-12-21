// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passwords kept in a password manager instead of the connection file. A connection names
//! the manager in `ExternalCredentialProvider` and the entry in `UserViaAPI`, the attribute
//! pair mRemoteNG uses for 1Password, and the manager is asked for the password each time the
//! connection is opened. Nothing read from a manager is written to the file.
//!
//! The managers: KeePassXC, spoken to directly in its browser-integration protocol
//! ([`keepassxc`]); 1Password, Bitwarden, Passbolt and Proton Pass follow.

pub mod keepassxc;

use std::fmt;

/// A value read from a password manager, wiped from memory when dropped.
pub type Secret = zeroize::Zeroizing<String>;

/// The attribute that names a connection's password manager.
pub const PROVIDER_ATTRIBUTE: &str = "ExternalCredentialProvider";
/// The attribute that holds the reference to the entry.
pub const REFERENCE_ATTRIBUTE: &str = "UserViaAPI";
/// The same pair for the RD gateway's sign-in.
pub const GATEWAY_PROVIDER_ATTRIBUTE: &str = "RDGatewayExternalCredentialProvider";
pub const GATEWAY_REFERENCE_ATTRIBUTE: &str = "RDGatewayUserViaAPI";

/// A password manager, by the value of `ExternalCredentialProvider` that selects it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    KeePassXc,
    OnePassword,
    Bitwarden,
    Passbolt,
    ProtonPass,
}

impl Provider {
    pub const ALL: [Provider; 5] =
        [Provider::KeePassXc, Provider::OnePassword, Provider::Bitwarden, Provider::Passbolt, Provider::ProtonPass];

    /// As it stands in `ExternalCredentialProvider`. `OnePassword` is mRemoteNG's own value.
    pub fn attribute_value(self) -> &'static str {
        match self {
            Provider::KeePassXc => "KeePassXC",
            Provider::OnePassword => "OnePassword",
            Provider::Bitwarden => "Bitwarden",
            Provider::Passbolt => "Passbolt",
            Provider::ProtonPass => "ProtonPass",
        }
    }

    /// The value of `ExternalCredentialProvider`; `None` for no manager ("", "None") and for
    /// one Ony does not know (mRemoteNG's Delinea or Password State), which it leaves alone.
    pub fn from_attribute(value: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.attribute_value().eq_ignore_ascii_case(value.trim()))
    }

    /// Its name, as people know it.
    pub fn name(self) -> &'static str {
        match self {
            Provider::KeePassXc => "KeePassXC",
            Provider::OnePassword => "1Password",
            Provider::Bitwarden => "Bitwarden",
            Provider::Passbolt => "Passbolt",
            Provider::ProtonPass => "Proton Pass",
        }
    }

    /// Whether Ony can read from it yet.
    pub fn supported(self) -> bool {
        matches!(self, Provider::KeePassXc)
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Why a reference was refused, before anything was asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReferenceError {
    #[error("the reference is empty")]
    Empty,
    #[error("\"{0}\" is not a {1} reference")]
    Malformed(String, Provider),
}

/// An entry in a password manager, as `UserViaAPI` holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    /// `keepassxc://<entry uuid>/<address>`: the entry with that uuid among the logins
    /// KeePassXC gives for the address. KeePassXC is asked by address, never by uuid.
    KeePassXc { uuid: String, address: String },
}

impl Reference {
    /// Reads `UserViaAPI` for `provider`.
    pub fn parse(provider: Provider, text: &str) -> Result<Reference, ReferenceError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(ReferenceError::Empty);
        }
        let malformed = || ReferenceError::Malformed(text.to_owned(), provider);
        match provider {
            Provider::KeePassXc => {
                let rest = text.strip_prefix(keepassxc::SCHEME).ok_or_else(malformed)?;
                let (uuid, address) = rest.split_once('/').ok_or_else(malformed)?;
                if !keepassxc::valid_uuid(uuid) || !keepassxc::valid_address(address) {
                    return Err(malformed());
                }
                Ok(Reference::KeePassXc { uuid: uuid.to_ascii_lowercase(), address: address.to_owned() })
            }
            _ => Err(malformed()),
        }
    }

    pub fn provider(&self) -> Provider {
        match self {
            Reference::KeePassXc { .. } => Provider::KeePassXc,
        }
    }
}

impl fmt::Display for Reference {
    /// As `UserViaAPI` holds it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reference::KeePassXc { uuid, address } => write!(f, "{}{uuid}/{address}", keepassxc::SCHEME),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_read_as_mremoteng_writes_them() {
        assert_eq!(Provider::from_attribute("OnePassword"), Some(Provider::OnePassword));
        assert_eq!(Provider::from_attribute("keepassxc"), Some(Provider::KeePassXc));
        for other in ["", "None", "DelineaSecretServer", "ClickstudiosPasswordState"] {
            assert_eq!(Provider::from_attribute(other), None, "{other}");
        }
        for p in Provider::ALL {
            assert_eq!(Provider::from_attribute(p.attribute_value()), Some(p));
        }
    }

    #[test]
    fn a_keepassxc_reference_reads_back_as_written() {
        let text = "keepassxc://0123456789ABCDEF0123456789abcdef/ssh://web-01:2222";
        let r = Reference::parse(Provider::KeePassXc, text).unwrap();
        assert_eq!(
            r,
            Reference::KeePassXc {
                uuid: "0123456789abcdef0123456789abcdef".into(),
                address: "ssh://web-01:2222".into()
            }
        );
        assert_eq!(r.to_string(), text.replace("ABCDEF", "abcdef"));
        assert_eq!(Reference::parse(Provider::KeePassXc, &r.to_string()).unwrap(), r);
    }

    #[test]
    fn a_malformed_reference_is_refused() {
        assert_eq!(Reference::parse(Provider::KeePassXc, "  "), Err(ReferenceError::Empty));
        for bad in [
            "op://vault/item",
            "keepassxc://",
            "keepassxc://0123456789abcdef0123456789abcdef",
            "keepassxc://0123456789abcdef0123456789abcdef/",
            "keepassxc://not-hex/ssh://web-01",
            "keepassxc://0123456789abcdef0123456789abcdef/ssh://web\n01",
            "a plain password",
        ] {
            assert!(Reference::parse(Provider::KeePassXc, bad).is_err(), "{bad:?}");
        }
    }
}
