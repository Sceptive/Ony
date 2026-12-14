// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Which RDP servers are believed, ported from mRemoteNXT's `RDPCertificateTrust.swift`.
//!
//! In order: a certificate the system trusts for that host name goes through; so does the
//! one remembered for that host and port. Otherwise the person is asked, told whether the
//! certificate is new or has changed since it was trusted, unless the policy is strict
//! (refuse) or accept-all (no checking, which a connection marked AuthRequired overrides).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The app's setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Policy {
    #[default]
    Ask,
    Strict,
    AcceptAll,
}

impl Policy {
    /// From the preference value ("ask", "strict", "acceptAll"); anything else asks.
    pub fn from_pref(value: &str) -> Policy {
        match value {
            "strict" => Policy::Strict,
            "acceptAll" => Policy::AcceptAll,
            _ => Policy::Ask,
        }
    }

    /// A connection whose `RDPAuthenticationLevel` is AuthRequired is never let through
    /// unchecked.
    pub fn effective(self, authentication_level: &str) -> Policy {
        if authentication_level == "AuthRequired" && self == Policy::AcceptAll {
            Policy::Ask
        } else {
            self
        }
    }
}

/// What the server presented, for the question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertificateInfo {
    pub subject: String,
    pub issuer: String,
    /// SHA-256 of the DER, "AB:CD:…".
    pub fingerprint: String,
    /// Seconds since 1970.
    pub not_before: Option<i64>,
    pub not_after: Option<i64>,
    pub self_signed: bool,
}

/// The DER certificates in a PEM chain, in order.
pub fn der_certificates(pem: &str) -> Vec<Vec<u8>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut rest = pem;
    while let Some(b) = rest.find(BEGIN) {
        let after = &rest[b + BEGIN.len()..];
        let Some(e) = after.find(END) else { break };
        let body: String = after[..e].chars().filter(|c| !c.is_whitespace()).collect();
        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(body) {
            out.push(der);
        }
        rest = &after[e + END.len()..];
    }
    out
}

pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// Reads a certificate; a leaf that does not parse is still known by its fingerprint.
pub fn info(der: &[u8]) -> CertificateInfo {
    use x509_cert::der::Decode;
    let fallback = || CertificateInfo {
        subject: "?".into(),
        issuer: "?".into(),
        fingerprint: fingerprint(der),
        not_before: None,
        not_after: None,
        self_signed: false,
    };
    let Ok(cert) = x509_cert::Certificate::from_der(der) else { return fallback() };
    let tbs = &cert.tbs_certificate;
    let subject = common_name(&tbs.subject.to_string());
    let issuer = common_name(&tbs.issuer.to_string());
    let seconds = |t: &x509_cert::time::Time| i64::try_from(t.to_unix_duration().as_secs()).ok();
    CertificateInfo {
        issuer: if issuer.is_empty() { subject.clone() } else { issuer },
        subject,
        fingerprint: fingerprint(der),
        not_before: seconds(&tbs.validity.not_before),
        not_after: seconds(&tbs.validity.not_after),
        self_signed: tbs.subject == tbs.issuer,
    }
}

/// The CN of an RFC 4514 name ("CN=host,O=…"), or the whole name without one.
fn common_name(name: &str) -> String {
    name.split(',')
        .find_map(|part| part.trim().strip_prefix("CN="))
        .map(|cn| cn.to_owned())
        .unwrap_or_else(|| name.to_owned())
}

/// Whether the system trusts the chain for `host` (macOS: Security.framework, which can
/// fetch a missing intermediate over the network, so not on the interface's thread).
#[cfg(target_os = "macos")]
pub fn system_trusts(chain: &[Vec<u8>], host: &str) -> bool {
    use security_framework::certificate::SecCertificate;
    use security_framework::policy::SecPolicy;
    use security_framework::secure_transport::SslProtocolSide;
    use security_framework::trust::SecTrust;
    let Ok(certs) = chain.iter().map(|d| SecCertificate::from_der(d)).collect::<Result<Vec<_>, _>>() else {
        return false;
    };
    if certs.is_empty() {
        return false;
    }
    let policy = SecPolicy::create_ssl(SslProtocolSide::SERVER, Some(host));
    match SecTrust::create_with_certificates(&certs, &[policy]) {
        Ok(trust) => trust.evaluate_with_error().is_ok(),
        Err(_) => false,
    }
}

