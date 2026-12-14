// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SSH and SFTP for Ony: the commands to run, logging on with a key or an agent, and
//! the askpass broker that answers ssh's prompts. Runs the system's OpenSSH; no SSH protocol
//! code of its own.

pub mod askpass;
pub mod auth;
pub mod command;
pub mod exec;
pub mod host_keys;
pub mod import;
pub mod session;
pub mod tunnel;

pub use askpass::{Broker, PasswordQueue, Prompt};
pub use auth::SshAuth;
pub use command::{CommandError, Endpoint, Environment, Launch};
