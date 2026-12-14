// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The tests' RDP server as a program, to connect Ony to by hand or from the screenshot tool:
//!
//!   cargo run -p ony-engines-sys --features test-server --example rdp-test-server [seconds]
//!
//! Prints the port it listens on (127.0.0.1, TLS, a self-signed certificate, any account),
//! paints a test picture on every desktop that comes up, and prints the input it receives.

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn main() {
    use ony_engines_sys::test_server::*;
    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(120);
    // SAFETY: the test server's own API, used from this thread only.
    unsafe {
        let server = rdptest_start(RDPTestServerOptions { modern: true, ..Default::default() });
        assert!(!server.is_null(), "the server did not start");
        println!("port {}", rdptest_port(server));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        let mut painted = 0;
        while std::time::Instant::now() < end {
            let activations = rdptest_activations(server);
            if activations > painted && rdptest_wait_for_desktop(server, 0.5) {
                painted = activations;
                let mut logon: RDPTestLogon = std::mem::zeroed();
                rdptest_logon(server, &mut logon);
                let (w, h) = (logon.width.max(64), logon.height.max(64));
                println!("desktop {w}x{h}");
                let started = std::time::Instant::now();
                paint(server, w, h);
                println!("painted in {:.1} s", started.elapsed().as_secs_f32());
            }
            let mut input = [RDPTestInput::default(); 64];
            let n = rdptest_take_input(server, input.as_mut_ptr(), 64);
            for e in &input[..n.max(0) as usize] {
                if e.kind != RDPTEST_MOUSE || e.flags & 0x0800 == 0 {
                    println!("input kind {} flags 0x{:04X} code 0x{:04X} at {},{}", e.kind, e.flags, e.code, e.x, e.y);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        rdptest_free(server);
    }
}

/// Bands of colour with a grid over them, in 32-pixel tiles (the most one update carries).
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
unsafe fn paint(server: *mut ony_engines_sys::test_server::RDPTestServer, w: i32, h: i32) {
    use ony_engines_sys::test_server::rdptest_paint;
    let mut tile = vec![0u8; 32 * 32 * 4];
    for ty in (0..h).step_by(32) {
        for tx in (0..w).step_by(32) {
            let (tw, th) = ((w - tx).min(32), (h - ty).min(32));
            for y in 0..th {
                for x in 0..tw {
                    let (gx, gy) = (tx + x, ty + y);
                    let p = &mut tile[((y * tw + x) * 4) as usize..][..4];
                    let grid = gx % 128 == 0 || gy % 128 == 0;
                    let band = (gx * 6 / w.max(1)) as usize;
                    let colours = [
                        [0x30, 0x30, 0xE0],
                        [0x30, 0xB0, 0xF0],
                        [0x40, 0xD0, 0x40],
                        [0xE0, 0xD0, 0x30],
                        [0xE0, 0x60, 0x40],
                        [0xC0, 0x40, 0xC0],
                    ];
                    let c = colours[band.min(5)];
                    let shade = (255 - gy * 160 / h.max(1)) as u32;
                    // B G R A
                    p[0] = if grid { 0xFF } else { (c[2] as u32 * shade / 255) as u8 };
                    p[1] = if grid { 0xFF } else { (c[1] as u32 * shade / 255) as u8 };
                    p[2] = if grid { 0xFF } else { (c[0] as u32 * shade / 255) as u8 };
                    p[3] = 0xFF;
                }
            }
            rdptest_paint(server, tx, ty, tw, th, tile.as_ptr());
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn main() {
    eprintln!("the RDP test server is built on macOS and Linux only");
}
