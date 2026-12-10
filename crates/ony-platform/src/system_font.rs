// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The size of the operating system's default interface font, so Ony's text can be as tall
//! as the text of the system's own applications.

/// The default interface font's size in logical pixels (points on macOS), and how tall its
/// capital letters are as a share of that size. `None` when the system does not say.
pub fn system_font() -> Option<(f32, f32)> {
    imp::size().filter(|s| s.is_finite() && (6. ..=72.).contains(s)).map(|s| (s, imp::CAP_HEIGHT))
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::msg_send;
    use objc2::runtime::AnyClass;

    /// SF Pro's capital height: 1443 of 2048 units.
    pub const CAP_HEIGHT: f32 = 0.7046;

    /// `NSFont.systemFontSize`: 13 points, unless the system changes it.
    pub fn size() -> Option<f32> {
        let class = AnyClass::get(c"NSFont")?;
        // SAFETY: a class method with no arguments, returning a CGFloat (f64 on 64-bit).
        let size: f64 = unsafe { msg_send![class, systemFontSize] };
        Some(size as f32)
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS,
    };

    /// Segoe UI's capital height: 1434 of 2048 units.
    pub const CAP_HEIGHT: f32 = 0.700;

    /// The message font (Segoe UI 9 pt, 12 pixels at 100 %), in pixels at 96 dpi.
    pub fn size() -> Option<f32> {
        // SAFETY: a zeroed NONCLIENTMETRICSW with its size set is what the call fills in.
        unsafe {
            let mut m: NONCLIENTMETRICSW = std::mem::zeroed();
            m.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
            if SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, m.cbSize, (&mut m as *mut NONCLIENTMETRICSW).cast(), 0)
                == 0
            {
                return None;
            }
            let height = m.lfMessageFont.lfHeight.unsigned_abs() as f32;
            let dpi = GetDpiForSystem().max(1) as f32;
            Some(height * 96. / dpi)
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use std::process::Command;

    /// Cantarell, Ubuntu and Noto Sans have capitals near 0.70 of their size.
    pub const CAP_HEIGHT: f32 = 0.700;

    /// GNOME's interface font ("Cantarell 11") times its text scaling, else KDE's
    /// (`font=Noto Sans,10,…` in kdeglobals); points as pixels at 96 dpi.
    pub fn size() -> Option<f32> {
        gnome().or_else(kde).map(|points| points * 96. / 72.)
    }

    fn gsettings(key: &str) -> Option<String> {
        let out = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", key]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_owned())
    }

    fn gnome() -> Option<f32> {
        let points: f32 = gsettings("font-name")?.rsplit(' ').next()?.parse().ok()?;
        let scale = gsettings("text-scaling-factor").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.);
        Some(points * scale)
    }

    fn kde() -> Option<f32> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
        let text = std::fs::read_to_string(config.join("kdeglobals")).ok()?;
        let mut general = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                general = line == "[General]";
            } else if general {
                if let Some(value) = line.strip_prefix("font=") {
                    return value.split(',').nth(1)?.parse().ok();
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_size_the_system_gives_is_sane() {
        // Not every test machine has a desktop: only a size that is there is checked.
        if let Some((size, cap)) = super::system_font() {
            assert!((6. ..=72.).contains(&size));
            assert!((0.5..0.9).contains(&cap));
        }
    }
}
