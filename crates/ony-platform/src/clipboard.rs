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
        // SAFETY: AppKit's constant pasteboard type names.
        let (string, tiff, png) = unsafe { (NSPasteboardTypeString, NSPasteboardTypeTIFF, NSPasteboardTypePNG) };
        let has = |t: &NSString| types.to_vec().iter().any(|x| &**x == t);
        Kinds { text: has(string), image: has(tiff) || has(png) }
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
        for marker in ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"] {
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
