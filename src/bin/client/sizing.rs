//! Window dimensions are AppKit points. A Retina/quality change is never a
//! request to resize the app. Suppress the echo from our own setFrame calls.
use crate::{draw::VIEW_BAR, *};
use objc2_app_kit::NSScreen;

type Extent = (u32, u32);
const PERIOD: u64 = 40_000;
const MIN_VIEW: (f64, f64) = (420., 265. - VIEW_BAR);
fn extent(w: f64, h: f64) -> Extent {
    (
        w.round().clamp(1., 16384.) as u32,
        h.round().clamp(1., 16384.) as u32,
    )
}
fn remote(row: &Window) -> Extent {
    extent(row.w, row.h)
}
fn near(a: Extent, b: Extent) -> bool {
    a.0.abs_diff(b.0) < 2 && a.1.abs_diff(b.1) < 2
}
fn same_shape(a: Extent, b: Extent) -> bool {
    let scale = (a.0 as f64 / b.0.max(1) as f64).min(a.1 as f64 / b.1.max(1) as f64);
    (a.0 as f64 - scale * b.0 as f64).abs() < 2.1 && (a.1 as f64 - scale * b.1 as f64).abs() < 2.1
}
#[derive(Default)]
pub struct Sizing {
    last: Option<Extent>,
    queued: Option<(Extent, u64)>,
    sent: Option<(Extent, u64)>,
    settle: u64,
    from_peer: Option<Extent>,
    pub transition: bool,
    obscured: bool,
}
impl Sizing {
    pub fn obscured(&mut self) {
        self.obscured = self.last.is_some() && !self.transition;
    }
    fn revealed(&mut self) -> Option<Extent> {
        if std::mem::take(&mut self.obscured) && !self.transition {
            return self.last;
        }
        None
    }
    fn local(&mut self, box_: Extent, now: u64, finish: bool) {
        self.obscured = false;
        if self.transition {
            return;
        }
        if self.last.is_some_and(|s| near(s, box_)) && (!finish || self.queued.is_none()) {
            return;
        }
        self.last = Some(box_);
        self.from_peer = None;
        self.settle = 0;
        if self.sent.is_some_and(|(bounds, _)| near(box_, bounds)) {
            self.queued = None;
            self.settle = now + 1_350_000;
            return;
        }
        // Keep only the newest geometry. Continuous drags may not have a quiet
        // interval until mouse-up, so use a throttle with an immediate trailing edge.
        let deadline = if finish {
            now
        } else {
            self.sent.map(|(_, t)| t + PERIOD).unwrap_or(now)
        };
        self.queued = Some((box_, deadline));
    }
    pub fn pending(&self) -> bool {
        self.transition || self.sent.is_some() || self.queued.is_some()
    }
    fn send(&mut self, now: u64, current: Extent) -> Option<Extent> {
        let (want, at) = self.queued?;
        if now < at || self.transition {
            return None;
        }
        self.queued = None;
        if self.sent.is_none() && near(want, current) {
            return None;
        }
        self.sent = Some((want, now));
        self.settle = now + 1_350_000;
        Some(want)
    }
    fn changed(&mut self, old: Extent, new: Extent, now: u64) {
        if near(old, new) || self.transition || self.queued.is_some() {
            return;
        }
        if let Some((want, _)) = self.sent {
            if near(want, new) {
                self.sent = None;
                self.settle = 0;
            }
            return;
        }
        self.from_peer.get_or_insert(old);
        self.settle = now + 165_000;
    }
    fn resolved(&mut self, current: Extent, actual: Extent, now: u64) -> Option<Extent> {
        if self.transition || self.queued.is_some() || self.settle == 0 || self.settle > now {
            return None;
        }
        self.settle = 0;
        let old = self.from_peer.take();
        self.sent = None;
        if let Some((ow, oh)) = old {
            let scale =
                (current.0 as f64 / ow.max(1) as f64).min(current.1 as f64 / oh.max(1) as f64);
            return Some(extent(actual.0 as f64 * scale, actual.1 as f64 * scale));
        }
        // Some apps have a hard minimum size or are not resizable. Fit the
        // local frame after the gesture, never crop, stretch or retry forever.
        if same_shape(current, actual) {
            return None;
        }
        let scale = (current.0 as f64 / actual.0.max(1) as f64)
            .min(current.1 as f64 / actual.1.max(1) as f64);
        Some(extent(actual.0 as f64 * scale, actual.1 as f64 * scale))
    }
}
fn local_frame(old: Rect, area: Rect, want: Extent) -> Rect {
    let (x, y) = (want.0.max(1) as f64, want.1.max(1) as f64);
    let hi = (area.size.width / x).min((area.size.height - VIEW_BAR).max(1.) / y);
    let lo = (MIN_VIEW.0 / x).max(MIN_VIEW.1 / y);
    let scale = 1f64.max(lo).min(hi);
    let (w, h) = (
        (x * scale).round().max(MIN_VIEW.0),
        (y * scale).round().max(MIN_VIEW.1) + VIEW_BAR,
    );
    r(
        old.origin.x.min(area.right() - w).max(area.origin.x),
        (old.bottom() - h).min(area.bottom() - h).max(area.origin.y),
        w,
        h,
    )
}
impl Viewer {
    fn available(&self) -> Extent {
        let b = self.stage.view.bounds().size;
        extent(
            b.width,
            b.height - if self.stage.full() { 0. } else { VIEW_BAR },
        )
    }
    pub fn reflow(&self) -> bool {
        self.stream.target.is_some() && (self.sizing.pending() || self.stage.view.inLiveResize())
    }
    pub fn sized(&mut self, finish: bool) {
        if self.stream.target.is_some() && self.stream.reason.is_empty() {
            self.sizing.local(self.available(), now_us(), finish)
        }
    }
    pub fn sync_size(&mut self, now: u64) {
        if self.stream.target.is_none()
            || self.stream.shelved
            || self.stream.checking
            || !self.can_reconnect()
            || !self.stream.ready
            || !self.stream.reason.is_empty()
            || self.sizing.transition
        {
            return;
        }
        let Some(row) = &self.stream.format else {
            return;
        };
        let actual = remote(row);
        if let Some((w, h)) = self.sizing.send(now, actual) {
            self.stream.link.command(Command::Resize { w, h });
        }
        if self.stage.view.inLiveResize() || self.stage.win.isMiniaturized() {
            return;
        }
        let size = self.available();
        if let Some(want) = self.sizing.resolved(size, actual, now) {
            self.fit_local(want);
        }
    }
    pub fn revealed(&mut self) {
        if let Some(want) = self.sizing.revealed() {
            self.fit_local(want);
        }
    }
    fn fit_local(&mut self, want: Extent) {
        self.stage.dirty();
        if self.stage.full() || self.stage.win.isMiniaturized() || near(want, self.available()) {
            return;
        }
        let Some(screen) = self
            .stage
            .win
            .screen()
            .or_else(|| NSScreen::mainScreen(marker()))
        else {
            return;
        };
        let new = local_frame(self.stage.win.frame(), screen.visibleFrame(), want);
        self.sizing.last = Some(extent(new.size.width, new.size.height - VIEW_BAR));
        self.stage.win.setFrame_display(new, true);
    }
    pub fn new_format(&mut self, window: &Window) {
        if let Some(old) = &self.stream.format {
            self.sizing.changed(remote(old), remote(window), now_us())
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_drag_and_never_oscillates() {
        let mut plan = Sizing::default();
        let initial = (720, 467);
        plan.local((830, 600), 1_000_000, false);
        plan.local((840, 640), 1_028_000, false);
        assert_eq!(plan.send(1_029_000, initial), Some((840, 640)));
        assert_eq!(plan.send(1_040_000, initial), None);
        plan.local((910, 670), 1_050_000, false);
        assert_eq!(plan.send(1_058_000, initial), None);
        assert_eq!(plan.send(1_069_000, initial), Some((910, 670)));
        plan.local((1093, 865), 1_122_000, true);
        assert_eq!(plan.send(1_122_000, initial), Some((1093, 865)));
        plan.changed(initial, (840, 640), 1_200_000);
        plan.changed((840, 640), (1093, 865), 1_370_000);
        assert_eq!(plan.resolved((1093, 865), (1093, 865), 3_000_000), None);
        assert!(plan.queued.is_none() && plan.sent.is_none());
    }
    #[test]
    fn follows_peer_and_absorbs_frame_echo() {
        let mut plan = Sizing::default();
        plan.changed((800, 600), (920, 705), 1_000_000);
        plan.changed((920, 705), (1200, 820), 1_050_000);
        assert_eq!(plan.resolved((800, 600), (1200, 820), 1_100_000), None);
        let target = plan.resolved((800, 600), (1200, 820), 1_400_000);
        assert_eq!(target, Some((1200, 820)));
        plan.last = target;
        plan.local((1200, 820), 1_400_000, false);
        assert_eq!(plan.send(2_000_000, (1200, 820)), None);
    }
    #[test]
    fn occlusion_cannot_cancel_or_repeat_a_resize() {
        let mut plan = Sizing::default();
        plan.local((700, 470), 1000, false);
        plan.obscured();
        plan.local((545, 618), 12_000, false);
        assert_eq!(plan.send(16_000, (670, 446)), Some((545, 618)));
        plan.obscured();
        plan.changed((670, 446), (545, 618), 220_000);
        assert_eq!(plan.revealed(), Some((545, 618)));
        plan.local((545, 618), 235_000, false);
        assert_eq!(plan.send(300_000, (545, 618)), None);
        assert_eq!(plan.revealed(), None);
        assert!(!plan.pending());
    }
    #[test]
    fn intermediate_same_aspect_is_not_an_acknowledgement() {
        let mut plan = Sizing::default();
        plan.local((900, 600), 1000, true);
        assert!(plan.send(1500, (500, 400)).is_some());
        plan.changed((500, 400), (750, 500), 200_000);
        assert!(plan.pending());
        plan.changed((750, 500), (900, 600), 300_000);
        assert!(!plan.pending());
        assert_eq!(plan.resolved((900, 600), (900, 600), 2_000_000), None);
    }
    #[test]
    fn fixed_window_and_small_display() {
        let mut plan = Sizing::default();
        plan.local((900, 830), 4_000_000, true);
        let fixed = (900, 525);
        assert!(plan.send(4_000_000, fixed).is_some());
        assert_eq!(plan.resolved((900, 830), fixed, 5_800_000), Some(fixed));
        assert_eq!(plan.resolved((900, 830), fixed, 6_000_000), None);
        let screen = r(-1280., 30., 1280., 785.);
        let frame = local_frame(r(-500., 230., 420., 500.), screen, (1800, 1020));
        assert!(
            frame.origin.x >= screen.origin.x
                && frame.origin.y >= screen.origin.y
                && frame.right() <= 0.
                && frame.bottom() <= screen.bottom()
        );
    }
}