/// Whether Windows trusts the chain for `host`: the chain built by CryptoAPI from the leaf,
/// with what the server sent as the intermediates (and whatever Windows fetches itself, so not
/// on the interface's thread either), then checked with the SSL policy for the host name.
#[cfg(windows)]
pub fn system_trusts(chain: &[Vec<u8>], host: &str) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Security::Cryptography::*;

    let Some((leaf, rest)) = chain.split_first() else { return false };
    let encoding = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;
    let mut host: Vec<u16> = host.encode_utf16().chain(Some(0)).collect();
    // SAFETY: every handle and context made here is freed before returning; the certificates
    // are copied into the store, and the structs are filled in as CryptoAPI documents them.
    unsafe {
        let store = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, null());
        if store.is_null() {
            return false;
        }
        let mut leaf_context: *mut CERT_CONTEXT = null_mut();
        let mut trusted = false;
        if CertAddEncodedCertificateToStore(
            store,
            encoding,
            leaf.as_ptr(),
            leaf.len() as u32,
            CERT_STORE_ADD_ALWAYS,
            &mut leaf_context,
        ) != 0
        {
            for der in rest {
                // An intermediate Windows cannot read is left out; the chain then fails or not
                // on its own.
                CertAddEncodedCertificateToStore(
                    store,
                    encoding,
                    der.as_ptr(),
                    der.len() as u32,
                    CERT_STORE_ADD_ALWAYS,
                    null_mut(),
                );
            }
            let mut server_auth = [szOID_PKIX_KP_SERVER_AUTH as *mut u8];
            let mut para: CERT_CHAIN_PARA = std::mem::zeroed();
            para.cbSize = std::mem::size_of::<CERT_CHAIN_PARA>() as u32;
            para.RequestedUsage.dwType = USAGE_MATCH_TYPE_AND;
            para.RequestedUsage.Usage.cUsageIdentifier = 1;
            para.RequestedUsage.Usage.rgpszUsageIdentifier = server_auth.as_mut_ptr();
            let mut chain_context: *mut CERT_CHAIN_CONTEXT = null_mut();
            if CertGetCertificateChain(0, leaf_context, null(), store, &para, 0, null_mut(), &mut chain_context) != 0 {
                let mut ssl: HTTPSPolicyCallbackData = std::mem::zeroed();
                ssl.Anonymous.cbSize = std::mem::size_of::<HTTPSPolicyCallbackData>() as u32;
                ssl.dwAuthType = AUTHTYPE_SERVER;
                ssl.pwszServerName = host.as_mut_ptr();
                let policy = CERT_CHAIN_POLICY_PARA {
                    cbSize: std::mem::size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
                    dwFlags: 0,
                    pvExtraPolicyPara: (&mut ssl as *mut HTTPSPolicyCallbackData).cast(),
                };
                let mut status: CERT_CHAIN_POLICY_STATUS = std::mem::zeroed();
                status.cbSize = std::mem::size_of::<CERT_CHAIN_POLICY_STATUS>() as u32;
                trusted = CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_SSL, chain_context, &policy, &mut status)
                    != 0
                    && status.dwError == 0;
                CertFreeCertificateChain(chain_context);
            }
            CertFreeCertificateContext(leaf_context);
        }
        CertCloseStore(store, 0);
        trusted
    }
}

/// Elsewhere (Linux) there is no one store of trust to ask, so every certificate is asked about.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn system_trusts(_chain: &[Vec<u8>], _host: &str) -> bool {
    false
}

/// What to do with a certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Reject,
    AskNew(CertificateInfo),
    AskChanged { info: CertificateInfo, previous: String },
}

/// The key a certificate is remembered under.
pub fn store_key(host: &str, port: u16) -> String {
    format!("{}:{port}", host.to_lowercase())
}

pub fn evaluate(
    pem: &str,
    host: &str,
    port: u16,
    policy: Policy,
    store: &Store,
    system_trust: impl Fn(&[Vec<u8>], &str) -> bool,
) -> Verdict {
    if policy == Policy::AcceptAll {
        return Verdict::Accept;
    }
    let chain = der_certificates(pem);
    let Some(leaf) = chain.first() else { return Verdict::Reject };
    let info = info(leaf);
    if system_trust(&chain, host) {
        return Verdict::Accept;
    }
    let previous = store.fingerprint(&store_key(host, port));
    if previous.as_deref() == Some(info.fingerprint.as_str()) {
        return Verdict::Accept;
    }
    if policy == Policy::Strict {
        return Verdict::Reject;
    }
    match previous {
        Some(previous) => Verdict::AskChanged { info, previous },
        None => Verdict::AskNew(info),
    }
}

/// A remembered certificate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    pub fingerprint: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_after: Option<i64>,
    /// When it was trusted, seconds since 1970.
    #[serde(default)]
    pub trusted: i64,
}

/// The certificates trusted with "Trust and Connect", by "host:port", in a JSON file.
/// mRemoteNXT's `rdpTrustedCertificates` is imported into it (C6).
pub struct Store {
    path: Option<PathBuf>,
    entries: Mutex<BTreeMap<String, Remembered>>,
}

impl Store {
    /// The store in `path`; a file that is missing or does not parse starts empty.
    pub fn open(path: &Path) -> Store {
        let entries = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Store { path: Some(path.to_owned()), entries: Mutex::new(entries) }
    }

