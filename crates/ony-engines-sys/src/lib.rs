// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The C interface of `c/rdp/RDPCore.h` (and, in [`vnc`], of `c/vnc/VNCCore.h`), by hand:
//! the headers are small and plain C, and writing them out keeps libclang out of the build.
//! Every type and order here follows the header; change both together.
//!
//! On macOS, Linux and Windows. The safe interfaces are `ony-rdp` and `ony-vnc`.

#![allow(non_camel_case_types)]
#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use std::ffi::{c_char, c_int, c_void};

/// `RDPCore *`, opaque.
#[repr(C)]
pub struct RDPCore {
    _private: [u8; 0],
}

/// One entry of the file list the remote put on its clipboard.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RDPCoreRemoteFile {
    pub name: [u16; 260],
    pub is_directory: bool,
    pub has_size: bool,
    pub size: u64,
    pub has_write_time: bool,
    pub write_time: u64,
}

pub type Ctx = *mut c_void;

/// `RDPCoreCallbacks`: every member optional (NULL).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RDPCoreCallbacks {
    pub on_connected: Option<unsafe extern "C" fn(Ctx, c_int, c_int)>,
    pub on_image: Option<unsafe extern "C" fn(Ctx, *const u8, c_int, c_int, c_int)>,
    pub on_disconnected: Option<unsafe extern "C" fn(Ctx, *const c_char, *const c_char)>,
    pub on_reconnecting: Option<unsafe extern "C" fn(Ctx, c_int)>,
    pub on_clipboard_remote_formats: Option<unsafe extern "C" fn(Ctx, bool, bool)>,
    pub on_clipboard_remote_data: Option<unsafe extern "C" fn(Ctx, u32, *const u8, u32)>,
    pub on_clipboard_data_requested: Option<unsafe extern "C" fn(Ctx, u32)>,
    pub on_clipboard_files_requested: Option<unsafe extern "C" fn(Ctx)>,
    pub on_clipboard_remote_files: Option<unsafe extern "C" fn(Ctx, *const RDPCoreRemoteFile, u32, u32)>,
    pub on_clipboard_file_contents: Option<unsafe extern "C" fn(Ctx, u32, bool, *const u8, u32)>,
    pub on_clipboard_channel_closed: Option<unsafe extern "C" fn(Ctx)>,
    pub on_legacy_graphics_suggested: Option<unsafe extern "C" fn(Ctx)>,
    pub on_cursor_shape: Option<unsafe extern "C" fn(Ctx, *const u8, c_int, c_int, c_int, c_int)>,
    pub on_cursor_hidden: Option<unsafe extern "C" fn(Ctx)>,
    pub on_cursor_default: Option<unsafe extern "C" fn(Ctx)>,
    pub on_gateway_message: Option<unsafe extern "C" fn(Ctx, bool, *const c_char) -> bool>,
    pub on_verify_certificate: Option<unsafe extern "C" fn(Ctx, *const c_char, *const c_char, u16, u32) -> bool>,
}

pub const RDPCORE_CERT_GATEWAY: u32 = 0x20;
pub const RDPCORE_CERT_REDIRECT: u32 = 0x10;

pub const RDPCORE_KEY_ENTER: c_int = 1;
pub const RDPCORE_KEY_BACKSPACE: c_int = 2;
pub const RDPCORE_KEY_TAB: c_int = 3;
pub const RDPCORE_KEY_ESCAPE: c_int = 4;
pub const RDPCORE_KEY_SPACE: c_int = 5;
pub const RDPCORE_KEY_UP: c_int = 6;
pub const RDPCORE_KEY_DOWN: c_int = 7;
pub const RDPCORE_KEY_LEFT: c_int = 8;
pub const RDPCORE_KEY_RIGHT: c_int = 9;
pub const RDPCORE_KEY_DELETE: c_int = 10;
pub const RDPCORE_KEY_SHIFT: c_int = 11;
pub const RDPCORE_KEY_CONTROL: c_int = 12;
pub const RDPCORE_KEY_ALT: c_int = 13;
pub const RDPCORE_KEY_COMMAND: c_int = 14;

