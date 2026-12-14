//! Qt emulator windows have no bundle identifier. Stage Manager can leave
//! the owning process running with only a tiny, non-interactive thumbnail.
//! Hand off activation from the short-lived local session, never the main
//! application's workspace. The panel cannot submit a process or window ID.
use myness::{host::catalog, live, Window};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy,
    NSRunningApplication,
};
use objc2_foundation::{NSDate, NSRunLoop};

pub fn eligible(local: bool, control: bool, w: &Window) -> bool {
    local && control && w.app == live::ANDROID && live::android_device(&w.title) && w.selectable()
}

/// Called only on an explicit open or restore. Revalidate the process and
/// WindowServer identity before requesting activation. A later Watch request
/// is still checked independently inside the signed host.
pub fn restore(window: &Window) {
    objc2::rc::autoreleasepool(|_| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(target) =
            NSRunningApplication::runningApplicationWithProcessIdentifier(window.pid)
        else {
            return;
        };
        if !catalog::android_window(window) || target.isTerminated() {
            return;
        }
        let session = NSApplication::sharedApplication(mtm);
        if !session.setActivationPolicy(NSApplicationActivationPolicy::Accessory) {
            return;
        }
        if target.isHidden() {
            target.unhide();
        }
        if !target.isActive() {
            session.activate();
            session.yieldActivationToApplication(&target);
            target.activateFromApplication_options(
                &NSRunningApplication::currentApplication(),
                NSApplicationActivationOptions::empty(),
            );
        }
        // Keep the AppKit run loop responsive while the stage animates. Do
        // not block the main Mac app, or treat a thumbnail as a video size.
        let run = NSRunLoop::currentRunLoop();
        let mut previous = None;
        for _ in 0..15 {
            run.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.035));
            let Some(rect) = catalog::bounds(window.id, window.pid) else {
                break;
            };
            if target.isTerminated() {
                break;
            }
            let size = (
                rect.size.width.round() as i64,
                rect.size.height.round() as i64,
            );
            if size.0 >= 120 && size.1 >= 120 && previous == Some(size) {
                break;
            }
            previous = Some(size);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_verified_local_device_with_control_may_request_activation() {
        let mut w = Window {
            id: 8,
            pid: 71,
            app: live::ANDROID.into(),
            title: "Android Emulator - Demo:5554".into(),
            w: 42.,
            h: 135.,
            visible: false,
        };
        assert!(eligible(true, true, &w));
        assert!(!eligible(false, true, &w));
        assert!(!eligible(true, false, &w));
        w.app = myness::SIMULATOR.to_owned();
        assert!(!eligible(true, true, &w));
        w.app = live::ANDROID.into();
        w.title = "Extended controls".into();
        assert!(!eligible(true, true, &w));
        w.visible = true;
        assert!(!eligible(true, true, &w));
    }
}
