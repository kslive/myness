//! Interruptible AppKit motion. Time is monotonic rather than frame based.
//! A new gesture starts at the displayed value, even halfway through another.
use crate::{apple::*, paint::*};
use std::cell::Cell;
use std::sync::OnceLock;

// One AppKit main loop per process. Bridge and client independently request
// a display pass using the mechanism appropriate to their window lifetime.
static WAKE: OnceLock<fn()> = OnceLock::new();
pub fn install_waker(f: fn()) {
    let _ = WAKE.set(f);
}
fn wake() {
    if let Some(f) = WAKE.get() {
        f()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Keyframe {
    from: f64,
    to: f64,
    at: u64,
}
#[derive(Default)]
pub struct Glide(Cell<Option<Keyframe>>);
const TIME: u64 = 288_000;

fn progress(time: u64) -> f64 {
    if time >= TIME {
        return 1.;
    }
    let t = time as f64 / TIME as f64;
    let u = t * 6.2;
    1. - (-u).exp() * (u.cos() + u.sin()) * (1. - t * t)
}
impl Keyframe {
    fn sample(&self, now: u64) -> f64 {
        self.from + (self.to - self.from) * progress(now.saturating_sub(self.at))
    }
}
impl Glide {
    pub fn to(&self, target: f64, now: u64, enabled: bool) -> f64 {
        let mut k = self.0.get().unwrap_or(Keyframe {
            from: target,
            to: target,
            at: 0,
        });
        if !enabled {
            k = Keyframe {
                from: target,
                to: target,
                at: 0,
            }
        } else if k.to != target {
            k = Keyframe {
                from: k.sample(now),
                to: target,
                at: now,
            };
            // Layout discovers a new destination after the driver's last tick.
            // Wake it now so a click from idle cannot skip the whole spring.
            wake()
        }
        if now.saturating_sub(k.at) >= TIME {
            k.from = k.to
        }
        self.0.set(Some(k));
        k.sample(now)
    }
    #[cfg(feature = "qa")]
    pub fn value(&self, now: u64) -> Option<f64> {
        self.0.get().map(|k| k.sample(now))
    }
    pub fn busy(&self, now: u64) -> bool {
        self.0
            .get()
            .is_some_and(|k| k.from != k.to && now.saturating_sub(k.at) < TIME + 25_000)
    }
}
pub fn toggle(center: Point, value: f64, hover: f64) {
    let t = value.clamp(0., 1.);
    let wave = (4. * t * (1. - t)).max(0.);
    let rail = r(center.x - 20., center.y - 11.5, 40., 23.);
    let c = mix(0x41444e, 0x32bc98, t);
    if t > 0.01 {
        glow(center.x + 6., center.y, 24., c, t * (0.08 + 0.12 * hover))
    }
    gradient(
        &path(rail, 11.5),
        &[
            mix(c, WHITE, 0.07 + 0.035 * hover),
            c,
            mix(c, 0x070b12, 0.08),
        ],
        90.,
    );
    border(rail, 11.5, WHITE, 0.08, 0.7);
    // The thumb stretches very slightly in transit, retaining its end stops.
    let x = center.x + (value - 0.5) * 17.;
    let rx = 9.35 + wave * 1.35;
    let knob = r(x - rx, center.y - 9.35, rx * 2., 18.7);
    paint(
        r(x - rx - 0.5, center.y - 8.6, rx * 2. + 1., 19.5),
        9.75,
        0x040608,
        0.2,
    );
    gradient(&path(knob, 9.35), &[0xffffff, 0xeff3f8], 90.);
    border(knob, 9.35, WHITE, 0.75, 0.5);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switch_reverses_without_jumping() {
        let g = Glide::default();
        assert_eq!(g.to(0., 1, true), 0.);
        assert_eq!(g.to(1., 1_000_000, true), 0.);
        let mid = g.to(1., 1_057_000, true);
        assert!(mid > 0.2 && mid < 0.92);
        assert_eq!(g.to(0., 1_057_000, true), mid);
        assert!(g.busy(1_170_000));
        assert_eq!(g.to(0., 1_360_000, true), 0.);
        assert!(!g.busy(1_360_000));
        assert_eq!(g.to(1., 1_370_000, false), 1.);
        assert!(!g.busy(1_370_000));
    }
    #[test]
    fn all_frame_rates_settle_without_overflow() {
        for hz in [30, 60, 90, 120] {
            let g = Glide::default();
            g.to(0., 1, true);
            g.to(1., 2, true);
            let mut last = 0.;
            for t in (0..400_000).step_by(1_000_000 / hz) {
                last = g.to(1., 2 + t, true);
                assert!((0.0..1.04).contains(&last));
            }
            assert_eq!(last, 1.);
        }
    }
}
