//! Presentation and layout for a single window or a desktop. The same fitted
//! rectangle drives presentation and input, including pillarboxing on rotation.
use crate::network::{Bus, Job, Link};
use myness::{
    apple::*,
    discovery::Found,
    media::{Display, Renderer},
    paint::*,
    *,
};
use objc2::{class, msg_send};
use objc2_app_kit::NSView;
use std::sync::{atomic::Ordering::*, Arc};

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVLayerVideoGravityResize: *const objc2_foundation::NSString;
}
#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}
pub fn normalized(b: Rect, point: Point, clamp: bool) -> Option<(f64, f64)> {
    if b.size.width < 1. || b.size.height < 1. || (!clamp && !b.contains_pt(point)) {
        return None;
    }
    Some((
        ((point.x - b.origin.x) / b.size.width).clamp(0., 1.),
        ((point.y - b.origin.y) / b.size.height).clamp(0., 1.),
    ))
}
pub struct Surface {
    pub host: String,
    pub link: Link,
    pub target: Option<Window>,
    pub format: Option<Window>,
    pub pixels: (u32, u32),
    pub codec: String,
    pub fps: u32,
    pub max_fps: u32,
    pub sound: bool,
    pub level: u8,
    pub display: Arc<Display>,
    pub rect: Rect,
    pub ready: bool,
    pub shelved: bool,
    pub checking: bool,
    pub reason: String,
    pub copy_until: u64,
    pub transfer: Option<(u64, u64)>,
    pub keys: bool,
    pub buttons: u8,
    layer: R,
    viewport: R,
    last: u64,
    measure_at: u64,
    adaptive: Adaptive,
    pub parked: u64,
    pub poster: bool,
    pub failures: u8,
}
impl Surface {
    pub fn new(
        parent: &NSView,
        bus: &Bus,
        found: &Found,
        key: &str,
        target: Option<Window>,
        level: u8,
    ) -> Self {
        unsafe {
            let layer: R = msg_send![class!(AVSampleBufferDisplayLayer), layer];
            let _: () = msg_send![&*layer,setHidden:true];
            let _: () = msg_send![&*layer,setVideoGravity:&*AVLayerVideoGravityResize];
            let _: () = msg_send![&*layer,setMasksToBounds:true];
            let sink: R = msg_send![&*layer, sampleBufferRenderer];
            let parent_layer: R = msg_send![parent, layer];
            let viewport: R = msg_send![class!(CALayer), layer];
            let _: () = msg_send![&*viewport,setMasksToBounds:true];
            let _: () = msg_send![&*parent_layer,addSublayer:&*viewport];
            let _: () = msg_send![&*viewport,addSublayer:&*layer];
            let display = Arc::new(Display {
                renderer: Some(Renderer::new(&sink)),
                ..Default::default()
            });
            let link = Link::start(
                bus,
                found,
                key,
                Job::Stream {
                    target: target.clone(),
                    quality: level,
                    display: display.clone(),
                },
            );
            Self {
                host: found.id.clone(),
                link,
                target,
                format: None,
                pixels: (0, 0),
                codec: String::new(),
                max_fps: 0,
                fps: 0,
                sound: false,
                level,
                display,
                rect: Rect::default(),
                ready: false,
                shelved: false,
                checking: false,
                reason: String::new(),
                copy_until: 0,
                transfer: None,
                keys: false,
                buttons: 0,
                layer,
                viewport,
                last: 0,
                measure_at: now_us(),
                adaptive: Adaptive::default(),
                parked: 0,
                poster: false,
                failures: 0,
            }
        }
    }
    // On leaving the dashboard retain only the last displayed image in
    // AVFoundation. Never keep a remote desktop transmitting in the background.
    pub fn park(&mut self, now: u64) {
        if self.parked != 0 {
            return;
        }
        self.hide();
        self.focus(false);
        self.link.disconnect();
        self.link.token = 0;
        self.parked = now.max(1);
        self.link.online = false;
        self.link.lag = 0;
        self.fps = 0;
        self.sound = false;
        self.poster = self.ready && self.reason.is_empty();
        self.ready = false;
    }
    pub fn resume(&mut self, bus: &Bus, found: &Found, key: &str) {
        if self.parked == 0 || found.id != self.host {
            return;
        }
        let sink: R = unsafe { msg_send![&*self.layer, sampleBufferRenderer] };
        self.display = Arc::new(Display {
            renderer: Some(unsafe { Renderer::new(&sink) }),
            ..Default::default()
        });
        self.link = Link::start(
            bus,
            found,
            key,
            Job::Stream {
                target: None,
                quality: 4,
                display: self.display.clone(),
            },
        );
        self.parked = 0;
        self.last = 0;
        self.measure_at = now_us();
        self.reason.clear();
        self.level = 4;
        self.adaptive = Default::default();
    }
    pub fn aspect(&self) -> f64 {
        if self.pixels.1 > 0 {
            self.pixels.0 as f64 / self.pixels.1 as f64
        } else if let Some(w) = &self.target {
            w.w / w.h.max(1.)
        } else {
            1.6
        }
    }
    pub fn place(&mut self, box_: Rect, rad: f64) {
        self.layout(box_, rad, false, 0.)
    }
    pub fn layout(&mut self, box_: Rect, rad: f64, reflow: bool, cover: f64) {
        // Keep the last IOSurface on screen until the new size is decoded.
        // During a drag the peer maps the same window onto a constant encoder
        // canvas. Only the presentation rect needs to change at display Hz.
        let fitted = fit(box_, self.aspect());
        let exact = (box_.size.width - fitted.size.width).abs() < 1.25
            && (box_.size.height - fitted.size.height).abs() < 1.25;
        let dst = if self.target.is_some() && (reflow || exact) {
            box_
        } else {
            fitted
        };
        let shown = (self.ready || self.poster)
            && self.parked == 0
            && self.reason.is_empty()
            && dst.size.width >= 1.
            && dst.size.height >= 1.;
        self.rect = if shown { dst } else { Rect::default() };
        unsafe {
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction),setDisableActions:true];
            let _: () = msg_send![&*self.layer,setHidden:!shown];
            if shown {
                // The toolbar slides over the image. Only the clip changes.
                // Neither the stream geometry nor pointer mapping moves.
                let trim = (cover - dst.origin.y).clamp(0., dst.size.height);
                let viewport = r(
                    dst.origin.x,
                    dst.origin.y + trim,
                    dst.size.width,
                    dst.size.height - trim,
                );
                let local = r(0., -trim, dst.size.width, dst.size.height);
                let _: () = msg_send![&*self.viewport,setFrame:viewport];
                let _: () = msg_send![&*self.layer,setFrame:local];
                let _: () = msg_send![&*self.layer,setCornerRadius:rad];
            }
            let _: () = msg_send![class!(CATransaction), commit];
        }
    }
    pub fn attach(&mut self, parent: &NSView) {
        self.hide();
        unsafe {
            let _: () = msg_send![&*self.viewport, removeFromSuperlayer];
            let base: R = msg_send![parent, layer];
            let _: () = msg_send![&*base,addSublayer:&*self.viewport];
        }
    }
    pub fn hide(&mut self) {
        self.place(Rect::default(), 0.)
    }
    pub fn audio(&mut self, on: bool) {
        self.link.sound.store(on, Release);
        self.link.command(Command::Audio { on });
    }
    pub fn quality(&mut self, q: u8) {
        if self.level == q {
            return;
        }
        self.level = q;
        self.adaptive = Adaptive::default();
        self.link.command(Command::Quality { value: q });
    }
    pub fn tick(&mut self) -> bool {
        if !self.reason.is_empty() {
            return false;
        }
        let n = self.display.frames.load(Acquire);
        let mut change = false;
        if !self.ready && n > 0 {
            self.ready = true;
            self.poster = false;
            self.failures = 0;
            change = true
        }
        if self.poster && now_us().saturating_sub(self.link.started) > 4_000_000 {
            self.poster = false;
            change = true
        }
        self.link.heartbeat(true);
        let now = now_us();
        let dt = now - self.measure_at;
        if dt >= 1_000_000 {
            let fps = (((n - self.last) * 1_000_000 + dt / 2) / dt) as u32;
            change |= fps != self.fps;
            self.fps = fps;
            self.measure_at = now;
            self.last = n;
            if self.level == 0 && self.ready && !self.shelved {
                if let Some(value) = self.adaptive.update(self.link.lag, now) {
                    self.link.command(Command::Quality { value });
                }
            }
        }
        change
    }
    pub fn input(&mut self, input: Input) {
        if (self.shelved || self.checking) && !matches!(input.event, key::RESET | key::FOCUS) {
            return;
        }
        if input.event == key::RESET {
            self.buttons = 0;
            self.keys = false
        } else if input.event == key::FOCUS {
            self.keys = true
        }
        if self.reason.is_empty() && (self.ready || self.shelved) {
            self.link.command(Command::Input { input });
        }
    }
    pub fn focus(&mut self, on: bool) {
        if !on && !self.keys && self.buttons == 0 {
            return;
        }
        self.input(Input {
            event: if on { key::FOCUS } else { key::RESET },
            flags: 0,
            x: 0.,
            y: 0.,
            code: 0,
            n: 0,
            z: 0,
            text: String::new(),
        });
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            self.focus(false);
            let _: () = msg_send![&*self.viewport, removeFromSuperlayer];
        }
    }
}
/// Slow recovery and a hold period avoid resizing the encoder on transient jitter.
#[derive(Default)]
struct Adaptive {
    quality: u8,
    bad: u32,
    good: u32,
    last: u64,
}
impl Adaptive {
    fn update(&mut self, lag: u64, now: u64) -> Option<u8> {
        if lag == 0 || now - self.last < 8_000_000 {
            return None;
        }
        if lag > 78_000 {
            self.bad += 1;
            self.good = 0
        } else if lag < 32_000 {
            self.good += 1;
            self.bad = 0
        } else {
            self.good = 0;
            self.bad = 0
        }
        let q = if self.bad >= 3 {
            if self.quality == 0 {
                2
            } else {
                1
            }
        } else if self.good >= 12 {
            if self.quality == 1 {
                2
            } else {
                0
            }
        } else {
            return None;
        };
        if q == self.quality {
            return None;
        }
        self.quality = q;
        self.bad = 0;
        self.good = 0;
        self.last = now;
        Some(q)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn black_bars_do_not_generate_clicks() {
        let view = fit(r(0., 20., 1000., 500.), 1.);
        assert_eq!(normalized(view, p(500., 270.), false), Some((0.5, 0.5)));
        assert_eq!(normalized(view, p(20., 50.), false), None);
        assert_eq!(normalized(view, p(10., 270.), true), Some((0., 0.5)));
        assert_eq!(normalized(view, p(750., 270.), false), None);
    }
    #[test]
    fn network_switch_hysteresis() {
        let mut mode = Adaptive::default();
        assert_eq!(mode.update(110000, 10_000_000), None);
        assert_eq!(mode.update(100000, 11_000_000), None);
        assert_eq!(mode.update(100000, 12_000_000), Some(2));
        for n in 13..31 {
            assert_eq!(mode.update(5000, n * 1_000_000), None)
        }
        assert_eq!(mode.update(5000, 31_000_000), Some(0));
    }
}
