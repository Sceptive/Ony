// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Reading `.ony`. `docs/ONY_FORMAT.md` is the normative description.
//!
//! The YAML is read with granit-parser's event stream and turned into [`Value`], a tree of
//! strings, sequences and mappings and nothing else: no types, no anchors, no tags. Every scalar
//! stays the string it was written as, whatever style it was written in, so `Port: 22` reads back
//! as `"22"` exactly as the same attribute reads from `confCons.xml`.
//!
//! What this reader refuses, it refuses rather than repairing, because each one would otherwise
//! lose data without saying so: a duplicate mapping key, an anchor or alias, an explicit tag, an
//! attribute value that is not a scalar, a node key it does not know.

use std::collections::{BTreeMap, HashSet};

use granit_parser::{Event, Parser};

use crate::crypto;
use crate::keys::{Argon2Params, Kdf, KeySpec, Keys};
use crate::model::{new_id, ConfCons, Node, NodeId};
use crate::ony_serializer::{MOST_DEPTH, REVISION};
use crate::parser::{decode, kdf_iteration_count, ConfConsError, PasswordCheck};
use crate::secrets::KEEPASS_ATTRIBUTE;

/// A YAML document as `.ony` uses it.
enum Value {
    Str(String),
    /// Kept in file order, which is also how duplicate keys are caught.
    Map(Vec<(String, Value)>),
    Seq(Vec<Value>),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Value::Str(_) => "a value",
            Value::Map(_) => "a mapping",
            Value::Seq(_) => "a list",
        }
    }
}

fn bad(what: impl std::fmt::Display) -> ConfConsError {
    ConfConsError::Malformed(what.to_string())
}

/// Reads a document. `password` opens a file encrypted as a whole; the passwords inside an
/// ordinary file stay encrypted until they are used.
pub fn parse(data: &[u8], password: &str) -> Result<ConfCons, ConfConsError> {
    let text = decode(data)?;
    let root = match build(&text)? {
        Value::Map(pairs) => pairs,
        other => return Err(bad(format!("a .ony file is a mapping, and this is {}", other.kind()))),
    };

    let mut header = Header::read(root)?;
    let mut nodes = header.nodes.take();
    if header.full_file_encryption {
        // `sealed` holds a whole YAML document that carries only `nodes`, so reading it back is
        // the same work as reading a plain file.
        let sealed = header.sealed.clone().unwrap_or_default();
        let spec = header.spec();
        let inner = Keys::derive(&spec, password).and_then(|k| k.open(&sealed)).ok_or_else(|| {
            ConfConsError::PasswordRequired(PasswordCheck::Sealed { protected: header.protected.clone(), spec })
        })?;
        let within = match build(&inner)? {
            Value::Map(pairs) => pairs,
            other => return Err(bad(format!("the sealed nodes are {}, not a mapping", other.kind()))),
        };
        nodes = Some(only_nodes(within)?);
    }

    let mut doc = ConfCons::new(
        header.encryption_engine.clone(),
        header.block_cipher_mode.clone(),
        header.kdf_iterations,
        header.full_file_encryption,
        header.protected.clone(),
        header.conf_version.clone(),
    );
    doc.kdf = header.kdf;
    doc.key_salt = header.key_salt;
    let mut forest = Forest::default();
    forest.read(nodes.as_deref().unwrap_or(&[]))?;
    doc.repaired_duplicate_ids = forest.repaired_duplicate_ids;
    forest.move_into(&mut doc);
    if let Some(sealed) = header.keepass.take() {
        move_keepass_onto_connections(&mut doc, &sealed);
    }
    doc.unknown_settings = header.unknown.iter().filter_map(|key| setting_text(&text, key)).collect();
    Ok(doc)
}

/// The KeePass details a revision 2 file kept in its header, sealed: onto the connections that
/// read from KeePass, as `OnyKeePass`, where revision 1 keeps them; onto the first top-level
/// node when none does yet.
fn move_keepass_onto_connections(doc: &mut ConfCons, sealed: &str) {
    let reading: Vec<NodeId> = doc
        .all_nodes()
        .into_iter()
        .filter(|n| {
            doc.get(*n)
                .and_then(|x| x.attr("ExternalCredentialProvider"))
                .is_some_and(|p| p.eq_ignore_ascii_case("KeePassXC"))
        })
        .collect();
    let targets = if reading.is_empty() { doc.roots().iter().copied().take(1).collect() } else { reading };
    for n in targets {
        if let Some(x) = doc.get_mut(n) {
            if x.attr(KEEPASS_ATTRIBUTE).is_none_or(str::is_empty) {
                x.set_attr(KEEPASS_ATTRIBUTE, sealed);
            }
        }
    }
}

