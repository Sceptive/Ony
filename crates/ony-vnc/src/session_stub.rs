// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Where the VNC engine is not built: a session that never starts.

use std::sync::Arc;

use crate::{Config, FrameSlot, Handler, StartError};

pub struct Session {
    frames: Arc<FrameSlot>,
}

pub fn set_diagnostic_logging(_enabled: bool, _dir: &std::path::Path) {}

impl Session {
    pub fn start(_config: &Config, _handler: Arc<dyn Handler>) -> Result<Session, StartError> {
        Err(StartError::Unsupported)
    }
    pub fn frames(&self) -> &Arc<FrameSlot> {
        &self.frames
    }
    pub fn pointer(&self, _x: i32, _y: i32, _mask: i32) {}
    pub fn key(&self, _keysym: u32, _down: bool) {}
    pub fn clipboard(&self, _text: &str) {}
    pub fn stop(&self) {}
}