    /// A store that keeps nothing on disk, for tests.
    pub fn in_memory() -> Store {
        Store { path: None, entries: Mutex::default() }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Remembered>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn fingerprint(&self, key: &str) -> Option<String> {
        self.lock().get(key).map(|r| r.fingerprint.clone())
    }

    pub fn remember(&self, key: &str, info: &CertificateInfo, now: i64) -> std::io::Result<()> {
        let mut entries = self.lock();
        entries.insert(
            key.to_owned(),
            Remembered {
                fingerprint: info.fingerprint.clone(),
                subject: info.subject.clone(),
                not_after: info.not_after,
                trusted: now,
            },
        );
        self.save(&entries)
    }

    pub fn entries(&self) -> Vec<(String, Remembered)> {
        self.lock().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    pub fn forget(&self, keys: &[String]) -> std::io::Result<()> {
        let mut entries = self.lock();
        for k in keys {
            entries.remove(k);
        }
        self.save(&entries)
    }

    pub fn forget_all(&self) -> std::io::Result<()> {
        let mut entries = self.lock();
        entries.clear();
        self.save(&entries)
    }

    fn save(&self, entries: &BTreeMap<String, Remembered>) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(entries).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A self-signed certificate for CN=rdp.test, made with openssl req -x509 (ten years).
    pub(crate) const PEM: &str = include_str!("../tests/rdp-test-cert.pem");

    #[test]
    fn reads_the_chain_and_the_leaf() {
        let chain = der_certificates(&format!("junk\n{PEM}\n{PEM}"));
        assert_eq!(chain.len(), 2);
        let i = info(&chain[0]);
        assert_eq!(i.subject, "rdp.test");
        assert_eq!(i.issuer, "rdp.test");
        assert!(i.self_signed);
        assert_eq!(i.fingerprint.len(), 32 * 3 - 1);
        assert!(i.not_before.unwrap() < i.not_after.unwrap());
    }

    /// The system's own answer, where there is one to ask: a self-signed certificate is no
    /// more trusted for its own name than for another, and an empty chain is not trusted.
    #[test]
    fn the_system_does_not_trust_a_self_signed_certificate() {
        let chain = der_certificates(PEM);
        assert!(!system_trusts(&chain, "rdp.test"));
        assert!(!system_trusts(&chain, "other.test"));
        assert!(!system_trusts(&[], "rdp.test"));
    }

    #[test]
    fn the_order_of_the_checks() {
        let store = Store::in_memory();
        let no = |_: &[Vec<u8>], _: &str| false;
        let yes = |_: &[Vec<u8>], _: &str| true;
        assert_eq!(evaluate(PEM, "h", 3389, Policy::AcceptAll, &store, no), Verdict::Accept);
        assert_eq!(evaluate("", "h", 3389, Policy::Ask, &store, yes), Verdict::Reject);
        assert_eq!(evaluate(PEM, "h", 3389, Policy::Strict, &store, yes), Verdict::Accept);
        assert_eq!(evaluate(PEM, "h", 3389, Policy::Strict, &store, no), Verdict::Reject);
        let Verdict::AskNew(info) = evaluate(PEM, "H", 3389, Policy::Ask, &store, no) else { panic!() };
        store.remember(&store_key("H", 3389), &info, 1).unwrap();
        assert_eq!(evaluate(PEM, "h", 3389, Policy::Strict, &store, no), Verdict::Accept);
        // Another port is another server.
        assert!(matches!(evaluate(PEM, "h", 3390, Policy::Ask, &store, no), Verdict::AskNew(_)));
        let mut other = info.clone();
        other.fingerprint = "00".into();
        store.remember("h:3389", &other, 2).unwrap();
        assert_eq!(
            evaluate(PEM, "h", 3389, Policy::Ask, &store, no),
            Verdict::AskChanged { info, previous: "00".into() }
        );
    }

    #[test]
    fn auth_required_is_never_unchecked() {
        assert_eq!(Policy::AcceptAll.effective("AuthRequired"), Policy::Ask);
        assert_eq!(Policy::AcceptAll.effective("WarnOnFailedAuth"), Policy::AcceptAll);
        assert_eq!(Policy::Strict.effective("AuthRequired"), Policy::Strict);
    }

    #[test]
    fn the_store_survives_a_reopen() {
        let dir = std::env::temp_dir().join(format!("ony-trust-{}", std::process::id()));
        let path = dir.join("rdp-certificates.json");
        let info = info(&der_certificates(PEM)[0]);
        Store::open(&path).remember("a:1", &info, 5).unwrap();
        let again = Store::open(&path);
        assert_eq!(again.fingerprint("a:1"), Some(info.fingerprint.clone()));
        again.forget(&["a:1".into()]).unwrap();
        assert_eq!(Store::open(&path).fingerprint("a:1"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
