// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passwords kept in a password manager instead of the connection file. A connection names
//! the manager in `ExternalCredentialProvider` and the entry in `UserViaAPI`, the attribute
//! pair mRemoteNG uses for 1Password, and the manager is asked for the password each time the
//! connection is opened. Nothing read from a manager is written to the file.
//!
//! The managers: KeePass databases (`.kdbx`, as KeePassXC, KeePass and Strongbox keep them),
//! opened by Ony itself with their master password ([`keepass`]); 1Password, through its
//! command line tool and the 1Password app's sign-in ([`onepassword`]); Bitwarden, Passbolt and
//! Proton Pass follow.

pub mod entries;
pub mod keepass;
pub mod onepassword;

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
        matches!(self, Provider::KeePassXc | Provider::OnePassword)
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
    /// `keepassxc://<entry uuid>[/<title>]`: the entry with that uuid in the file's KeePass
    /// database. The title is only for people reading the file; the uuid finds the entry, so
    /// renaming or moving it in KeePassXC keeps the connection's password.
    KeePass { uuid: String, title: String },
    /// `op://<vault>/<item>[?account=<account>]`, as mRemoteNG writes it.
    OnePassword(onepassword::ItemRef),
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
                let rest = text.strip_prefix(keepass::SCHEME).ok_or_else(malformed)?;
                let (uuid, title) = rest.split_once('/').unwrap_or((rest, ""));
                let uuid = keepass::normal_uuid(uuid).ok_or_else(malformed)?;
                if title.chars().any(char::is_control) {
                    return Err(malformed());
                }
                Ok(Reference::KeePass { uuid, title: title.to_owned() })
            }
            Provider::OnePassword => {
                onepassword::ItemRef::parse(text).map(Reference::OnePassword).ok_or_else(malformed)
            }
            _ => Err(malformed()),
        }
    }

    /// The reference to a KeePass entry, its title cleaned of what a reference cannot hold.
    pub fn keepass(uuid: &str, title: &str) -> Option<Reference> {
        let uuid = keepass::normal_uuid(uuid)?;
        let title = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_owned();
        Some(Reference::KeePass { uuid, title })
    }

    pub fn provider(&self) -> Provider {
        match self {
            Reference::KeePass { .. } => Provider::KeePassXc,
            Reference::OnePassword(_) => Provider::OnePassword,
        }
    }

    /// What to show for it: the entry's title, or the reference when it has none.
    pub fn label(&self) -> String {
        match self {
            Reference::KeePass { title, .. } if !title.is_empty() => title.clone(),
            _ => self.to_string(),
        }
    }
}

impl fmt::Display for Reference {
    /// As `UserViaAPI` holds it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reference::KeePass { uuid, title } if title.is_empty() => write!(f, "{}{uuid}", keepass::SCHEME),
            Reference::KeePass { uuid, title } => write!(f, "{}{uuid}/{title}", keepass::SCHEME),
            Reference::OnePassword(item) => write!(f, "{item}"),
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
    fn a_keepass_reference_reads_back_as_written() {
        let text = "keepassxc://0123456789ABCDEF0123456789abcdef/Web servers: web-01";
        let r = Reference::parse(Provider::KeePassXc, text).unwrap();
        assert_eq!(
            r,
            Reference::KeePass { uuid: "0123456789abcdef0123456789abcdef".into(), title: "Web servers: web-01".into() }
        );
        assert_eq!(r.to_string(), text.replace("ABCDEF", "abcdef"));
        assert_eq!(Reference::parse(Provider::KeePassXc, &r.to_string()).unwrap(), r);
        // Without a title, and with the uuid as KeePassXC shows it, dashes and all.
        let bare = Reference::parse(Provider::KeePassXc, "keepassxc://01234567-89ab-cdef-0123-456789abcdef").unwrap();
        assert_eq!(bare.to_string(), "keepassxc://0123456789abcdef0123456789abcdef");
        assert_eq!(bare.label(), bare.to_string());
        assert_eq!(Reference::keepass("0123456789abcdef0123456789abcdef", " a\nb ").unwrap().label(), "a b");
    }

    #[test]
    fn a_malformed_reference_is_refused() {
        assert_eq!(Reference::parse(Provider::KeePassXc, "  "), Err(ReferenceError::Empty));
        for bad in [
            "op://vault/item",
            "keepassxc://",
            "keepassxc://not-hex/web-01",
            "keepassxc://0123456789abcdef0123456789abcd",
            "keepassxc://0123456789abcdef0123456789abcdef/web\n01",
            "a plain password",
        ] {
            assert!(Reference::parse(Provider::KeePassXc, bad).is_err(), "{bad:?}");
        }
    }
}
