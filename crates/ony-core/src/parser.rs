// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's ConfConsParser.swift, Copyright (c) 2026 Razvan Cremenescu.

//! Reading `confCons.xml`, ConfVersion 2.x, and the whole-file blob of mRemoteNG 1.75.
//!
//! Values come out the way Apple's XMLParser (libxml2) gave them to mRemoteNXT, so both
//! apps see the same document: in attributes, a literal tab or line break becomes a space
//! while `&#x9;`, `&#xA;` and `&#xD;` stay what they are; in text, CR LF becomes LF.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::crypto::{self, KDF_ITERATIONS_RANGE};
use crate::model::{new_id, ConfCons, Node, NodeId};

/// What went wrong reading a connection file, in either format Ony reads. Both readers
/// report through this one enum, because `Document::open` returns it and the app renders it
/// through a single path; the message in `Malformed` is the reader's own and names what that
/// format calls things, so it must not say "XML" or "YAML" from here.
#[derive(Debug, thiserror::Error)]
pub enum ConfConsError {
    #[error("the file is not a connection file Ony can read: {0}")]
    Malformed(String),
    #[error("the file has no Connections element")]
    NoRootElement,
    /// The whole file is encrypted and the password tried does not open it.
    #[error("the file needs its master password")]
    PasswordRequired(PasswordCheck),
    /// The root's KdfIterations is a number outside the range keys can be derived with,
    /// given as the file has it, trimmed.
    #[error("KdfIterations {0} is outside 1 to 50000")]
    KdfIterationsOutOfRange(String),
}

/// What a candidate master password has to open, for a file encrypted as a whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordCheck {
    /// The root `Protected` value of a file in the current schemes, and how its keys are made.
    Sealed { protected: String, spec: crate::keys::KeySpec },
    /// The root `Protected` value of a file from mRemoteNG 1.75 or older.
    LegacySealed { protected: String },
    /// A whole file encrypted by mRemoteNG 1.75 or older: one legacy blob, no XML.
    LegacyFile { blob: String },
}

impl PasswordCheck {
    pub fn accepts(&self, password: &str) -> bool {
        match self {
            PasswordCheck::Sealed { protected, spec } => {
                crate::keys::Keys::derive(spec, password).and_then(|k| k.open(protected)).is_some()
            }
            PasswordCheck::LegacySealed { protected } => crypto::legacy_password_is_correct(protected, password),
            PasswordCheck::LegacyFile { blob } => open_legacy_file(blob, password).is_some(),
        }
    }
}

/// Reads a document. `password` opens a file encrypted as a whole; the passwords inside an
/// ordinary file stay encrypted until they are used.
pub fn parse(data: &[u8], password: &str) -> Result<ConfCons, ConfConsError> {
    let mut text = decode(data)?;
    let legacy_blob = legacy_file_blob(data);
    if let Some(blob) = &legacy_blob {
        text = open_legacy_file(blob, password)
            .ok_or_else(|| ConfConsError::PasswordRequired(PasswordCheck::LegacyFile { blob: blob.clone() }))?;
    }
    let header = Collector::run(&text)?;
    let mut doc = ConfCons::new(
        header.encryption_engine.clone(),
        header.block_cipher_mode.clone(),
        header.kdf_iterations,
        header.full_file_encryption,
        header.protected.clone(),
        header.conf_version.clone(),
    );
    let mut content = header;
    if content.full_file_encryption {
        // Everything between the root's tags is one encrypted blob of the nodes, parsed on
        // its own inside a bare root; the root's attributes stay the file's.
        let blob = content.root_text.trim();
        if !blob.is_empty() {
            let inner = crypto::decrypt(blob, password, content.kdf_iterations).ok_or_else(|| {
                ConfConsError::PasswordRequired(PasswordCheck::Sealed {
                    protected: content.protected.clone(),
                    spec: crate::keys::KeySpec {
                        scheme: crypto::Scheme::AesGcm,
                        kdf: crate::keys::Kdf::Pbkdf2Sha1,
                        iterations: content.kdf_iterations,
                        key_salt: None,
                    },
                })
            })?;
            let wrapped = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><mrng:Connections xmlns:mrng=\"http://mremoteng.org\">{inner}</mrng:Connections>"
            );
            content = Collector::run(&wrapped)?;
        }
    }
    doc.repaired_duplicate_ids = content.repaired_duplicate_ids;
    content.move_into(&mut doc);
    // Kept encrypted as a whole when it is saved, in the current scheme, as was asked for.
    if legacy_blob.is_some() {
        doc.full_file_encryption = true;
    }
    Ok(doc)
}

