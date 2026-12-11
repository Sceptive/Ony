// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Which of the two file formats a file is in, and which Ony may write over it.
//!
//! Ony reads `confCons.xml` and `.ony`, and writes only `.ony` (`docs/ONY_FORMAT.md`). An
//! imported `confCons.xml` is never written to: opening one converts it to `.ony` beside it and
//! leaves the original exactly as it was, so mRemoteNG keeps working on its own file.

use crate::model::ConfCons;
use crate::parser::{self, ConfConsError};
use crate::{ony_parser, ony_serializer, serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// mRemoteNG's `confCons.xml`. Ony reads it and never writes it.
    Xml,
    /// Ony's own `.ony`.
    Ony,
}

impl Format {
    /// Which format `data` is in, read from the bytes and never from a file name, because files
    /// get renamed and because the file picker Ony uses cannot filter by extension anyway.
    ///
    /// A `.ony` file begins with `ony:`, which holds a colon and so can never be read as base64,
    /// and a sealed `.ony` still has its header in clear, so neither can be taken for XML.
    pub fn detect(data: &[u8]) -> Format {
        if parser::legacy_file_blob(data).is_some() {
            return Format::Xml;
        }
        let text = std::str::from_utf8(data).unwrap_or_default();
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        match text.trim_start().as_bytes().first() {
            Some(b'<') => Format::Xml,
            // UTF-16 shows up as a NUL beside the first character; only XML ever came that way.
            Some(0) => Format::Xml,
            _ => Format::Ony,
        }
    }

    /// The format a file name suggests. A hint for naming a new file, never for reading one.
    pub fn of_extension(extension: &str) -> Format {
        if extension.eq_ignore_ascii_case(ony_extension()) {
            Format::Ony
        } else {
            Format::Xml
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Xml => "xml",
            Format::Ony => "ony",
        }
    }
}

fn ony_extension() -> &'static str {
    Format::Ony.extension()
}

/// Reads either format, whichever `data` is in.
pub fn read(data: &[u8], password: &str) -> Result<ConfCons, ConfConsError> {
    match Format::detect(data) {
        Format::Xml => parser::parse(data, password),
        Format::Ony => ony_parser::parse(data, password),
    }
}

/// Writes `doc` as `.ony`, which is the only format Ony writes.
pub fn write(doc: &ConfCons, password: &str) -> Result<String, serializer::SerializeError> {
    ony_serializer::serialize(doc, password)
}

/// Ony refused to write over a file because it would change its format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("that file is {} and this would write {} over it", .existing.name(), .writing.name())]
pub struct Refusal {
    pub existing: Format,
    pub writing: Format,
}

impl Format {
    fn name(self) -> &'static str {
        match self {
            Format::Xml => "a confCons.xml imported into Ony",
            Format::Ony => "an Ony file",
        }
    }
}

/// Whether Ony may write `text` over a file that currently holds `existing`.
///
/// The rule is symmetric: a file never changes format under Ony's hand. One way round it is the
/// requirement -- an imported `confCons.xml` is left as it is -- and the other keeps a native
/// file from being turned back into XML. `None` means there is no file there yet, which is
/// always allowed.
///
/// It reads the destination's bytes rather than its name on purpose: that is what catches a
/// `confCons.xml` someone has renamed to `connections.ony`, which a check on the extension
/// would wave through.
pub fn writable_destination(existing: Option<&[u8]>, text: &str) -> Result<(), Refusal> {
    let Some(existing) = existing.filter(|e| !e.is_empty()) else { return Ok(()) };
    let there = Format::detect(existing);
    let writing = Format::detect(text.as_bytes());
    if there == writing {
        Ok(())
    } else {
        Err(Refusal { existing: there, writing })
    }
}
