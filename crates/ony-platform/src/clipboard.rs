// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The system clipboard as an RDP session needs it: a change counter to notice a copy
//! without reading it, what kinds of data it holds, and pictures as BMP files, which the
//! session turns into Windows' CF_DIB. AppKit converts between picture formats, so any
//! picture the Mac copies (TIFF, PNG) goes over, and what comes back is put on as TIFF.
//! As mRemoteNXT's RDPClient.m does it. Call from the main thread.

/// What the clipboard holds, as far as a remote session cares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kinds {
    pub text: bool,
    pub image: bool,
    /// Marked as a password (`org.nspasteboard.ConcealedType` or `TransientType`), as Ony's
    /// own copies are and password managers' (1Password, Bitwarden, Keychain Access) are. It
    /// stays on this computer: a remote session is not offered it.
    pub concealed: bool,
}

/// The markers nspasteboard.org describes for what clipboard managers should not keep.
pub const CONCEALED_MARKERS: [&str; 2] = ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"];

impl Kinds {
    /// What a clipboard holding the pasteboard types `types` (by name) holds.
    pub fn of_types<'a>(types: impl IntoIterator<Item = &'a str>) -> Kinds {
        let mut k = Kinds::default();
        for t in types {
            match t {
                "public.utf8-plain-text" => k.text = true,
                "public.tiff" | "public.png" => k.image = true,
                t if CONCEALED_MARKERS.contains(&t) => k.concealed = true,
                _ => {}
            }
        }
        k
    }

    /// Whether a remote session may be offered this: something it can take, and not a
    /// password.
    pub fn shareable(&self) -> bool {
        (self.text || self.image) && !self.concealed
    }
}

/// Whether what is on the clipboard now is marked as a password (see [`Kinds::concealed`]).
pub fn concealed() -> bool {
    kinds().concealed
}

/// A number that changes whenever anything (Ony included) puts something on the clipboard.
/// None where there is no such counter.
pub fn change_count() -> Option<i64> {
    imp::change_count()
}

/// What the clipboard holds now.
pub fn kinds() -> Kinds {
    imp::kinds()
}

pub fn read_text() -> Option<String> {
    imp::read_text()
}

/// Replaces the clipboard with `text`.
pub fn write_text(text: &str) -> bool {
    imp::write_text(text)
}

/// Puts a password on the clipboard so it goes no further than it has to: marked concealed
/// and transient (`org.nspasteboard.ConcealedType`, `TransientType`), which clipboard
/// managers skip, and kept to this Mac, not sent to the person's other devices. Returns the
/// change count it was written at, for [`clear_if_unchanged`]; `None` where there is no such
/// clipboard (the caller writes it plainly then).
pub fn write_secret(text: &str) -> Option<i64> {
    imp::write_secret(text)
}

/// Empties the clipboard if nothing was copied since `count`: what is on it is still the
/// password that was written then, and a later copy is left alone. Returns whether it did.
pub fn clear_if_unchanged(count: i64) -> bool {
    imp::clear_if_unchanged(count)
}

/// The picture on the clipboard as a BMP file.
pub fn read_bmp() -> Option<Vec<u8>> {
    imp::read_bmp()
}

