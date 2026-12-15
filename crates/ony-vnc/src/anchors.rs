// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The certificates a VeNCrypt X509 server is checked against: the ones this system
//! trusts (the Windows certificate store, the macOS keychain, Linux's CA bundle), written to
//! a PEM file, which is the form LibVNCClient takes them in ([`crate::Config::trust_anchors`]).
//! mRemoteNXT exported the keychain's the same way; a server the system does not trust is
//! refused.

use std::io::Write;
use std::path::Path;

use base64::Engine;

/// One certificate, DER, as PEM: base64 in lines of 64 between the usual markers.
pub fn pem(der: &[u8]) -> String {
    let body = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in body.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

/// Writes the system's trusted certificates to `path` as PEM, replacing the file whole (a
/// session starting meanwhile reads the old one or the new one, never half of one). How
/// many were written; an error when the system gave none.
pub fn write_system_anchors(path: &Path) -> std::io::Result<usize> {
    let found = rustls_native_certs::load_native_certs();
    if found.certs.is_empty() {
        let why = found.errors.first().map(|e| e.to_string()).unwrap_or_else(|| "none found".into());
        return Err(std::io::Error::other(format!("the system's trusted certificates: {why}")));
    }
    let mut text = String::new();
    for cert in &found.certs {
        text.push_str(&pem(cert));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension("pem.part");
    {
        let mut file = std::fs::File::create(&partial)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&partial, path)?;
    Ok(found.certs.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_becomes_pem_in_lines_of_64() {
        let der: Vec<u8> = (0..=255u8).collect();
        let text = pem(&der);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.first(), Some(&"-----BEGIN CERTIFICATE-----"));
        assert_eq!(lines.last(), Some(&"-----END CERTIFICATE-----"));
        let body = &lines[1..lines.len() - 1];
        assert!(body[..body.len() - 1].iter().all(|l| l.len() == 64));
        let decoded = base64::engine::general_purpose::STANDARD.decode(body.concat()).unwrap();
        assert_eq!(decoded, der);
    }

    #[test]
    fn the_systems_certificates_are_written() {
        let dir = std::env::temp_dir().join(format!("ony-vnc-anchors-{}", std::process::id()));
        let path = dir.join("anchors.pem");
        let written = write_system_anchors(&path).expect("this system trusts some certificates");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(written > 0);
        assert_eq!(text.matches("-----BEGIN CERTIFICATE-----").count(), written);
        assert!(!path.with_extension("pem.part").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
