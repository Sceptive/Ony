// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Writing `.ony`: the same tree as `confCons.xml`, as YAML. `docs/ONY_FORMAT.md` is the
//! normative description.
//!
//! This is the raw writer. The app saves through `Document::save`, which adds Ony's rule that a
//! file is never written under mRemoteNG's default password.

use crate::crypto::DEFAULT_PASSWORD;
use crate::keys::{Kdf, KeySpec, Keys};
use crate::model::{ConfCons, NodeId};
use crate::schema::{self, Schema};
use crate::serializer::SerializeError;
use crate::yaml::scalar;

/// The newest format revision, the file's first key. A file is written as revision 1 unless it
/// holds something revision 1 does not have (`passwordManagers`), so a file that does not use
/// them still opens in an Ony that reads revision 1 only.
pub const REVISION: u32 = 2;

/// The deepest tree this writer will put in a file. A document nested deeper than the reader
/// accepts would save and then not open, so the writer refuses it instead. The reader's real
/// limit is lower: granit-parser allows 255 nested block collections by default, and a node
/// level costs two of them.
pub(crate) const MOST_DEPTH: usize = 512;

/// The first line of every file Ony writes. Comments are read and dropped, so a file that holds
/// any says so before it loses them.
const BANNER: &str = "# Written by Ony. Comments and formatting are not preserved when Ony saves.\n";

/// Writes a document. `password` encrypts the nodes when the document uses whole-file
/// encryption, and is unused otherwise. Not signed: `Document::save` adds the `integrity`
/// line, with keys it made once.
pub fn serialize(doc: &ConfCons, password: &str) -> Result<String, SerializeError> {
    if doc.full_file_encryption && password == DEFAULT_PASSWORD {
        return Err(SerializeError::DefaultPasswordRefused);
    }
    if !doc.full_file_encryption {
        return write(doc, None);
    }
    let keys = Keys::derive(&doc.key_spec(), password).ok_or(SerializeError::EncryptionFailed)?;
    write(doc, Some(&keys))
}

/// [`serialize`] with the file's keys already made.
pub fn serialize_with(doc: &ConfCons, keys: &Keys) -> Result<String, SerializeError> {
    write(doc, Some(keys))
}

fn write(doc: &ConfCons, keys: Option<&Keys>) -> Result<String, SerializeError> {
    // No substituting 2.6 for an empty version, which is what the XML writer does: here the
    // field is written as it stands, or a confCons.xml with no ConfVersion would come back from
    // a save as 2.6. schema() falls back on its own for a version it does not know.
    let schema = schema::schema(&doc.conf_version);
    let nodes = nodes_block(doc, &schema)?;

    let mut s = String::with_capacity(nodes.len() + 512);
    s.push_str(BANNER);
    let revision = if doc.password_managers.is_empty() { 1 } else { REVISION };
    s.push_str(&format!("ony: {revision}\n"));
    s.push_str(&format!("confVersion: {}\n", scalar(&doc.conf_version)));
    s.push_str(&format!("encryptionEngine: {}\n", scalar(&doc.encryption_engine)));
    s.push_str(&format!("blockCipherMode: {}\n", scalar(&doc.block_cipher_mode)));
    s.push_str(&format!("kdfIterations: {}\n", doc.kdf_iterations));
    if let Kdf::Argon2id(params) = doc.kdf {
        s.push_str("kdf: argon2id\n");
        s.push_str(&format!("kdfParameters: {params}\n"));
    }
    if let Some(salt) = &doc.key_salt {
        s.push_str(&format!("keySalt: {}\n", KeySpec::salt_text(salt)));
    }
    s.push_str(&format!("fullFileEncryption: {}\n", doc.full_file_encryption));
    s.push_str(&format!("protected: {}\n", scalar(&doc.protected)));
    if !doc.password_managers.is_empty() {
        s.push_str("passwordManagers:\n");
        for (name, sealed) in &doc.password_managers {
            s.push_str(&format!("  {}: {}\n", scalar(name), scalar(sealed)));
        }
    }
    if doc.full_file_encryption {
        // The plaintext is a whole YAML document holding only `nodes`, so reading it back is the
        // same work as reading a plain file. It is YAML, so it is not interchangeable with the
        // blob in a whole-file-encrypted confCons.xml, whose plaintext is XML.
        let plain = nodes_document(&nodes);
        let sealed =
            keys.ok_or(SerializeError::EncryptionFailed)?.seal(&plain).ok_or(SerializeError::EncryptionFailed)?;
        s.push_str(&format!("sealed: {}\n", scalar(&sealed)));
    } else {
        s.push_str(&nodes_document(&nodes));
    }
    Ok(s)
}

/// `nodes:` and its block, which is what whole-file encryption seals.
pub(crate) fn nodes_document(block: &str) -> String {
    if block.is_empty() {
        "nodes: []\n".to_owned()
    } else {
        format!("nodes:\n{block}")
    }
}

/// The sequence items under `nodes:`.
///
/// Depth first, in order, with an explicit stack: YAML's structure is its indentation, so writing
/// the tree in pre-order with the right indentation is the whole job, and a tree deep enough to
/// overflow a recursive writer cannot reach one that has no stack to overflow.
fn nodes_block(doc: &ConfCons, schema: &Schema) -> Result<String, SerializeError> {
    let mut s = String::new();
    let mut stack: Vec<(NodeId, usize)> = doc.roots().iter().rev().map(|&r| (r, 0)).collect();
    while let Some((id, depth)) = stack.pop() {
        if depth > MOST_DEPTH {
            return Err(SerializeError::TooDeep);
        }
        let Some(node) = doc.get(id) else { continue };
        // A node costs four spaces per level: two for `children:` and two for its own `- `.
        let item = " ".repeat(2 + 4 * depth);
        let key = " ".repeat(4 + 4 * depth);
        let attribute = " ".repeat(6 + 4 * depth);

        let attributes = schema::ordered(&node.attributes, schema, false);
        if attributes.is_empty() {
            s.push_str(&format!("{item}- attributes: {{}}\n"));
        } else {
            s.push_str(&format!("{item}- attributes:\n"));
            for (k, v) in attributes {
                s.push_str(&format!("{attribute}{}: {}\n", scalar(k), scalar(v)));
            }
        }
        if let Some(plugin) = &node.plugin_data {
            s.push_str(&format!("{key}pluginData: {}\n", scalar(plugin)));
        }
        let children = doc.children(id);
        if !children.is_empty() {
            s.push_str(&format!("{key}children:\n"));
            for &child in children.iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }
    Ok(s)
}