/// The lines of the top-level setting `key` as they stand in `text`: its own line and those
/// below it that are indented (or blank between them), ending with a line break. `None` when
/// it is not written plainly as `key:` at the start of a line.
fn setting_text(text: &str, key: &str) -> Option<String> {
    let mut out = String::new();
    let mut lines = text.split_inclusive('\n');
    lines.by_ref().find(|l| l.strip_prefix(key).is_some_and(|rest| rest.starts_with(':'))).map(|l| out.push_str(l))?;
    let mut pending = String::new();
    for l in lines {
        if l.trim().is_empty() {
            pending.push_str(l);
        } else if l.starts_with(' ') {
            out.push_str(&pending);
            pending.clear();
            out.push_str(l);
        } else {
            break;
        }
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

// --- The header ------------------------------------------------------------------------------

struct Header {
    keepass: Option<String>,
    /// The settings it has that this Ony does not know, by name, in file order.
    unknown: Vec<String>,
    encryption_engine: String,
    block_cipher_mode: String,
    kdf_iterations: i64,
    kdf: Kdf,
    key_salt: Option<[u8; 16]>,
    full_file_encryption: bool,
    protected: String,
    conf_version: String,
    nodes: Option<Vec<Value>>,
    sealed: Option<String>,
}

impl Header {
    fn read(root: Vec<(String, Value)>) -> Result<Header, ConfConsError> {
        let mut h = Header {
            encryption_engine: String::new(),
            block_cipher_mode: String::new(),
            kdf_iterations: 1000,
            kdf: Kdf::Pbkdf2Sha1,
            key_salt: None,
            full_file_encryption: false,
            protected: String::new(),
            conf_version: String::new(),
            nodes: None,
            sealed: None,
            keepass: None,
            unknown: Vec::new(),
        };
        let mut revision = None;
        let (mut kdf_name, mut kdf_parameters) = (None, None);
        for (key, value) in root {
            match key.as_str() {
                "ony" => revision = Some(text(&key, &value)?.to_owned()),
                "confVersion" => h.conf_version = text(&key, &value)?.to_owned(),
                "encryptionEngine" => h.encryption_engine = text(&key, &value)?.to_owned(),
                "blockCipherMode" => h.block_cipher_mode = text(&key, &value)?.to_owned(),
                // The same range mRemoteNG's count is held to, so a hand-edited file cannot
                // hand the master password a cost that takes forever to compute.
                "kdfIterations" => {
                    if let Some(n) = kdf_iteration_count(text(&key, &value)?)? {
                        h.kdf_iterations = n;
                    }
                }
                "kdf" => kdf_name = Some(text(&key, &value)?.to_owned()),
                "kdfParameters" => kdf_parameters = Some(text(&key, &value)?.to_owned()),
                "keySalt" => {
                    h.key_salt = Some(
                        KeySpec::parse_salt(text(&key, &value)?)
                            .ok_or_else(|| bad("`keySalt` is not base64 of 16 bytes"))?,
                    )
                }
                // The signature over the rest of the file, which `Document::open` checks: it
                // needs the password, and the bytes as they are on disk.
                "integrity" => {
                    text(&key, &value)?;
                }
                "fullFileEncryption" => h.full_file_encryption = text(&key, &value)? == "true",
                "protected" => h.protected = text(&key, &value)?.to_owned(),
                "nodes" => h.nodes = Some(into_list(&key, value)?),
                "sealed" => h.sealed = Some(text(&key, &value)?.to_owned()),
                // Only ever written by a test build of Ony (revision 2), which older releases
                // refuse: read so such a file opens, and moved onto its connections (see
                // `parse`), so that it is saved as revision 1 again.
                "passwordManagers" => h.keepass = keepass_of_revision_2(&key, value)?,
                // A setting a newer Ony writes: kept as it is (see `unknown_settings`), so the
                // file opens here and saving it here keeps it. Refusing it locked people out of
                // their connections with any release older than the file.
                _ => h.unknown.push(key.clone()),
            }
        }
        match revision.as_deref() {
            Some("1") => {}
            // A newer revision is read as this one: what it adds comes as settings this Ony
            // keeps without knowing them.
            Some(n) if n.parse::<u32>().is_ok_and(|n| n > 1) => {}
            Some(other) => {
                return Err(bad(format!(
                    "this file says it is .ony revision {other}; this Ony writes and reads revision {REVISION}"
                )))
            }
            None => return Err(bad("the file does not start with `ony:`, so it is not a .ony file")),
        }
        h.kdf = match kdf_name.as_deref() {
            None | Some("pbkdf2-sha1") => {
                if kdf_parameters.is_some() {
                    return Err(bad("`kdfParameters` is only for `kdf: argon2id`"));
                }
                Kdf::Pbkdf2Sha1
            }
            Some("argon2id") => {
                let text = kdf_parameters.ok_or_else(|| bad("`kdf: argon2id` needs `kdfParameters`"))?;
                let params = Argon2Params::parse(&text)
                    .ok_or_else(|| bad(format!("`kdfParameters` should read m=…,t=…,p=…, not `{text}`")))?;
                // As kdfIterations: a hand-edited file cannot make opening take forever.
                if !params.allowed() {
                    return Err(bad(format!("`kdfParameters: {text}` asks for costs Ony does not allow")));
                }
                if h.key_salt.is_none() {
                    return Err(bad("`kdf: argon2id` needs a `keySalt`"));
                }
                Kdf::Argon2id(params)
            }
            Some(other) => return Err(bad(format!("Ony does not know the key derivation `{other}`"))),
        };
        if h.nodes.is_some() && h.sealed.is_some() {
            return Err(bad("the file has both `nodes` and `sealed`, so it is unclear which holds the tree"));
        }
        if h.full_file_encryption && h.sealed.is_none() {
            return Err(bad("the file is encrypted as a whole but has no `sealed` value"));
        }
        if !h.full_file_encryption && h.sealed.is_some() {
            return Err(bad("the file has a `sealed` value but is not marked encrypted as a whole"));
        }
        Ok(h)
    }
}

impl Header {
    fn spec(&self) -> KeySpec {
        KeySpec {
            scheme: crypto::Scheme::of(&self.encryption_engine, &self.block_cipher_mode),
            kdf: self.kdf,
            iterations: self.kdf_iterations,
            key_salt: self.key_salt,
        }
    }
}

/// The `nodes` of the document inside a `sealed` value, which may hold nothing else.
fn only_nodes(within: Vec<(String, Value)>) -> Result<Vec<Value>, ConfConsError> {
    let mut nodes = None;
    for (key, value) in within {
        match key.as_str() {
            "nodes" => nodes = Some(into_list(&key, value)?),
            other => return Err(bad(format!("the sealed nodes hold an unexpected `{other}`"))),
        }
    }
    nodes.ok_or_else(|| bad("the sealed nodes have no `nodes` list"))
}

// --- The tree --------------------------------------------------------------------------------

#[derive(Default)]
struct Forest {
    nodes: Vec<(Node, Option<usize>)>,
    seen_ids: HashSet<String>,
    repaired_duplicate_ids: usize,
}

impl Forest {
    /// Depth first, in order, with an explicit stack rather than recursion, so a deeply nested
    /// file cannot overflow it. granit-parser stops well before [`MOST_DEPTH`] anyway: it allows
    /// 255 nested block collections by default and a node level costs two of them.
    fn read(&mut self, items: &[Value]) -> Result<(), ConfConsError> {
        // (the items still to read, the index of the node they belong under)
        let mut stack: Vec<(std::vec::IntoIter<&Value>, Option<usize>)> =
            vec![(items.iter().collect::<Vec<_>>().into_iter(), None)];
        while let Some((items, parent)) = stack.last_mut() {
            let parent = *parent;
            let Some(item) = items.next() else {
                stack.pop();
                continue;
            };
            let Value::Map(pairs) = item else {
                return Err(bad(format!("a node is a mapping, and this is {}", item.kind())));
            };
            let (node, children) = self.node(pairs)?;
            self.nodes.push((node, parent));
            let me = self.nodes.len() - 1;
            if let Some(children) = children {
                if stack.len() > MOST_DEPTH {
                    return Err(bad(format!("the folders are nested more than {MOST_DEPTH} deep")));
                }
                stack.push((children.iter().collect::<Vec<_>>().into_iter(), Some(me)));
            }
        }
        Ok(())
    }

    fn node<'a>(&mut self, pairs: &'a [(String, Value)]) -> Result<(Node, Option<&'a [Value]>), ConfConsError> {
        let mut attributes = BTreeMap::new();
        let mut plugin_data = None;
        let mut children = None;
        for (key, value) in pairs {
            match key.as_str() {
                "attributes" => {
                    for (k, v) in map(key, value)? {
                        attributes.insert(k.clone(), text(k, v)?.to_owned());
                    }
                }
                "pluginData" => plugin_data = Some(text(key, value)?.to_owned()),
                "children" => children = Some(list(key, value)?),
                // A node has exactly these three keys, so a mistyped `childern` is an error
                // here rather than an attribute whose value happens to be a list, which would
                // drop the whole subtree on the next save.
                other => {
                    return Err(bad(format!("a node has `attributes`, `children` and `pluginData`, not `{other}`")))
                }
            }
        }
        // Read as `true` or not-`true` everywhere, so `InheritUsername: True` read as off would
        // cut a connection off from its folder's credentials. The domain is boolean, so
        // lowercasing loses nothing. Everything else is left as the person wrote it.
        for (key, value) in attributes.iter_mut() {
            if key.starts_with("Inherit") && (value == "True" || value == "False") {
                *value = value.to_lowercase();
            }
        }
        // The first node to claim an Id keeps it; a later one gets a fresh one, or every lookup
        // by Id would land on the first of the pair.
        let mut id = attributes.get("Id").cloned().unwrap_or_else(new_id);
        if self.seen_ids.contains(&id) {
            id = new_id();
            self.repaired_duplicate_ids += 1;
        }
        self.seen_ids.insert(id.clone());
        let name = attributes.get("Name").cloned().unwrap_or_else(|| "(no name)".into());
        let container = attributes.get("Type").map(String::as_str) == Some("Container");
        let mut node = Node::new(id, name, container, attributes);
        node.plugin_data = plugin_data;
        Ok((node, children))
    }

    fn move_into(self, doc: &mut ConfCons) {
        let mut ids = Vec::with_capacity(self.nodes.len());
        for (node, parent) in self.nodes {
            let id = doc.insert(node);
            doc.place(id, parent.map(|p| ids[p]), None);
            ids.push(id);
        }
    }
}

// --- Reading the YAML ------------------------------------------------------------------------

fn text<'a>(key: &str, value: &'a Value) -> Result<&'a str, ConfConsError> {
    match value {
        Value::Str(s) => Ok(s),
        other => Err(bad(format!("`{key}` is one value, and this is {}", other.kind()))),
    }
}