pub const RDPCORE_SOUND_LOCAL: c_int = 0;
pub const RDPCORE_SOUND_REMOTE: c_int = 1;
pub const RDPCORE_SOUND_NONE: c_int = 2;

/// `RDPCoreStats`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct RDPCoreStats {
    pub in_bytes: u64,
    pub out_bytes: u64,
    pub average_rtt: u32,
    pub base_rtt: u32,
    pub bandwidth_kbps: u32,
    pub width: c_int,
    pub height: c_int,
    pub graphics_pipeline: bool,
    pub via_gateway: bool,
}

extern "C" {
    #[allow(clippy::too_many_arguments)]
    pub fn rdpcore_create(
        host: *const c_char,
        port: c_int,
        user: *const c_char,
        domain: *const c_char,
        pass: *const c_char,
        width: c_int,
        height: c_int,
        scale_percent: c_int,
        share_path: *const c_char,
        use_legacy_graphics: c_int,
        cb: RDPCoreCallbacks,
        ctx: Ctx,
    ) -> *mut RDPCore;
    pub fn rdpcore_set_keyboard_layout(core: *mut RDPCore, klid: u32);
    pub fn rdpcore_set_sound(core: *mut RDPCore, mode: c_int);
    #[allow(clippy::too_many_arguments)]
    pub fn rdpcore_set_display(
        core: *mut RDPCore,
        color_depth: c_int,
        wallpaper: bool,
        themes: bool,
        font_smoothing: bool,
        desktop_composition: bool,
        cache_bitmaps: bool,
        clipboard: bool,
    );
    #[allow(clippy::too_many_arguments)]
    pub fn rdpcore_set_gateway(
        core: *mut RDPCore,
        host: *const c_char,
        port: c_int,
        usage: c_int,
        same_credentials: bool,
        user: *const c_char,
        domain: *const c_char,
        pass: *const c_char,
    );
    pub fn rdpcore_get_stats(core: *mut RDPCore, out: *mut RDPCoreStats) -> bool;
    pub fn rdpcore_start(core: *mut RDPCore);
    pub fn rdpcore_stop(core: *mut RDPCore);
    pub fn rdpcore_free(core: *mut RDPCore);
    pub fn rdpcore_init_crypto(modules_dir: *const c_char);
    pub fn rdpcore_set_diagnostic_logging(enabled: c_int, dir: *const c_char);
    pub fn rdpcore_diagnostic_log_busy() -> c_int;
    pub fn rdpcore_diagnostic_log_wait_idle(seconds: f64) -> c_int;
    pub fn rdpcore_resize(core: *mut RDPCore, width: c_int, height: c_int, scale_percent: c_int);

    pub fn rdpcore_clipboard_announce(core: *mut RDPCore, has_text: bool, has_image: bool, has_files: bool) -> bool;
    pub fn rdpcore_clipboard_provide(core: *mut RDPCore, data: *const u8, size: u32);
    pub fn rdpcore_clipboard_provide_files(core: *mut RDPCore, uri_list: *const c_char, size: u32);
    pub fn rdpcore_clipboard_request_file_contents(
        core: *mut RDPCore,
        stream_id: u32,
        list_index: u32,
        size_only: bool,
        offset: u64,
        length: u32,
        clip_data_id: u32,
    ) -> bool;
    pub fn rdpcore_clipboard_unlock(core: *mut RDPCore, clip_data_id: u32);

    pub fn rdpcore_mouse_move(core: *mut RDPCore, x: c_int, y: c_int);
    pub fn rdpcore_mouse_button(core: *mut RDPCore, button: c_int, down: bool, x: c_int, y: c_int);
    pub fn rdpcore_scroll(core: *mut RDPCore, steps: c_int, x: c_int, y: c_int);
    pub fn rdpcore_key_unicode(core: *mut RDPCore, unicode: u16, down: bool);
    pub fn rdpcore_key_special(core: *mut RDPCore, key: c_int, down: bool);
    pub fn rdpcore_key_scancode(core: *mut RDPCore, code: u8, extended: bool, down: bool);
}

