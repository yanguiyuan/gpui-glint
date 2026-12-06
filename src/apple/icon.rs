use objc2::{AnyThread, MainThreadMarker, rc::autoreleasepool};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::NSData;

pub(crate) fn set_application_icon(png_bytes: &[u8]) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    autoreleasepool(|_| {
        let data = NSData::with_bytes(png_bytes);
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
            // SAFETY: `setApplicationIconImage:` accepts an optional NSImage on the main thread.
            unsafe {
                NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image));
            }
        }
    });
}