fn map<'a>(key: &str, value: &'a Value) -> Result<&'a [(String, Value)], ConfConsError> {
    match value {
        Value::Map(pairs) => Ok(pairs),
        other => Err(bad(format!("`{key}` is a mapping, and this is {}", other.kind()))),
    }
}

/// The sealed `KeePassXC` value of a revision 2 `passwordManagers` mapping.
fn keepass_of_revision_2(key: &str, value: Value) -> Result<Option<String>, ConfConsError> {
    let Value::Map(pairs) = value else {
        return Err(bad(format!("`{key}` is a mapping, and this is {}", value.kind())));
    };
    let mut out = None;
    for (name, sealed) in pairs {
        let sealed = text(&name, &sealed)?;
        if name == "KeePassXC" && !sealed.is_empty() {
            out = Some(sealed.to_owned());
        }
    }
    Ok(out)
}

fn into_list(key: &str, value: Value) -> Result<Vec<Value>, ConfConsError> {
    match value {
        Value::Seq(items) => Ok(items),
        other => Err(bad(format!("`{key}` is a list, and this is {}", other.kind()))),
    }
}

fn list<'a>(key: &str, value: &'a Value) -> Result<&'a [Value], ConfConsError> {
    match value {
        Value::Seq(items) => Ok(items),
        other => Err(bad(format!("`{key}` is a list, and this is {}", other.kind()))),
    }
}

