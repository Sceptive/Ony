// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Ony's connection file: mRemoteNG's `confCons.xml`, read and written so that mRemoteNG
//! and mRemoteNXT open what Ony saves, its encryption, and Ony's master-password rules.
//!
//! The app goes through [`Document`]. [`parser`] and [`serializer`] are the raw format, for
//! tools and tests.

pub mod crypto;
pub mod document;
pub mod master_password;
pub mod model;
pub mod parser;
pub mod quick_connect;
mod schema;
pub mod secrets;
pub mod serializer;

pub use document::{Document, Opened, ReadOnlyReason, SaveError};
pub use model::{ConfCons, Node, NodeId, SortBy, SortOrder};
pub use parser::{ConfConsError, PasswordCheck};