/// The XML inside a whole-file legacy blob, or `None` when `password` does not open it.
pub fn open_legacy_file(blob: &str, password: &str) -> Option<String> {
    let xml = crypto::legacy_decrypt(blob, password)?;
    // A wrong password whose padding happens to come out valid gives garbage, not XML.
    xml.trim().starts_with('<').then_some(xml)
}

/// The blob, when `data` is a whole file mRemoteNG 1.75 or older encrypted: base64 and
/// nothing else, where XML would start with "<".
pub fn legacy_file_blob(data: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(data).ok()?;
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text).trim();
    let base64 = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=') || c.is_whitespace();
    (!text.is_empty() && text.chars().all(base64)).then(|| text.to_owned())
}

/// A KdfIterations value read as mRemoteNG reads it, with .NET's `int.Parse`: white space
/// around it and a sign in front are allowed. `Ok(None)` when it is not a number, which
/// keeps the default of 1,000; a number outside the range is an error.
pub fn kdf_iteration_count(text: &str) -> Result<Option<i64>, ConfConsError> {
    let number = text.trim_matches([' ', '\t', '\n', '\r', '\u{0B}', '\u{0C}']);
    let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(None);
    }
    match number.parse::<i64>() {
        Ok(count) if KDF_ITERATIONS_RANGE.contains(&count) => Ok(Some(count)),
        _ => Err(ConfConsError::KdfIterationsOutOfRange(number.to_owned())),
    }
}

/// The file's text: UTF-8, or UTF-16 with a byte order mark, as XMLParser reads them.
pub(crate) fn decode(data: &[u8]) -> Result<String, ConfConsError> {
    let utf16 = |bytes: &[u8], le: bool| {
        // An odd trailing byte is ignored, as before.
        let units =
            bytes.as_chunks::<2>().0.iter().map(|&p| if le { u16::from_le_bytes(p) } else { u16::from_be_bytes(p) });
        char::decode_utf16(units).collect::<Result<String, _>>()
    };
    let decoded = match data {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true).ok(),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false).ok(),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        _ => String::from_utf8(data.to_vec()).ok(),
    };
    decoded.ok_or_else(|| ConfConsError::Malformed("the text is not valid UTF-8 or UTF-16".into()))
}

/// One pass over a document's XML.
struct Collector {
    encryption_engine: String,
    block_cipher_mode: String,
    kdf_iterations: i64,
    full_file_encryption: bool,
    protected: String,
    conf_version: String,
    found_root: bool,
    in_root: bool,
    root_text: String,
    plugin_text: Option<String>,
    seen_ids: HashSet<String>,
    repaired_duplicate_ids: usize,
    /// The nodes, with parents and order kept as indices into this list.
    nodes: Vec<(Node, Option<usize>)>,
    stack: Vec<usize>,
}

