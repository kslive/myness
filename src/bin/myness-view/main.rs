//! Fullscreen output for the desktop plugin. No networking, credentials,
//! pairing or launch operations. Frames enter on stdin and input leaves on stdout.
use myness::paint::Shape;
mod input;
use dispatch2::{DispatchQueue, DispatchTime};
use myness::{
    apple::*,
    main_sync,
    media::{self, Decoder, Display, Renderer},
    now_us,
};
use objc2::{
    class, define_class, msg_send, rc::Retained, runtime::ProtocolObject, sel, MainThreadMarker,
    MainThreadOnly,
};
use objc2_app_kit::*;
use objc2_foundation::{NSNotification, NSObjectProtocol};
use serde_json::{json, Value};
use std::{
    cell::{Cell, OnceCell},
    io::{self, Read, Write},
    sync::{atomic::Ordering::*, Arc},
    thread,
    time::Duration,
};

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}
#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Options {
    jpeg: bool,
    verify: bool,
    w: u32,
    h: u32,
}
fn parse(args: &[String]) -> Option<Options> {
    let verify = match args {
        [_, _, _] => false,
        [_, _, _, s] if s == "--verify" => true,
        _ => return None,
    };
    let jpeg = match args[0].as_str() {
        "jpeg" => true,
        "avc" => false,
        _ => return None,
    };
    let w = args[1].parse().ok()?;
    let h = args[2].parse().ok()?;
    ((48..=8192).contains(&w) && (48..=8192).contains(&h)).then_some(Options { jpeg, verify, w, h })
}
fn output(event: &Value) {
    let _ = writeln!(io::stdout().lock(), "{event}");
}
fn marker() -> MainThreadMarker {
    MainThreadMarker::new().unwrap()
}
fn application() -> Retained<NSApplication> {
    NSApplication::sharedApplication(marker())
}
define_class!(
    #[unsafe(super=NSWindow)]
    #[thread_kind=MainThreadOnly]
    struct FullWindow;
    unsafe impl NSObjectProtocol for FullWindow{}
    impl FullWindow{
        #[unsafe(method(canBecomeKeyWindow))]fn key(&self)->bool{true}
        #[unsafe(method(canBecomeMainWindow))]fn main_window(&self)->bool{true}
    }
);
struct Viewer {
    win: Retained<FullWindow>,
    view: Retained<input::Surface>,
    button: Retained<NSButton>,
    layer: R,
    previous: Option<Retained<NSRunningApplication>>,
    display: Arc<Display>,
    frame: Cell<objc2_foundation::NSRect>,
    options: Options,
    last: Cell<u64>,
    revealed: Cell<u64>,
    buttons: Cell<u8>,
    shown: Cell<bool>,
    done: Cell<bool>,
}
thread_local! {static VIEWER:OnceCell<Viewer>=const{OnceCell::new()};}
fn use_view(f: impl FnOnce(&Viewer)) {
    VIEWER.with(|v| {
        if let Some(view) = v.get() {
            if !view.done.get() {
                f(view)
            }
        }
    })
}
fn front() -> Option<Retained<NSRunningApplication>> {
    NSWorkspace::sharedWorkspace().frontmostApplication()
}
fn fit(area: objc2_foundation::NSSize, w: u32, h: u32) -> objc2_foundation::NSRect {
    let ratio = w.max(1) as f64 / h.max(1) as f64;
    let width = area.width.min(area.height * ratio);
    let height = width / ratio;
    r(
        (area.width - width) * 0.5,
        (area.height - height) * 0.5,
        width,
        height,
    )
}
impl Viewer {
    fn build(options: Options) -> Option<Self> {
        let mtm = marker();
        let previous = front();
        if !options.verify
            && !previous
                .as_ref()
                .and_then(|a| a.bundleIdentifier())
                .is_some_and(|id| id.to_string() == "com.stablyai.orca")
        {
            return None;
        }
        let cursor = NSEvent::mouseLocation();
        let screen = NSScreen::screens(mtm)
            .iter()
            .find(|d| d.frame().contains_pt(cursor))
            .or_else(|| NSScreen::mainScreen(mtm))?;
        let rect = screen.frame();
        let win: Retained<FullWindow> = unsafe {
            msg_send![FullWindow::alloc(mtm),initWithContentRect:rect,styleMask:NSWindowStyleMask::Borderless,backing:NSBackingStoreType::Buffered,defer:false]
        };
        unsafe { win.setReleasedWhenClosed(false) };
        win.setTitle(&ns("Myness · Orca"));
        win.setBackgroundColor(Some(&NSColor::blackColor()));
        win.setHasShadow(false);
        win.setTabbingMode(NSWindowTabbingMode::Disallowed);
        win.setCollectionBehavior(
            NSWindowCollectionBehavior::MoveToActiveSpace
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        win.setFrame_display(rect, false);
        win.setAcceptsMouseMovedEvents(true);
        let view: Retained<input::Surface> = unsafe {
            msg_send![input::Surface::alloc(mtm),initWithFrame:r(0.,0.,rect.size.width,rect.size.height)]
        };
        view.setWantsLayer(true);
        win.setContentView(Some(&view));
        win.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        application().setDelegate(Some(ProtocolObject::from_ref(&*view)));
        let frame = fit(rect.size, options.w, options.h);
        let layer: R = unsafe {
            let layer: R = if options.jpeg {
                msg_send![class!(CALayer), layer]
            } else {
                msg_send![class!(AVSampleBufferDisplayLayer), layer]
            };
            let _: () = msg_send![&*layer,setFrame:frame];
            let base: R = msg_send![&*view, layer];
            let _: () = msg_send![&*base,addSublayer:&*layer];
            layer
        };
        let renderer = if options.jpeg {
            None
        } else {
            Some(unsafe {
                let sink: R = msg_send![&*layer, sampleBufferRenderer];
                Renderer::new(&sink)
            })
        };
        let display = Arc::new(Display {
            renderer,
            ..Default::default()
        });
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &ns("↙  Esc"),
                Some(&view),
                Some(sel!(leave:)),
                mtm,
            )
        };
        button.setAppearance(
            NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
        );
        button.setToolTip(Some(&ns("Myness · Esc")));
        button.setFrame(r(
            rect.size.width - 94.,
            rect.size.height - screen.safeAreaInsets().top - 50.,
            78.,
            34.,
        ));
        view.addSubview(&button);
        Some(Self {
            win,
            view,
            layer,
            previous,
            display,
            frame: Cell::new(frame),
            options,
            button,
            last: Cell::new(now_us()),
            revealed: Cell::new(0),
            buttons: Cell::new(0),
            done: Cell::new(false),
            shown: Cell::new(false),
        })
    }
    fn finish(&self, restore: bool) {
        if self.done.replace(true) {
            return;
        }
        if self.options.verify {
            println!(
                "received={} ready={} visible={}",
                self.display.frames.load(Acquire),
                self.shown.get(),
                self.win.isVisible()
            );
        } else if self.shown.get() {
            output(&json!(["reset"]))
        }
        let app = application();
        let was_active = app.isActive();
        self.win.orderOut(None);
        app.setPresentationOptions(NSApplicationPresentationOptions::empty());
        if !self.options.verify && restore && was_active {
            if let Some(original) = self.previous.as_ref() {
                original.activateWithOptions(NSApplicationActivationOptions::empty());
            }
        }
        app.terminate(None);
    }
    fn reveal(&self) {
        self.revealed.set(now_us());
        self.button.setHidden(false);
    }
    fn adjust(&self, w: u32, h: u32) {
        let rect = fit(self.view.bounds().size, w, h);
        if self.frame.replace(rect) != rect {
            unsafe {
                let _: () = msg_send![class!(CATransaction), begin];
                let _: () = msg_send![class!(CATransaction),setDisableActions:true];
                let _: () = msg_send![&*self.layer,setFrame:rect];
                let _: () = msg_send![class!(CATransaction), commit];
            }
        }
    }
    fn got(&self) {
        self.last.set(now_us());
        let size = self.display.size.load(Acquire);
        if size > 0 {
            self.adjust((size >> 32) as u32, size as u32)
        }
        if self.shown.get() || self.display.frames.load(Acquire) == 0 {
            return;
        }
        if self.options.verify {
            self.shown.set(true);
            return;
        }
        // Cancel late frames after a switch to another application.
        if front().map(|a| a.processIdentifier())
            != self.previous.as_ref().map(|a| a.processIdentifier())
        {
            self.finish(false);
            return;
        }
        self.shown.set(true);
        let app = application();
        app.setPresentationOptions(
            NSApplicationPresentationOptions::AutoHideDock
                | NSApplicationPresentationOptions::AutoHideMenuBar,
        );
        self.win.makeKeyAndOrderFront(None);
        app.activate();
        self.win.makeFirstResponder(Some(&self.view));
        self.reveal();
        output(&json!(["shown"]));
    }
    fn still(&self, data: Vec<u8>) {
        let Some(img) = image_from_data(data) else {
            self.finish(true);
            return;
        };
        unsafe {
            let pic: P = msg_send![&*img,CGImageForProposedRect:std::ptr::null_mut::<objc2_foundation::NSRect>(),context:nil(),hints:nil()];
            if pic.is_null() {
                self.finish(true);
                return;
            }
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction),setDisableActions:true];
            let _: () = msg_send![&*self.layer,setContents:pic];
            let _: () = msg_send![class!(CATransaction), commit];
            let size: objc2_foundation::NSSize = msg_send![&*img, size];
            self.adjust(size.width as u32, size.height as u32);
        }
        self.display.frames.fetch_add(1, Release);
        self.got()
    }
}
fn check() {
    use_view(|a| {
        let now = now_us();
        if now.saturating_sub(a.last.get()) > 7_000_000 {
            a.finish(true);
            return;
        }
        if a.shown.get()
            && !a.options.verify
            && now.saturating_sub(a.revealed.get()) > 2_200_000
            && !a
                .button
                .frame()
                .contains_pt(a.win.mouseLocationOutsideOfEventStream())
        {
            a.button.setHidden(true)
        }
        let _ = DispatchQueue::main().after(
            DispatchTime::try_from(Duration::from_millis(450)).unwrap(),
            check,
        );
    })
}
fn frame(input: &mut impl Read, jpeg: bool) -> io::Result<(Vec<u8>, bool)> {
    let mut hdr = [0; 5];
    input.read_exact(&mut hdr)?;
    let len = u32::from_be_bytes(hdr[1..].try_into().unwrap()) as usize;
    if !(1..=3_000_000).contains(&len) || !matches!((jpeg, hdr[0]), (true, 3) | (false, 1 | 2)) {
        return Err(myness::invalid("Invalid frame"));
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok((bytes, hdr[0] == 1))
}
fn consume(display: Arc<Display>, options: Options) {
    let mut stream = io::stdin().lock();
    let mut decoder = Decoder::new(display.clone());
    let mut waiting = false;
    let mut sent = 0;
    let mut failures = 0;
    let mut size = 0;
    while let Ok((bytes, key)) = frame(&mut stream, options.jpeg) {
        if options.jpeg {
            main_sync(move || use_view(|a| a.still(bytes)));
            continue;
        }
        if waiting && !key {
            continue;
        }
        let result = objc2::rc::autoreleasepool(|_| {
            media::annex(&bytes, true, key).and_then(|data| decoder.push(&data, key))
        });
        if sent == 0 && key {
            decoder.drain()
        }
        let count = display.failed.load(Acquire);
        waiting = result.is_err() || count != failures;
        failures = count;
        if waiting {
            if !options.verify {
                output(&json!(["refresh"]))
            }
            continue;
        }
        let now = now_us().max(1);
        let dim = display.size.load(Acquire);
        if sent == 0 || dim != size || now.saturating_sub(sent) > 250_000 {
            main_sync(|| use_view(|a| a.got()));
            size = dim;
            sent = now;
        }
    }
    decoder.drain();
    main_sync(|| {
        use_view(|a| {
            if a.options.verify {
                a.got()
            }
            a.finish(true)
        })
    });
}
fn main() {
    let Some(options) = parse(&std::env::args().skip(1).collect::<Vec<_>>()) else {
        std::process::exit(2)
    };
    objc2::rc::autoreleasepool(|_| {
        let app = application();
        app.setActivationPolicy(if options.verify {
            NSApplicationActivationPolicy::Prohibited
        } else {
            NSApplicationActivationPolicy::Accessory
        });
        let Some(viewer) = Viewer::build(options) else {
            return;
        };
        let display = viewer.display.clone();
        VIEWER.with(|a| assert!(a.set(viewer).is_ok()));
        thread::spawn(move || consume(display, options));
        check();
        app.run();
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds() {
        assert_eq!(fit(s(800., 800.), 1600, 800), r(0., 200., 800., 400.));
        assert_eq!(fit(s(800., 800.), 400, 800), r(200., 0., 400., 800.));
        assert!(frame(&mut [3, 0, 0, 0, 5].as_slice(), true).is_err());
        assert!(frame(&mut [3, 0, 0, 0, 1, 1].as_slice(), false).is_err());
        assert!(frame(&mut [1, 255, 255, 255, 255].as_slice(), false).is_err());
        assert!(frame(&mut [1, 0, 0, 0, 1, 1].as_slice(), false).is_ok());
    }
}
