//! Optional on-device QA fixture. No user data is read, and only the number of events
//! arriving in this window is retained. It closes itself after 90 seconds.
use myness::{apple::*, main_sync, paint::*};
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, rc::Retained, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{NSObject, NSObjectProtocol};
use std::{
    cell::{Cell, OnceCell},
    thread,
    time::{Duration, Instant},
};
thread_local! {
    static WINDOW:OnceCell<Retained<NSWindow>>=const{OnceCell::new()};
    static FRAME:Cell<u64>=const{Cell::new(0)};
    static COUNTS:Cell<[u32;3]>=const{Cell::new([0;3])};
    static DENY_ONCE:Cell<bool>=const{Cell::new(false)};
    static WINDOWLESS:Cell<bool>=const{Cell::new(false)};
}
// Optional test modes imitate an application refusing Quit (a save panel)
// and a regular application running without any front window.
define_class!(
    #[unsafe(super=NSObject)]
    #[thread_kind=MainThreadOnly]
    struct Delegate;
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_quit(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            if DENY_ONCE.with(|d| d.replace(false)) {
                bump(1);
                NSApplicationTerminateReply::TerminateCancel
            } else {
                NSApplicationTerminateReply::TerminateNow
            }
        }
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _: &NSApplication, _: bool) -> bool {
            if WINDOWLESS.with(|d| d.replace(false)) {
                create_scene(self.mtm());
            }
            WINDOW.with(|v| {
                if let Some(window) = v.get() {
                    window.makeKeyAndOrderFront(None)
                }
            });
            true
        }
    }
);
fn bump(idx: usize) {
    COUNTS.with(|v| {
        let mut b = v.get();
        b[idx] += 1;
        v.set(b);
    });
    refresh()
}
fn refresh() {
    let [press, key, scroll] = COUNTS.with(|c| c.get());
    WINDOW.with(|v| {
        if let Some(w) = v.get() {
            let name = format!("Myness Test {press}-{key}-{scroll}");
            w.setTitle(&ns(&name));
        }
    })
}
define_class!(
    #[unsafe(super=NSView)]
    #[thread_kind=MainThreadOnly]
    struct View;
    unsafe impl NSObjectProtocol for View{}
    impl View{
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts(&self)->bool{true}
        #[unsafe(method(isFlipped))]
        fn flipped(&self)->bool{true}
        #[unsafe(method(acceptsFirstMouse:))]
        fn first(&self,_:Option<&NSEvent>)->bool{true}
        #[unsafe(method(mouseDown:))] fn press(&self,_:&NSEvent){bump(0)}
        #[unsafe(method(keyDown:))] fn type_key(&self,_:&NSEvent){bump(1)}
        #[unsafe(method(scrollWheel:))] fn scroll(&self,_:&NSEvent){bump(2)}
        #[unsafe(method(drawRect:))]
        fn draw_view(&self,_:Rect){
            let bounds=self.bounds();let x=bounds.cx();let y=bounds.cy();
            let phase=FRAME.with(|v|v.get()) as f64/55.;
            fill(bounds,0.,0x0b0b10);
            glow(x+(phase*1.6).cos()*90.,y+phase.sin()*37.,226.,0x234eb2,0.43);
            for i in 0..28{
                let angle=phase*1.4+i as f64*std::f64::consts::TAU/28.;
                let rad=94.+14.*(angle*3.-phase).sin();
                dot(x+rad*angle.cos(),y-8.+rad*angle.sin(),1.5+(angle-phase).cos()*0.8,mix(0xb9edff,0x735df7,(angle.sin()+1.)*0.5));
            }
            mark(r(x-35.,y-43.,70.,70.));
            text("Myness   /   Проверка окна",r(20.,bounds.bottom()-51.,bounds.size.width-40.,28.),14.,MED,WHITE,CENTER);
        }
    }
);
fn create_scene(mtm: MainThreadMarker) {
    let w = window(mtm, "Myness Test 0-0-0", 670., 414., false, true);
    let frame = w.contentView().unwrap().bounds();
    let view: Retained<View> = unsafe { msg_send![View::alloc(mtm),initWithFrame:frame] };
    w.setContentView(Some(&view));
    w.makeFirstResponder(Some(&view));
    w.orderBack(None);
    WINDOW.with(|v| {
        let _ = v.set(w);
    });
}
fn main() {
    objc2::rc::autoreleasepool(|_| {
        let mtm = MainThreadMarker::new().unwrap();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        DENY_ONCE.with(|d| d.set(std::env::args().any(|a| a == "--decline-once")));
        WINDOWLESS.with(|d| d.set(std::env::args().any(|a| a == "--windowless")));
        let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // Use the ordinary AppKit menu command just as a document app would.
        let bar = NSMenu::new(mtm);
        let item = NSMenuItem::new(mtm);
        bar.addItem(&item);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns("Test"));
        item.setSubmenu(Some(&menu));
        unsafe {
            menu.addItemWithTitle_action_keyEquivalent(
                &ns("Quit Test"),
                Some(sel!(terminate:)),
                &ns("q"),
            );
        }
        app.setMainMenu(Some(&bar));
        let hide = std::env::args().any(|a| a == "--hidden");
        let minimize = std::env::args().any(|a| a == "--minimized");
        if !WINDOWLESS.with(Cell::get) {
            create_scene(mtm);
        }
        thread::spawn(move || {
            let start = Instant::now();
            for n in 0..5400 {
                thread::sleep(
                    (start + Duration::from_secs_f64(n as f64 / 60.))
                        .saturating_duration_since(Instant::now()),
                );
                main_sync(move || {
                    WINDOW.with(|v| {
                        if let Some(w) = v.get() {
                            if WINDOWLESS.with(Cell::get) {
                                return;
                            }
                            let app =
                                NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
                            if n == 18 {
                                if hide {
                                    app.hide(None);
                                } else if minimize {
                                    w.miniaturize(None);
                                }
                            }
                            if !w.isVisible() && !w.isMiniaturized() && !app.isHidden() {
                                std::process::exit(0)
                            }
                            FRAME.with(|f| f.set(n));
                            w.contentView().unwrap().setNeedsDisplay(true)
                        }
                    })
                });
            }
            std::process::exit(0)
        });
        app.run()
    })
}
