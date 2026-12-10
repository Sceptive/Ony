// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Where the RDP engine is not built yet (Linux, Windows): a session that never starts, so
//! the interface compiles the same everywhere and says why.

use std::sync::Arc;

use crate::keys::{Action, SpecialKey};
use crate::types::*;
use crate::Config;

pub struct Session {
    frames: Arc<FrameSlot>,
}

pub fn init_crypto(_modules_dir: Option<&std::path::Path>) {}

pub fn set_diagnostic_logging(_enabled: bool, _dir: &std::path::Path) {}

#[allow(unused_variables)]
impl Session {
    pub fn start(config: &Config, handler: Arc<dyn Handler>) -> Result<Session, StartError> {
        Err(StartError::Unsupported)
    }
    pub fn frames(&self) -> &Arc<FrameSlot> {
        &self.frames
    }
    pub fn mouse_move(&self, x: i32, y: i32) {}
    pub fn mouse_button(&self, button: i32, down: bool, x: i32, y: i32) {}
    pub fn scroll(&self, steps: i32, x: i32, y: i32) {}
    pub fn key_unicode(&self, unit: u16, down: bool) {}
    pub fn key_special(&self, key: SpecialKey, down: bool) {}
    pub fn key_scancode(&self, code: u8, extended: bool, down: bool) {}
    pub fn send(&self, actions: &[Action]) {}
    pub fn ctrl_alt_del(&self) {}
    pub fn resize(&self, width: u32, height: u32, scale_percent: u32) {}
    pub fn announce_clipboard(&self, text: bool, image: bool) -> bool {
        false
    }
    pub fn provide_clipboard(&self, data: Option<&[u8]>) {}
    pub fn stats(&self) -> Option<Stats> {
        None
    }
    pub fn stop(&self) {}
}