/// `c/test/RDPTestServer.h` and the parts of `RDPProbe.h` the tests use.
#[cfg(feature = "test-server")]
pub mod test_server {
    use std::ffi::{c_char, c_int, c_void};

    #[repr(C)]
    pub struct RDPTestServer {
        _private: [u8; 0],
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct RDPTestServerOptions {
        pub modern: bool,
        pub hang_up_every_session: bool,
        pub hang_up_first_session: bool,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct RDPTestLogon {
        pub user: [c_char; 128],
        pub domain: [c_char; 128],
        pub password: [c_char; 128],
        pub automatic: bool,
        pub width: c_int,
        pub height: c_int,
        pub client_capabilities: u32,
        pub color_depth: u32,
        pub performance_flags: u32,
        pub clipboard_channel: bool,
    }

    pub const RDPTEST_MOUSE: c_int = 1;
    pub const RDPTEST_KEY: c_int = 2;
    pub const RDPTEST_UNICODE: c_int = 3;

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct RDPTestInput {
        pub kind: c_int,
        pub flags: u16,
        pub x: u16,
        pub y: u16,
        pub code: u16,
    }

    extern "C" {
        pub fn rdptest_start(options: RDPTestServerOptions) -> *mut RDPTestServer;
        pub fn rdptest_port(server: *const RDPTestServer) -> c_int;
        pub fn rdptest_free(server: *mut RDPTestServer);
        pub fn rdptest_connections(server: *mut RDPTestServer) -> c_int;
        pub fn rdptest_activations(server: *mut RDPTestServer) -> c_int;
        pub fn rdptest_wait_for_desktop(server: *mut RDPTestServer, seconds: f64) -> bool;
        pub fn rdptest_logon(server: *mut RDPTestServer, out: *mut RDPTestLogon) -> bool;
        pub fn rdptest_take_input(server: *mut RDPTestServer, out: *mut RDPTestInput, max: c_int) -> c_int;
        pub fn rdptest_paint(
            server: *mut RDPTestServer,
            x: c_int,
            y: c_int,
            w: c_int,
            h: c_int,
            bgra: *const u8,
        ) -> bool;
        pub fn rdptest_pointer(
            server: *mut RDPTestServer,
            cache_index: c_int,
            w: c_int,
            h: c_int,
            hot_x: c_int,
            hot_y: c_int,
            bgra: *const u8,
        ) -> bool;
        pub fn rdptest_cached_pointer(server: *mut RDPTestServer, cache_index: c_int) -> bool;
        pub fn rdptest_system_pointer(server: *mut RDPTestServer, hidden: bool) -> bool;
        pub fn rdptest_resize(server: *mut RDPTestServer, w: c_int, h: c_int) -> bool;
        pub fn rdptest_end(server: *mut RDPTestServer, error_info: u32) -> bool;

        pub fn rdpprobe_shorten_reconnect_timing(pause_ms: c_int, settle_ms: c_int);
        pub fn rdpprobe_restore_reconnect_timing();

        // The clipboard channel without a server (RDPProbe.h): what the engine sends is
        // written down, what a server would send is played in.
        pub fn rdpprobe_clipboard_attach(core: *mut crate::RDPCore) -> *mut RDPProbeClipboard;
        pub fn rdpprobe_clipboard_detach(clip: *mut RDPProbeClipboard);
        /// Lines, malloc'd; free with `free`.
        pub fn rdpprobe_clipboard_take_sent(clip: *mut RDPProbeClipboard) -> *mut c_char;
        pub fn rdpprobe_clipboard_last_response(clip: *mut RDPProbeClipboard, size: *mut u32) -> *const u8;
        pub fn rdpprobe_clipboard_server_caps(clip: *mut RDPProbeClipboard, general_flags: u32);
        pub fn rdpprobe_clipboard_monitor_ready(clip: *mut RDPProbeClipboard);
        pub fn rdpprobe_clipboard_server_formats(
            clip: *mut RDPProbeClipboard,
            ids: *const u32,
            names: *const *const c_char,
            count: c_int,
        );
        pub fn rdpprobe_clipboard_server_data(clip: *mut RDPProbeClipboard, ok: bool, data: *const c_void, size: u32);
        pub fn rdpprobe_clipboard_server_wants(clip: *mut RDPProbeClipboard, format_id: u32);
        pub fn free(p: *mut c_void);
    }

    #[repr(C)]
    pub struct RDPProbeClipboard {
        _private: [u8; 0],
    }
}

/// The C interface of `c/vnc/VNCCore.h`, by hand as above: the VNC engine over LibVNCClient.
/// Every type and order here follows the header; change both together. The safe interface
/// is `ony-vnc`.
pub mod vnc {
    use std::ffi::{c_char, c_int, c_void};