/// Replaces the clipboard with the picture in a BMP file. false: not a picture AppKit reads.
pub fn write_bmp(bmp: &[u8]) -> bool {
    imp::write_bmp(bmp)
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::AnyThread;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardContentsOptions, NSPasteboardTypePNG,
        NSPasteboardTypeString, NSPasteboardTypeTIFF,
    };
    use objc2_foundation::{NSData, NSDictionary, NSString};

    use super::Kinds;

    pub fn change_count() -> Option<i64> {
        Some(NSPasteboard::generalPasteboard().changeCount() as i64)
    }

    pub fn kinds() -> Kinds {
        let pb = NSPasteboard::generalPasteboard();
        let Some(types) = pb.types() else { return Kinds::default() };
        let names: Vec<String> = types.to_vec().iter().map(|t| t.to_string()).collect();
        Kinds::of_types(names.iter().map(String::as_str))
    }

    pub fn read_text() -> Option<String> {
        // SAFETY: AppKit's constant pasteboard type name.
        let string = unsafe { NSPasteboardTypeString };
        NSPasteboard::generalPasteboard().stringForType(string).map(|s| s.to_string())
    }

    pub fn write_text(text: &str) -> bool {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        // SAFETY: AppKit's constant pasteboard type name.
        pb.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
    }

    pub fn write_secret(text: &str) -> Option<i64> {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        pb.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
        // SAFETY: AppKit's constant pasteboard type name.
        if !pb.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }) {
            return None;
        }
        // The markers nspasteboard.org describes: their presence is what counts.
        for marker in super::CONCEALED_MARKERS {
            pb.setString_forType(&NSString::from_str(""), &NSString::from_str(marker));
        }
        Some(pb.changeCount() as i64)
    }

    pub fn clear_if_unchanged(count: i64) -> bool {
        let pb = NSPasteboard::generalPasteboard();
        if pb.changeCount() as i64 != count {
            return false;
        }
        pb.clearContents();
        true
    }

    pub fn read_bmp() -> Option<Vec<u8>> {
        let pb = NSPasteboard::generalPasteboard();
        // SAFETY: AppKit's constant pasteboard type names.
        let data = unsafe { pb.dataForType(NSPasteboardTypeTIFF).or_else(|| pb.dataForType(NSPasteboardTypePNG)) }?;
        let rep = NSBitmapImageRep::imageRepWithData(&data)?;
        // SAFETY: an empty dictionary of properties, as the method takes.
        let bmp = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::BMP, &NSDictionary::new()) }?;
        Some(bmp.to_vec())
    }

    pub fn write_bmp(bmp: &[u8]) -> bool {
        let data = NSData::with_bytes(bmp);
        let Some(tiff) =
            NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data).and_then(|rep| rep.TIFFRepresentation())
        else {
            return false;
        };
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        // SAFETY: AppKit's constant pasteboard type name.
        pb.setData_forType(Some(&tiff), unsafe { NSPasteboardTypeTIFF })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::Kinds;

    pub fn change_count() -> Option<i64> {
        None
    }
    pub fn kinds() -> Kinds {
        Kinds::default()
    }
    pub fn read_text() -> Option<String> {
        None
    }
    pub fn write_text(_: &str) -> bool {
        false
    }
    pub fn write_secret(_: &str) -> Option<i64> {
        None
    }
    pub fn clear_if_unchanged(_: i64) -> bool {
        false
    }
    pub fn read_bmp() -> Option<Vec<u8>> {
        None
    }
    pub fn write_bmp(_: &[u8]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The type names AppKit uses (`NSPasteboardTypeString` is `public.utf8-plain-text`).
    #[test]
    fn a_password_on_the_clipboard_is_not_shareable() {
        let text = Kinds::of_types(["public.utf8-plain-text"]);
        assert!(text.text && !text.concealed && text.shareable());
        // As write_secret leaves it, and as 1Password copies a password.
        let secret = Kinds::of_types(["public.utf8-plain-text", "org.nspasteboard.ConcealedType"]);
        assert!(secret.text && secret.concealed && !secret.shareable());
        assert!(!Kinds::of_types(["public.utf8-plain-text", "org.nspasteboard.TransientType"]).shareable());
        assert!(Kinds::of_types(["public.png"]).shareable());
        assert!(!Kinds::of_types(["com.example.other"]).shareable());
    }

    /// The names `of_types` knows are AppKit's own.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_type_names_are_appkits() {
        use objc2_app_kit::{NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF};
        // SAFETY: AppKit's constant pasteboard type names.
        let names =
            unsafe { [NSPasteboardTypeString, NSPasteboardTypeTIFF, NSPasteboardTypePNG] }.map(|n| n.to_string());
        assert_eq!(names, ["public.utf8-plain-text", "public.tiff", "public.png"]);
    }
}
