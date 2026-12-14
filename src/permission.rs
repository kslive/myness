//! Only call from macOS setup UI or a paired Bridge permission action.
mod upgrade;
use crate::apple::*;
use objc2::{class, msg_send};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSURL;
use std::sync::atomic::{AtomicU8, Ordering::*};
pub use upgrade::check_install;
pub use upgrade::record_on_quit;
static ASKED: AtomicU8 = AtomicU8::new(0);
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: Ptr) -> bool;
    static kAXTrustedCheckOptionPrompt: Ptr;
}
fn settings(end: &str) {
    if let Some(url) = NSURL::URLWithString(&ns(&format!(
        "x-apple.systempreferences:com.apple.preference.security?{end}"
    ))) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}
pub fn permission(control: bool) {
    let already = ASKED.fetch_or(if control { 2 } else { 1 }, AcqRel);
    unsafe {
        if control {
            if already & 2 != 0 || AXIsProcessTrusted() {
                settings("Privacy_Accessibility");
                return;
            }
            let opts: R = msg_send![class!(NSDictionary),dictionaryWithObject:kCFBooleanTrue.cast::<O>(),forKey:kAXTrustedCheckOptionPrompt.cast::<O>()];
            AXIsProcessTrustedWithOptions((&*opts as *const O).cast_mut().cast());
        } else {
            if already & 1 != 0 || CGPreflightScreenCaptureAccess() {
                settings("Privacy_ScreenCapture");
                return;
            }
            CGRequestScreenCaptureAccess();
        }
    }
}