    /// `VNCCore *`, opaque.
    #[repr(C)]
    pub struct VNCCore {
        _private: [u8; 0],
    }

    pub type Ctx = *mut c_void;

    /// `VNCCoreCallbacks`: every member optional (NULL).
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct VNCCoreCallbacks {
        pub on_connected: Option<unsafe extern "C" fn(Ctx, c_int, c_int, *const c_char, bool)>,
        pub on_image: Option<unsafe extern "C" fn(Ctx, *const u8, c_int, c_int, c_int)>,
        pub on_cursor_shape: Option<unsafe extern "C" fn(Ctx, *const u8, c_int, c_int, c_int, c_int)>,
        pub on_clipboard_text: Option<unsafe extern "C" fn(Ctx, *const c_char)>,
        pub on_disconnected: Option<unsafe extern "C" fn(Ctx, *const c_char, *const c_char)>,
    }

    /// None, the VNC password, Apple's logon (with a user name), TLS, VeNCrypt.
    pub const VNCCORE_AUTH_VNC: c_int = 0;
    /// UltraVNC's MS-Logon II (a Windows account).
    pub const VNCCORE_AUTH_WINDOWS: c_int = 1;

    #[repr(C)]
    pub struct VNCCoreConfig {
        pub host: *const c_char,
        pub port: c_int,
        pub username: *const c_char,
        pub password: *const c_char,
        pub encodings: *const c_char,
        pub eight_bit_color: bool,
        pub auth: c_int,
        pub trust_anchors_file: *const c_char,
        /// NULL or empty: `host`.
        pub verify_host: *const c_char,
        pub tunnelled: bool,
    }

    extern "C" {
        pub fn vnccore_set_diagnostic_logging(enabled: bool, dir: *const c_char);
        pub fn vnccore_create(cfg: *const VNCCoreConfig, cb: VNCCoreCallbacks, ctx: Ctx) -> *mut VNCCore;
        pub fn vnccore_start(core: *mut VNCCore);
        pub fn vnccore_stop(core: *mut VNCCore);
        pub fn vnccore_free(core: *mut VNCCore);
        pub fn vnccore_pointer(core: *mut VNCCore, x: c_int, y: c_int, button_mask: c_int);
        pub fn vnccore_key(core: *mut VNCCore, keysym: u32, down: bool);
        pub fn vnccore_clipboard(core: *mut VNCCore, utf8: *const c_char);
    }

    /// `c/test/FakeVNCServer.h`: a VNC server for the engine's tests, which plays a scenario
    /// step by step on its own thread.
    #[cfg(feature = "test-server")]
    pub mod fake {
        use std::ffi::{c_char, c_int, c_long, c_void};

        #[repr(C)]
        pub struct FakeVNC {
            _private: [u8; 0],
        }

        pub type FakeVNCScenario = unsafe extern "C" fn(server: *mut FakeVNC, ctx: *mut c_void);