/// What a frame of the event stream is building.
enum Partial {
    Seq(Vec<Value>),
    /// The pairs so far, the keys seen (to catch a duplicate), and the key waiting for its value.
    Map(Vec<(String, Value)>, HashSet<String>, Option<String>),
}

/// The one YAML document in `text`, as a [`Value`].
fn build(text: &str) -> Result<Value, ConfConsError> {
    let mut stack: Vec<Partial> = Vec::new();
    let mut done: Option<Value> = None;
    let mut documents = 0;

    for next in Parser::new_from_str(text) {
        let (event, span) = next.map_err(|e| {
            let m = e.marker();
            bad(format!("line {}, column {}: {}", m.line(), m.col() + 1, e.info()))
        })?;
        let _ = span;
        let value = match event {
            Event::StreamStart | Event::StreamEnd | Event::DocumentEnd => continue,
            // Read and dropped. Every file Ony writes says on its first line that it does this.
            Event::Comment(..) => continue,
            Event::DocumentStart(..) => {
                documents += 1;
                if documents > 1 {
                    return Err(bad("a .ony file holds one document, and this holds more"));
                }
                continue;
            }
            // An alias can give two nodes one Id, or expand without bound, and the writer cannot
            // put it back, so a file using one would not survive being saved.
            Event::Alias(_) => return Err(bad("a .ony file does not use anchors or aliases")),
            Event::Scalar(s, _, anchor, tag) => {
                refuse_anchor_or_tag(anchor, tag.is_some())?;
                // Whatever style it was written in, it is the string it spells.
                Some(Value::Str(s.into_owned()))
            }
            Event::SequenceStart(_, anchor, tag) => {
                refuse_anchor_or_tag(anchor, tag.is_some())?;
                deepen(&stack)?;
                stack.push(Partial::Seq(Vec::new()));
                None
            }
            Event::MappingStart(_, anchor, tag) => {
                refuse_anchor_or_tag(anchor, tag.is_some())?;
                deepen(&stack)?;
                stack.push(Partial::Map(Vec::new(), HashSet::new(), None));
                None
            }
            Event::SequenceEnd => match stack.pop() {
                Some(Partial::Seq(items)) => Some(Value::Seq(items)),
                _ => return Err(bad("a list ends where none was open")),
            },
            Event::MappingEnd => match stack.pop() {
                Some(Partial::Map(pairs, _, None)) => Some(Value::Map(pairs)),
                Some(Partial::Map(..)) => return Err(bad("a mapping ends with a key that has no value")),
                _ => return Err(bad("a mapping ends where none was open")),
            },
            // granit-parser may grow events; anything Ony does not know, it does not accept.
            other => return Err(bad(format!("a .ony file has nothing like {other:?} in it"))),
        };
        if let Some(value) = value {
            place(&mut stack, &mut done, value)?;
        }
    }
    done.ok_or_else(|| bad("the file is empty"))
}

