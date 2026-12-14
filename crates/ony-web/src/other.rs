// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Where Ony has no web view yet (Linux): the same interface, with no web view to
//! make, so the tab says so.

use std::convert::Infallible;
use std::ffi::c_void;
use std::ptr::NonNull;

use crate::{Logon, Storage};

pub enum Event {
    Started,
    Changed,
    Failed(String),
    Certificate(CertificateQuestion),
    Key(usize),
}

pub struct CertificateQuestion {
    pub host: String,
    pub fingerprint: String,
}

impl CertificateQuestion {
    pub fn answer(self, _accept: bool) {}
}

pub struct WebView(Infallible);

impl WebView {
    pub fn new(_url: &str, _logon: Logon, _storage: Storage, _events: impl Fn(Event) + 'static) -> Option<WebView> {
        None
    }
    pub fn ns_view(&self) -> NonNull<c_void> {
        match self.0 {}
    }
    pub fn set_logon(&self, _logon: Logon) {
        match self.0 {}
    }
    pub fn load(&self, _url: &str) {
        match self.0 {}
    }
    pub fn back(&self) {
        match self.0 {}
    }
    pub fn forward(&self) {
        match self.0 {}
    }
    pub fn reload(&self) {
        match self.0 {}
    }
    pub fn stop(&self) {
        match self.0 {}
    }
    pub fn can_go_back(&self) -> bool {
        match self.0 {}
    }
    pub fn can_go_forward(&self) -> bool {
        match self.0 {}
    }
    pub fn is_loading(&self) -> bool {
        match self.0 {}
    }
    pub fn url(&self) -> Option<String> {
        match self.0 {}
    }
    pub fn title(&self) -> Option<String> {
        match self.0 {}
    }
    pub fn evaluate(&self, _script: &str, _done: impl FnOnce(Option<String>) + 'static) {
        match self.0 {}
    }
}
