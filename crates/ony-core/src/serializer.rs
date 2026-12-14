// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's ConfConsSerializer.swift, Copyright (c) 2026 Razvan Cremenescu.

//! Writing `confCons.xml` close to the way mRemoteNG (and mRemoteNXT) writes it: the attribute
//! order of the schema the file has ([`crate::schema`]), unknown attributes after the known ones
//! in sorted order, from 2.7 on only the inheritance flags that are on, 4-space indentation.
//! Ony stopped promising that the bytes match mRemoteNG's on 2026-12-11, when C2 was dropped.
//!
//! This is the raw writer, for `onyprobe` and the tests. The app saves through `Document::save`,
//! which adds Ony's rule that a file is never written under mRemoteNG's default password.

use std::collections::BTreeMap;

use crate::crypto::{self, DEFAULT_PASSWORD};
use crate::model::{ConfCons, NodeId};
use crate::schema::{self, Schema};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SerializeError {
    /// Whole-file encryption failed: the iteration count is out of range or there was no
    /// randomness to be had.
    #[error("the file could not be encrypted")]
    EncryptionFailed,
    /// Asked to encrypt the whole file under mRemoteNG's default password, which Ony never does.
    #[error("Ony does not encrypt a file with mRemoteNG's default password")]
    DefaultPasswordRefused,
    /// The tree is nested deeper than a file can hold, so writing it would make a file that
    /// cannot be read back. Only `.ony` reports this; see `ony_serializer::MOST_DEPTH`.
    #[error("the folders are nested too deeply to save")]
    TooDeep,
    /// The document's keys come from Argon2id, which a `confCons.xml` has no way to say, so
    /// what was written could not be opened again.
    #[error("confCons.xml cannot hold keys made with Argon2id")]
    KeysNotForXml,
}

/// Writes a document. `password` encrypts the content when the document uses whole-file
/// encryption, and is unused otherwise.
pub fn serialize(doc: &ConfCons, password: &str) -> Result<String, SerializeError> {
    if doc.kdf != crate::keys::Kdf::Pbkdf2Sha1 {
        return Err(SerializeError::KeysNotForXml);
    }
    let version = if doc.conf_version.is_empty() { "2.6" } else { doc.conf_version.as_str() };
    let schema = schema::schema(version);
    let mut body = String::new();
    for &root in doc.roots() {
        write_node(doc, root, 1, &schema, &mut body);
    }
    if doc.full_file_encryption {
        if password == DEFAULT_PASSWORD {
            return Err(SerializeError::DefaultPasswordRefused);
        }
        body = crypto::encrypt(&body, password, doc.kdf_iterations).ok_or(SerializeError::EncryptionFailed)?;
    }
    let mut s = String::with_capacity(body.len() + 512);
    s.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    s.push_str("<mrng:Connections xmlns:mrng=\"http://mremoteng.org\" Name=\"Connections\"");
    s.push_str(&format!(
        " Export=\"false\" EncryptionEngine=\"{}\" BlockCipherMode=\"{}\" KdfIterations=\"{}\"",
        escape(&doc.encryption_engine),
        escape(&doc.block_cipher_mode),
        doc.kdf_iterations
    ));
    s.push_str(&format!(
        " FullFileEncryption=\"{}\" Protected=\"{}\" ConfVersion=\"{}\">",
        if doc.full_file_encryption { "true" } else { "false" },
        escape(&doc.protected),
        escape(version)
    ));
    if !doc.full_file_encryption {
        s.push('\n');
    }
    s.push_str(&body);
    s.push_str("</mrng:Connections>");
    Ok(s)
}

fn write_node(doc: &ConfCons, id: NodeId, indent: usize, schema: &Schema, s: &mut String) {
    let Some(node) = doc.get(id) else { return };
    let pad = "    ".repeat(indent);
    s.push_str(&pad);
    s.push_str("<Node ");
    s.push_str(&attribute_string(&node.attributes, schema));
    if node.is_container() || node.plugin_data.is_some() {
        s.push_str(">\n");
        // mRemoteNG adds it with the attributes, before the children.
        if let Some(plugin) = &node.plugin_data {
            s.push_str(&format!("{pad}    <PluginData>{}</PluginData>\n", escape(plugin)));
        }
        for &child in doc.children(id) {
            write_node(doc, child, indent + 1, schema, s);
        }
        s.push_str(&pad);
        s.push_str("</Node>\n");
    } else {
        s.push_str(" />\n");
    }
}

fn attribute_string(all: &BTreeMap<String, String>, schema: &Schema) -> String {
    // 2.6 writes every inheritance flag; 2.7 and later only the ones that are on.
    let attributes = schema::ordered(all, schema, !schema.writes_off_inheritance);
    attributes.iter().map(|(k, v)| format!("{k}=\"{}\"", escape(v))).collect::<Vec<_>>().join(" ")
}

/// Escapes a value for XML. Characters XML 1.0 cannot hold at all, and U+FEFF, are left
/// out; CR, LF and TAB are written as character references, which a parser gives back as
/// they were (a raw one comes back as a space), and which is how .NET's XmlWriter writes them.
pub fn escape(v: &str) -> String {
    let mut r = String::with_capacity(v.len());
    for c in v.chars().filter(|c| is_kept(*c)) {
        match c {
            '&' => r.push_str("&amp;"),
            '<' => r.push_str("&lt;"),
            '>' => r.push_str("&gt;"),
            '"' => r.push_str("&quot;"),
            '\'' => r.push_str("&apos;"),
            '\r' => r.push_str("&#xD;"),
            '\n' => r.push_str("&#xA;"),
            '\t' => r.push_str("&#x9;"),
            c => r.push(c),
        }
    }
    r
}

/// The characters XML 1.0 allows (its Char production), U+FEFF aside.
fn is_kept(c: char) -> bool {
    matches!(c as u32, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF) && c != '\u{FEFF}'
}