fn refuse_anchor_or_tag(anchor: usize, tagged: bool) -> Result<(), ConfConsError> {
    if anchor != 0 {
        return Err(bad("a .ony file does not use anchors or aliases"));
    }
    if tagged {
        return Err(bad("a .ony file does not use tags: every value is read as text"));
    }
    Ok(())
}

fn deepen(stack: &[Partial]) -> Result<(), ConfConsError> {
    if stack.len() >= MOST_DEPTH {
        return Err(bad(format!("the file is nested more than {MOST_DEPTH} deep")));
    }
    Ok(())
}

/// Puts a finished value where it belongs: a key or a value of the mapping above it, an item of
/// the list above it, or the document itself.
fn place(stack: &mut [Partial], done: &mut Option<Value>, value: Value) -> Result<(), ConfConsError> {
    match stack.last_mut() {
        Some(Partial::Seq(items)) => items.push(value),
        Some(Partial::Map(pairs, seen, pending)) => match pending.take() {
            Some(key) => pairs.push((key, value)),
            None => match value {
                Value::Str(key) => {
                    // The later value does not win: an edit must not disappear into a file that
                    // still reads as valid.
                    if !seen.insert(key.clone()) {
                        return Err(bad(format!("`{key}` is given twice in the same mapping")));
                    }
                    *pending = Some(key);
                }
                other => return Err(bad(format!("a key is one word, and this is {}", other.kind()))),
            },
        },
        None => {
            if done.is_some() {
                return Err(bad("a .ony file holds one document, and this holds more"));
            }
            *done = Some(value);
        }
    }
    Ok(())
}
