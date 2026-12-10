// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A pointer made from a picture, for the remote desktop's own pointer: GPUI has only the
//! system's shapes. The view sets it while the mouse is over the remote picture and puts the
//! arrow back when it leaves. Call from the main thread.

/// A pointer shape ready to show.
pub struct Shape(imp::Native);

impl Shape {
    /// From a PNG, shown `width` by `height` points with its hot spot at `hot` (points).
    pub fn from_png(png: &[u8], width: f64, height: f64, hot: (f64, f64)) -> Option<Shape> {
        imp::from_png(png, width, height, hot).map(Shape)
    }

    /// A pointer that shows nothing, for when the remote hides its own.
    pub fn hidden() -> Option<Shape> {
        imp::hidden().map(Shape)
    }

    /// Shows this pointer now.
    pub fn set(&self) {
        imp::set(&self.0)
    }
}

/// Puts the system's arrow back.
pub fn set_arrow() {
    imp::set_arrow()
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2::{msg_send, AnyThread, ClassType};
    use objc2_app_kit::{NSCursor, NSImage};
    use objc2_foundation::{NSData, NSPoint, NSSize};

    pub type Native = Retained<NSCursor>;

    // Through msg_send with Option results: without a running application (the UI tests)
    // AppKit answers some of these with nil, which the typed bindings treat as a bug.

    fn cursor(image: &NSImage, hot: NSPoint) -> Option<Native> {
        // SAFETY: initWithImage:hotSpot: on a fresh allocation, with an image and a point.
        unsafe { msg_send![NSCursor::alloc(), initWithImage: image, hotSpot: hot] }
    }

    pub fn from_png(png: &[u8], width: f64, height: f64, hot: (f64, f64)) -> Option<Native> {
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png))?;
        image.setSize(NSSize::new(width, height));
        cursor(&image, NSPoint::new(hot.0, hot.1))
    }

    pub fn hidden() -> Option<Native> {
        // An empty picture: hiding the pointer with NSCursor.hide counts calls and outlives
        // the view; this goes away like any other shape.
        let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(1.0, 1.0));
        cursor(&image, NSPoint::new(0.0, 0.0))
    }

    pub fn set(cursor: &Native) {
        cursor.set();
    }

    pub fn set_arrow() {
        // SAFETY: a class method without arguments that returns a cursor or nil.
        let arrow: Option<Native> = unsafe { msg_send![NSCursor::class(), arrowCursor] };
        if let Some(a) = arrow {
            a.set();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub type Native = ();

    pub fn from_png(_: &[u8], _: f64, _: f64, _: (f64, f64)) -> Option<Native> {
        None
    }
    pub fn hidden() -> Option<Native> {
        None
    }
    pub fn set(_: &Native) {}
    pub fn set_arrow() {}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn the_hidden_pointer_is_a_picture_appkit_reads() {
        assert!(super::Shape::hidden().is_some());
    }
}
