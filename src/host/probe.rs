//! Self-contained check. The window belongs to this process and displays no user data.
use super::capture::Capture;
use crate::{apple::*, main_sync, media::*, wire::*, Window};
use objc2::{rc::Retained, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use std::{
    cell::RefCell,
    io,
    sync::{atomic::Ordering::*, Arc},
    thread,
    time::{Duration, Instant},
};
thread_local! {static SCENE:RefCell<Option<Retained<NSWindow>>>=const{RefCell::new(None)};}
pub fn scene(mtm: MainThreadMarker, visible: bool) -> Window {
    let w = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            r(-3200., -2200., 680., 420.),
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { w.setReleasedWhenClosed(false) };
    w.setTitle(&ns("Myness • Synthetic QA"));
    w.setBackgroundColor(Some(&NSColor::blackColor()));
    w.setIgnoresMouseEvents(true);
    w.setFrameOrigin(if visible {
        p(44., 285.)
    } else {
        p(-3200., -2200.)
    });
    w.orderBack(None);
    // A black child attached outside the bright test window models the
    // emulator toolbar. It must stay out of the video, even across resize.
    let side = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            r(w.frame().origin.x + 680., w.frame().origin.y, 120., 420.),
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { side.setReleasedWhenClosed(false) };
    side.setBackgroundColor(Some(&NSColor::blackColor()));
    side.setIgnoresMouseEvents(true);
    unsafe { w.addChildWindow_ordered(&side, NSWindowOrderingMode::Above) };
    side.orderBack(None);
    let id = w.windowNumber() as u32;
    SCENE.with(|v| *v.borrow_mut() = Some(w));
    Window {
        id,
        pid: std::process::id() as i32,
        app: crate::live::ANDROID.into(),
        title: "Synthetic QA".into(),
        w: 680.,
        h: 420.,
        visible: true,
    }
}
fn animate(n: u64) {
    main_sync(move || {
        SCENE.with(|v| {
            if let Some(w) = v.borrow().as_ref() {
                let x = (n % 60) as f64 / 60.;
                if (17..=77).contains(&n) || (106..=166).contains(&n) {
                    let t = if n < 106 {
                        (n - 17) as f64 / 60.
                    } else {
                        (166 - n) as f64 / 60.
                    };
                    // Accessibility resizes a window around its top-left corner.
                    let old = w.frame();
                    let height = 420. + t * 196.;
                    w.setFrame_display(
                        r(
                            old.origin.x,
                            old.origin.y + old.size.height - height,
                            680. - t * 210.,
                            height,
                        ),
                        true,
                    );
                }
                w.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
                    0.36,
                    0.38 + 0.5 * x,
                    1. - x * 0.4,
                    1.,
                )));
                w.display();
            }
        })
    })
}
pub fn run(row: Window) -> io::Result<()> {
    let (tx, rx) = Out::new(8);
    let mut cap = Capture::new(row, 0, tx, true, false)?;
    let display = Arc::new(Display::default());
    let d = display.clone();
    let decode = thread::spawn(move || -> io::Result<()> {
        let mut dec = Decoder::new(d);
        for packet in rx {
            if packet.0 == META {
                eprintln!("format {}", String::from_utf8_lossy(&packet.1));
            } else if packet.0 == KEY || packet.0 == FRAME {
                dec.push(&packet.1, packet.0 == KEY)?
            }
        }
        dec.drain();
        Ok(())
    });
    let started = Instant::now();
    let mut samples = 0;
    let mut black = 0;
    let mut min_luma = 255;
    for i in 0..216 {
        animate(i);
        if i == 90 || i == 180 {
            cap.resize(false)?;
        }
        if i > 13 {
            if let Some(edge) = cap.probe_edges() {
                samples += 1;
                let min = edge.into_iter().min().unwrap();
                min_luma = min_luma.min(min);
                if min < 24 {
                    black += 1;
                    eprintln!("dark edge at {i} · {edge:?}");
                }
            }
        }
        thread::sleep(
            (started + Duration::from_secs_f64((i + 1) as f64 / 60.))
                .saturating_duration_since(Instant::now()),
        );
    }
    let stats = cap.stats.clone();
    drop(cap);
    decode.join().unwrap()?;
    let n = display.frames.load(Acquire);
    println!(
        "single window · {} encoded, {} decoded, {} dropped, {:.2}s",
        stats.encoded.load(Acquire),
        n,
        stats.dropped.load(Acquire),
        started.elapsed().as_secs_f64()
    );
    println!("resize 680x420 → 470x616 → 680x420 · sampled {samples}, dark edge frames {black}, minimum Y={min_luma}");
    if n < 140 || samples < 160 || black > 0 {
        Err(crate::invalid("Не прошла проверка изменения размера"))
    } else {
        Ok(())
    }
}

pub(super) unsafe fn edges(buffer: Ptr) -> Option<[u8; 4]> {
    super::aperture::with_luma(buffer, |w, h, sample| {
        [(w / 2, 9), (w / 2, h - 10), (9, h / 2), (w - 10, h / 2)].map(|(x, y)| sample(x, y))
    })
}