impl Collector {
    fn run(text: &str) -> Result<Collector, ConfConsError> {
        let mut c = Collector {
            encryption_engine: "AES".into(),
            block_cipher_mode: "GCM".into(),
            kdf_iterations: 1000,
            full_file_encryption: false,
            protected: String::new(),
            conf_version: String::new(),
            found_root: false,
            in_root: false,
            root_text: String::new(),
            plugin_text: None,
            seen_ids: HashSet::new(),
            repaired_duplicate_ids: 0,
            nodes: Vec::new(),
            stack: Vec::new(),
        };
        let malformed = |e: &dyn std::fmt::Display| ConfConsError::Malformed(e.to_string());
        // A character XML 1.0 does not allow (a NUL, most control characters) makes the
        // document not well-formed, and XMLParser refused such a file; accepting it here would
        // open files mRemoteNXT cannot, and a save would silently drop the character.
        if let Some(c) = text.chars().find(|c| !is_xml_char(*c)) {
            return Err(malformed(&format!("character U+{:04X} is not allowed in XML", c as u32)));
        }
        let mut reader = Reader::from_str(text);
        let mut open = 0usize;
        let mut root_done = false;
        loop {
            let event = reader.read_event().map_err(|e| malformed(&e))?;
            match event {
                Event::Start(e) => {
                    if root_done {
                        return Err(malformed(&"content after the root element"));
                    }
                    open += 1;
                    c.start(&e)?;
                }
                Event::Empty(e) => {
                    if root_done {
                        return Err(malformed(&"content after the root element"));
                    }
                    c.start(&e)?;
                    c.end(e.name().as_ref());
                    root_done = open == 0;
                }
                Event::End(e) => {
                    open = open.checked_sub(1).ok_or_else(|| malformed(&"an end tag with nothing open"))?;
                    c.end(e.name().as_ref());
                    root_done = open == 0;
                }
                Event::Text(t) => {
                    let raw = std::str::from_utf8(&t).map_err(|e| malformed(&e))?;
                    if open == 0 {
                        if !raw.trim().is_empty() {
                            return Err(malformed(&"text outside the root element"));
                        }
                        continue;
                    }
                    let value = unescape(&normalize_line_ends(raw))?;
                    c.text(&value);
                }
                // XMLParser hands CDATA to a delegate method mRemoteNXT never implemented.
                Event::CData(_) if open == 0 => return Err(malformed(&"CDATA outside the root element")),
                Event::Eof => break,
                _ => {}
            }
        }
        if open != 0 {
            return Err(malformed(&"the file ends inside an element"));
        }
        if !c.found_root {
            return Err(ConfConsError::NoRootElement);
        }
        Ok(c)
    }

    fn start(&mut self, e: &BytesStart) -> Result<(), ConfConsError> {
        let attributes = attributes(e)?;
        match e.name().as_ref() {
            b"mrng:Connections" | b"Connections" => {
                self.found_root = true;
                self.in_root = true;
                if let Some(v) = attributes.get("EncryptionEngine") {
                    self.encryption_engine = v.clone();
                }
                if let Some(v) = attributes.get("BlockCipherMode") {
                    self.block_cipher_mode = v.clone();
                }
                if let Some(count) = kdf_iteration_count(attributes.get("KdfIterations").map_or("", String::as_str))? {
                    self.kdf_iterations = count;
                }
                self.full_file_encryption =
                    attributes.get("FullFileEncryption").is_some_and(|v| v.to_lowercase() == "true");
                self.protected = attributes.get("Protected").cloned().unwrap_or_default();
                self.conf_version = attributes.get("ConfVersion").cloned().unwrap_or_default();
            }
            b"PluginData" => self.plugin_text = Some(String::new()),
            b"Node" => self.node(attributes),
            _ => {}
        }
        Ok(())
    }