        #[repr(C)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct FakeVNCPixelFormat {
            pub bits_per_pixel: u8,
            pub depth: u8,
            pub big_endian: u8,
            pub true_colour: u8,
            pub red_max: u16,
            pub green_max: u16,
            pub blue_max: u16,
            pub red_shift: u8,
            pub green_shift: u8,
            pub blue_shift: u8,
        }

        pub const FAKEVNC_SET_PIXEL_FORMAT: c_int = 0;
        pub const FAKEVNC_SET_ENCODINGS: c_int = 2;
        pub const FAKEVNC_UPDATE_REQUEST: c_int = 3;
        pub const FAKEVNC_KEY: c_int = 4;
        pub const FAKEVNC_POINTER: c_int = 5;
        pub const FAKEVNC_CUT_TEXT: c_int = 6;

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct FakeVNCMessage {
            pub kind: c_int,
            pub format: FakeVNCPixelFormat,
            pub encodings: [i32; 64],
            pub encoding_count: c_int,
            pub incremental: bool,
            pub x: u16,
            pub y: u16,
            pub w: u16,
            pub h: u16,
            pub down: bool,
            pub key: u32,
            pub mask: u8,
            pub px: u16,
            pub py: u16,
            pub text: [c_char; 1024],
            pub text_length: u32,
        }

        impl Default for FakeVNCMessage {
            fn default() -> Self {
                // SAFETY: plain integers, bools and arrays of them; all zero is a valid value.
                unsafe { std::mem::zeroed() }
            }
        }

        extern "C" {
            pub fn fakevnc_start(scenario: FakeVNCScenario, ctx: *mut c_void) -> *mut FakeVNC;
            pub fn fakevnc_port(server: *const FakeVNC) -> c_int;
            pub fn fakevnc_wait(server: *mut FakeVNC, seconds: f64) -> bool;
            pub fn fakevnc_free(server: *mut FakeVNC);

            pub fn fakevnc_send(s: *mut FakeVNC, bytes: *const c_void, n: usize) -> bool;
            pub fn fakevnc_recv(s: *mut FakeVNC, bytes: *mut c_void, n: usize) -> bool;
            pub fn fakevnc_wait_for_close(s: *mut FakeVNC, seconds: f64) -> c_long;
            pub fn fakevnc_close_client(s: *mut FakeVNC);

            pub fn fakevnc_version(s: *mut FakeVNC, server_version: *const c_char, client_version: *mut c_char)
                -> bool;
            pub fn fakevnc_offer(s: *mut FakeVNC, types: *const u8, count: c_int, chosen: *mut u8) -> bool;
            pub fn fakevnc_refuse(s: *mut FakeVNC, reason: *const c_char) -> bool;
            pub fn fakevnc_security_result(s: *mut FakeVNC, ok: bool, reason: *const c_char) -> bool;
            pub fn fakevnc_init(
                s: *mut FakeVNC,
                width: c_int,
                height: c_int,
                name: *const c_char,
                shared: *mut u8,
            ) -> bool;

            pub fn fakevnc_next(s: *mut FakeVNC, m: *mut FakeVNCMessage) -> bool;
            pub fn fakevnc_next_of_type(s: *mut FakeVNC, kind: c_int, m: *mut FakeVNCMessage) -> bool;
            pub fn fakevnc_client_format(s: *const FakeVNC) -> FakeVNCPixelFormat;

            pub fn fakevnc_send_raw(s: *mut FakeVNC, x: c_int, y: c_int, w: c_int, h: c_int, rgb: *const u32) -> bool;
            pub fn fakevnc_send_cursor(
                s: *mut FakeVNC,
                hot_x: c_int,
                hot_y: c_int,
                w: c_int,
                h: c_int,
                rgb: *const u32,
                mask: *const u8,
            ) -> bool;
            pub fn fakevnc_send_cut_text(s: *mut FakeVNC, bytes: *const c_char, n: usize) -> bool;
        }
    }
}
