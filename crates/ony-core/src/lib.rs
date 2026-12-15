// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Ony's connection file: its tree, its encryption, and Ony's master-password rules.
//!
//! Two formats carry the same tree. Ony reads both and writes only its own: `.ony`, which is
//! YAML (`docs/ONY_FORMAT.md`), and mRemoteNG's `confCons.xml`, which it reads so a file can be
//! brought in and which it never writes over. [`format`] tells them apart.
//!
//! The app goes through [`Document`]. [`parser`]/[`serializer`] and
//! [`ony_parser`]/[`ony_serializer`] are the raw formats, for tools and tests.

pub mod crypto;
pub mod document;
pub mod format;
pub mod keys;
pub mod master_password;
pub mod model;
pub mod ony_parser;
pub mod ony_serializer;
pub mod parser;
pub mod quick_connect;
mod schema;
pub mod secrets;
pub mod serializer;
pub mod ssh_config;
pub mod vnc;
mod yaml;

pub use document::{Document, Opened, ReadOnlyReason, SaveError};
pub use format::Format;
pub use model::{ConfCons, Node, NodeId, SortBy, SortOrder};
pub use parser::{ConfConsError, PasswordCheck};