    fn node(&mut self, mut attributes: BTreeMap<String, String>) {
        // mRemoteNG before 1.76 wrote .NET's "True"/"False"; everything compares with the
        // lowercase the newer ones write, and an inheritance flag read as off would cut a
        // connection off from its folder's credentials.
        for v in attributes.values_mut() {
            if v == "True" || v == "False" {
                *v = v.to_lowercase();
            }
        }
        // The first node to claim an Id keeps it; a later one gets a fresh one, or every
        // lookup by Id would land on the first of the pair.
        let mut id = attributes.get("Id").cloned().unwrap_or_else(new_id);
        if self.seen_ids.contains(&id) {
            id = new_id();
            self.repaired_duplicate_ids += 1;
        }
        self.seen_ids.insert(id.clone());
        let name = attributes.get("Name").cloned().unwrap_or_else(|| "(no name)".into());
        let container = attributes.get("Type").map(String::as_str) == Some("Container");
        let node = Node::new(id, name, container, attributes);
        self.nodes.push((node, self.stack.last().copied()));
        self.stack.push(self.nodes.len() - 1);
    }

    fn text(&mut self, s: &str) {
        if let Some(p) = self.plugin_text.as_mut() {
            p.push_str(s);
        } else if self.in_root && self.stack.is_empty() {
            self.root_text.push_str(s);
        }
    }

    fn end(&mut self, name: &[u8]) {
        match name {
            b"mrng:Connections" | b"Connections" => self.in_root = false,
            b"PluginData" => {
                let text = self.plugin_text.take();
                if let Some(&top) = self.stack.last() {
                    self.nodes[top].0.plugin_data = text;
                }
            }
            b"Node" => {
                self.stack.pop();
            }
            _ => {}
        }
    }

    fn move_into(self, doc: &mut ConfCons) {
        let mut ids: Vec<NodeId> = Vec::with_capacity(self.nodes.len());
        for (node, parent) in self.nodes {
            let id = doc.insert(node);
            doc.place(id, parent.map(|p| ids[p]), None);
            ids.push(id);
        }
    }
}

fn attributes(e: &BytesStart) -> Result<BTreeMap<String, String>, ConfConsError> {
    let mut out = BTreeMap::new();
    for attr in e.attributes() {
        let attr = attr.map_err(|e| ConfConsError::Malformed(e.to_string()))?;
        let key =
            std::str::from_utf8(attr.key.as_ref()).map_err(|e| ConfConsError::Malformed(e.to_string()))?.to_owned();
        let raw = std::str::from_utf8(&attr.value).map_err(|e| ConfConsError::Malformed(e.to_string()))?;
        if raw.contains('<') {
            return Err(ConfConsError::Malformed("a < inside an attribute value".into()));
        }
        // XML attribute-value normalisation: literal white space becomes a space before
        // references are expanded, so `&#xA;` survives and a raw line break does not.
        let normalized = normalize_line_ends(raw).replace(['\t', '\n'], " ");
        out.insert(key, unescape(&normalized)?);
    }
    Ok(out)
}

/// XML 1.0's Char production.
fn is_xml_char(c: char) -> bool {
    matches!(c as u32, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
}

fn normalize_line_ends(s: &str) -> Cow<'_, str> {
    if s.contains('\r') {
        Cow::Owned(s.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(s)
    }
}

/// Expands entity and character references. A reference to a character XML does not allow
/// (`&#x1;`, `&#xFFFF;`) is an error, as it is to libxml2.
fn unescape(s: &str) -> Result<String, ConfConsError> {
    let value =
        quick_xml::escape::unescape(s).map(Cow::into_owned).map_err(|e| ConfConsError::Malformed(e.to_string()))?;
    if let Some(c) = value.chars().find(|c| !is_xml_char(*c)) {
        return Err(ConfConsError::Malformed(format!("a reference to U+{:04X}, which XML does not allow", c as u32)));
    }
    // A save drops U+FEFF (see serializer::escape), so it is dropped here too: the repairs
    // made while reading (lowercase True/False, unique Ids) have to see the value that will be
    // written, or the next open repairs it again: "Fa\u{FEFF}lse" saved as "False", or an Id
    // with a U+FEFF in it saved as a copy of another node's Id.
    Ok(if value.contains('\u{FEFF}') { value.replace('\u{FEFF}', "") } else { value })
}
