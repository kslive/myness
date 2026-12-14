//! AppKit vector drawing in logical points. Every painted control gets a hit
//! region from this pass, clipped by the actual viewport.
use crate::model::{Filter, Mode};
use myness::{apple::*, now_us, paint::*};
use objc2_app_kit::NSBezierPath;
use std::cell::{Cell, RefCell};
/// Menus outlive individual discovery / status snapshots. Never use a
/// mutable index into the peer list or a window number alone for a choice.
#[derive(Clone, PartialEq, Debug)]
pub struct WindowChoice {
    pub host: String,
    pub app: String,
    pub pid: i32,
    pub id: u32,
}
impl WindowChoice {
    pub fn new(host: &str, window: &myness::Window) -> Self {
        Self {
            host: host.into(),
            app: window.app.clone(),
            pid: window.pid,
            id: window.id,
        }
    }
    pub fn matches(&self, host: &str, window: &myness::Window) -> bool {
        self.host == host
            && self.app == window.app
            && self.pid == window.pid
            && self.id == window.id
            && window.selectable()
    }
}
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Language(myness::i18n::Language),
    Brand,
    Mode(Mode),
    Back,
    HostQuality(usize, u8),
    Select(usize),
    Pair(usize),
    Forget(usize),
    Rename(usize),
    Reload(usize),
    Access(usize, bool),
    Filter(Filter),
    Categories,
    List(bool),
    Search,
    SearchSubmit,
    Open(usize, String),
    /// A shortcut and its Open row own independent gestures.
    Pinned(Box<Action>),
    Favorite(usize, String),
    Choose(usize, String),
    Window(WindowChoice),
    Desktop(usize),
    ReviewScreen(String),
    Ignore,
    Next(i32),
    Volume,
    File,
    Level,
    Quality(u8),
    Maximize,
    Reconnect,
    Fit,
    Animation,
    ShareLocal,
    LocalAccess,
    Inbox,
    Network,
    Update,
    Cancel,
    CloseHere,
    More,
    Raise,
    Sessions,
    CloseRemote(WindowChoice),
    Quit(String, String),
    Overview(u64),
}
impl Action {
    pub fn in_favorites(self, pinned: bool) -> Self {
        if pinned {
            Self::Pinned(Box::new(self))
        } else {
            self
        }
    }
    pub fn target(self) -> Self {
        if let Self::Pinned(action) = self {
            *action
        } else {
            self
        }
    }
}
#[derive(Clone, Debug)]
pub struct Hit {
    pub rect: Rect,
    pub action: Action,
    pub label: String,
}
#[derive(Default)]
pub struct Regions {
    pub hits: Vec<Hit>,
    pub max_scroll: f64,
    pub max_side: f64,
    pub side_width: f64,
    pub search: Rect,
    pub screens: Vec<(usize, Rect)>,
    pub body: Rect,
    pub columns: usize,
    pub display: Rect,
    pub cover: f64,
}
impl Regions {
    pub fn hit(&self, pos: Point) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.rect.contains_pt(pos))
            .cloned()
    }
}
pub struct Motion {
    pub moves: crate::motion::Moves,
    down: RefCell<Option<Action>>,
    released: RefCell<Option<(Action, u64)>>,
    pub point: Cell<Point>,
    pub hover: RefCell<Option<Action>>,
    previous: RefCell<Option<Action>>,
    since: Cell<u64>,
    pub opened: Cell<u64>,
    pub scroll_at: Cell<u64>,
    pub pulse: Cell<u64>,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            moves: Default::default(),
            down: Default::default(),
            released: Default::default(),
            point: Cell::new(p(-10., -10.)),
            hover: Default::default(),
            previous: Default::default(),
            since: Cell::new(0),
            opened: Cell::new(0),
            scroll_at: Cell::new(0),
            pulse: Cell::new(0),
        }
    }
}
fn ease(t: f64) -> f64 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}
impl Motion {
    pub fn press(&self, action: Action) {
        self.down.replace(Some(action));
        self.released.take();
        crate::wake();
    }
    pub fn release(&self) -> Option<Action> {
        let action = self.down.take()?;
        self.released.replace(Some((action.clone(), now_us())));
        crate::wake();
        Some(action)
    }
    pub fn pressure(&self, action: &Action, now: u64, play: bool) -> f64 {
        if self.down.borrow().as_ref() == Some(action)
            && self.hover.borrow().as_ref() == Some(action)
        {
            return 1.;
        }
        if play {
            if let Some((_, at)) = self
                .released
                .borrow()
                .as_ref()
                .filter(|(old, _)| old == action)
            {
                let t = (now.saturating_sub(*at) as f64 / 212_000.).min(1.);
                return (1. - t).powi(3) * (t * std::f64::consts::TAU).cos();
            }
        }
        0.
    }
    pub fn hover(&self, act: Option<Action>) -> bool {
        if *self.hover.borrow() == act {
            return false;
        }
        if act == Some(Action::Brand) {
            self.signal();
        }
        *self.previous.borrow_mut() = self.hover.replace(act);
        self.since.set(now_us());
        true
    }
    pub fn signal(&self) {
        if self.pulse.get() == 0 {
            self.pulse.set(now_us().max(1));
            crate::wake()
        }
    }
    pub fn phase(&self, now: u64, play: bool) -> f64 {
        let at = self.pulse.get();
        if at == 0 || !play || now.saturating_sub(at) >= 785_000 {
            self.pulse.set(0);
            1.
        } else {
            now.saturating_sub(at) as f64 / 785000.
        }
    }
    pub fn animating(&self, now: u64) -> bool {
        self.moves.busy(now)
            || self
                .released
                .borrow()
                .as_ref()
                .is_some_and(|(_, at)| now.saturating_sub(*at) < 218_000)
            || now.saturating_sub(self.since.get()) < 155_000
            || now.saturating_sub(self.opened.get()) < 355_000
            || (625_000..820_000).contains(&now.saturating_sub(self.scroll_at.get()))
    }
}
pub struct Canvas<'a> {
    pub rect: Rect,
    pub map: Regions,
    pub motion: &'a Motion,
    pub t: u64,
    pub animate: bool,
    pub clip: Rect,
}
impl<'a> Canvas<'a> {
    pub fn new(rect: Rect, motion: &'a Motion, animate: bool) -> Self {
        Self {
            rect,
            map: Regions::default(),
            motion,
            t: now_us(),
            animate,
            clip: rect,
        }
    }
    pub fn w(&self) -> f64 {
        self.rect.size.width
    }
    pub fn h(&self) -> f64 {
        self.rect.size.height
    }
    pub fn appear(&self) -> f64 {
        if !self.animate || self.motion.opened.get() == 0 {
            return 1.;
        }
        ease(self.t.saturating_sub(self.motion.opened.get()) as f64 / 310000.)
    }
    pub fn region(&mut self, rect: Rect, action: Action, label: &str) -> f64 {
        let a = rect.origin.x.max(self.clip.origin.x);
        let b = rect.origin.y.max(self.clip.origin.y);
        let w = rect.right().min(self.clip.right()) - a;
        let h = rect.bottom().min(self.clip.bottom()) - b;
        if w <= 0. || h <= 0. {
            return 0.;
        }
        let active = self.motion.hover.borrow().as_ref() == Some(&action);
        let was = self.motion.previous.borrow().as_ref() == Some(&action);
        let t = if self.animate {
            ease(self.t.saturating_sub(self.motion.since.get()) as f64 / 135000.)
        } else {
            1.
        };
        self.map.hits.push(Hit {
            rect: r(a, b, w, h),
            action,
            label: label.to_owned(),
        });
        if active {
            t
        } else if was {
            1. - t
        } else {
            0.
        }
    }
    pub fn button(&mut self, rect: Rect, action: Action, icon: &str, label: &str, active: bool) {
        let pressure = self.motion.pressure(&action, self.t, self.animate);
        let t = self.region(rect, action, label);
        let rect = rect.inset(pressure * 0.85);
        let h = rect.size.height;
        let side = (if h > 32. { 18. } else { 16. }) - pressure * 1.1;
        if active {
            fill(rect, h * 0.32, 0x2c283e)
        } else if t > 0. {
            paint(rect, h * 0.32, WHITE, t * 0.085)
        }
        symbol(
            icon,
            r(rect.cx() - side * 0.5, rect.cy() - side * 0.5, side, side),
            if active { ICE } else { mix(0xadafb9, WHITE, t) },
        )
    }
    pub fn pill(&mut self, rect: Rect, action: Action, title: &str, bright: bool) {
        let pressure = self.motion.pressure(&action, self.t, self.animate);
        let t = self.region(rect, action, title);
        let rad = 10.;
        let rect = rect.inset(0.9 * pressure);
        fill(
            rect,
            rad,
            if bright {
                mix(0xe8ecf5, 0xffffff, t)
            } else {
                mix(0x202126, 0x32353e, t)
            },
        );
        border(rect, rad, WHITE, 0.07, 0.8);
        text(
            title,
            rect,
            13.,
            SEMI,
            if bright { 0x15161a } else { WHITE },
            CENTER,
        )
    }
    pub fn bar(&self, view: Rect, off: f64, max: f64) {
        if max < 1. {
            return;
        }
        let delta = self.t.saturating_sub(self.motion.scroll_at.get());
        if delta > 820_000 {
            return;
        }
        let f = (820_000 - delta) as f64 / 195_000.;
        let full = view.size.height - 12.;
        let h = (full * full / (full + max)).clamp(28., full.max(28.));
        let y = view.origin.y + 6. + (full - h) * (off / max).clamp(0., 1.);
        paint(
            r(view.right() - 7., y, 3.8, h),
            1.9,
            0xcacdd9,
            f.min(1.) * 0.45,
        );
    }
}
pub fn accent(index: usize) -> u32 {
    [0x76ceff, 0xb7a3ff, 0x69e1c0, 0xffbc8e, 0xef94c7][index % 5]
}
pub fn shortcut(rect: Rect, title: &str) {
    fill(rect, 5.5, 0x1e1f24);
    border(rect, 5.5, WHITE, 0.055, 0.8);
    text(title, rect, 11., MED, 0xb0b1bc, CENTER)
}
pub fn status(x: f64, y: f64, ready: bool, online: bool) {
    let c = if ready {
        GO
    } else if online {
        AMBER
    } else {
        LOW
    };
    if online {
        glow(x, y, 10., c, 0.17)
    }
    dot(x, y, 3.3, c)
}
/// Original miniature wallpaper. The waves are clipped inside the panel, so
/// changing icon size or display scale never trims the bezel or the hinge.
fn wallpaper(screen: Rect, tint: u32, phase: f64) {
    clip(screen, screen.size.width * 0.048);
    gradient(
        &path(screen, 0.),
        &[
            mix(tint, 0x050b18, 0.76),
            0x080c19,
            mix(tint, 0x080d18, 0.71),
        ],
        55.,
    );
    let w = screen.size.width;
    let h = screen.size.height;
    let pos = |x: f64, y: f64| p(screen.origin.x + x * w, screen.origin.y + y * h);
    glow(screen.cx() + w * 0.22, screen.cy(), w * 0.5, tint, 0.27);
    for i in 0..21 {
        let d = i as f64 / 20.;
        let line = NSBezierPath::bezierPath();
        line.moveToPoint(pos(-0.15, 0.7 - d * 0.34));
        line.curveToPoint_controlPoint1_controlPoint2(
            pos(1.13, 0.02 + d * 0.48),
            pos(0.52, 1.15 - d * 0.55),
            pos(0.47 + phase * 0.07, 0.15 + d * 0.91),
        );
        line.setLineWidth((w / 121.).max(0.34));
        color(mix(tint, 0xffffff, d * d * 0.84), 0.38 + d * 0.56).setStroke();
        line.stroke()
    }
    restore()
}
pub fn device(rect: Rect, kind: &str, index: usize, phase: f64) {
    let tint = accent(index);
    let scale = rect.size.width / 94.;
    let dx = rect.origin.x;
    let dy = rect.cy() - 32. * scale;
    let pt = |x: f64, y: f64| p(dx + scale * x, dy + scale * y);
    let box_ =
        |x: f64, y: f64, w: f64, h: f64| r(dx + scale * x, dy + scale * y, scale * w, scale * h);
    if matches!(kind, "mini" | "studio" | "mac") {
        for i in (0..=7).rev() {
            let shape = NSBezierPath::bezierPath();
            let pt = |x: f64, y: f64| pt(x, y - 2. + i as f64);
            shape.moveToPoint(pt(7., 32.));
            shape.curveToPoint_controlPoint1_controlPoint2(pt(9., 25.), pt(4., 30.), pt(5., 27.));
            shape.lineToPoint(pt(37., 9.));
            shape.curveToPoint_controlPoint1_controlPoint2(pt(52., 9.), pt(41., 6.5), pt(47., 7.));
            shape.lineToPoint(pt(85., 22.));
            shape.curveToPoint_controlPoint1_controlPoint2(
                pt(87., 30.),
                pt(90., 24.),
                pt(90., 27.),
            );
            shape.lineToPoint(pt(59., 49.));
            shape.curveToPoint_controlPoint1_controlPoint2(
                pt(43., 49.),
                pt(54., 52.),
                pt(49., 52.),
            );
            shape.closePath();
            if i == 0 {
                gradient(&shape, &[0x73767f, 0xc4c7cd, 0xe2e4e6], 246.);
                shape.setLineWidth(0.65 * scale);
                color(0xffffff, 0.65).setStroke();
                shape.stroke()
            } else {
                gradient(
                    &shape,
                    &[0x454954, 0x999ca4, 0x36393f, 0x252730, 0x696d74],
                    0.,
                );
            }
        }
        let logo = NSBezierPath::bezierPath();
        logo.moveToPoint(pt(39., 26.));
        for (u, v) in [(46., 22.5), (55., 26.), (48., 30.), (39., 26.)] {
            logo.lineToPoint(pt(u, v))
        }
        color(0x282b35, 1.).setFill();
        logo.fill();
        let led = pt(39., 49.5);
        dot(led.x, led.y, scale, tint);
        for i in 0..2 {
            let l = i as f64 * 7.;
            line(
                pt(15. + l, 39. + l * 0.46),
                pt(19. + l, 40.8 + l * 0.46),
                0x16171b,
                1.,
                1.4 * scale,
            )
        }
    } else {
        let body = box_(7., 5.5, 80., 51.5);
        fill(body, 4.7 * scale, 0x060607);
        border(body, 4.7 * scale, 0xd1d4d7, 0.94, 1.15 * scale);
        let panel = box_(9.25, 7.7, 75.5, 46.);
        wallpaper(panel, tint, phase);
        if kind == "book" {
            fill(box_(42., 7., 10., 2.8), scale, 0x050608);
            let foot = path(box_(1., 56., 92., 3.7), scale * 1.65);
            gradient(
                &foot,
                &[0x62656b, 0xdbdce0, 0x949498, 0x71757c, 0xe0e2e5, 0x57595e],
                0.,
            );
            fill(box_(37.5, 55.8, 19., 1.7), 0.8 * scale, 0x434751);
        } else {
            fill(box_(41., 56., 12., 4.), 0., 0x85888d);
            fill(box_(34., 60., 26., 1.5), scale, 0xb4b7c1)
        }
    }
}
pub fn spinner(x: f64, y: f64, d: f64, now: u64) {
    for i in 0..10 {
        let phase = (now / 65000 % 10 + i) as f64 * std::f64::consts::TAU / 10.;
        dot(
            x + phase.cos() * d,
            y + phase.sin() * d,
            d * 0.14,
            mix(0x282b35, ICE, i as f64 / 9.),
        )
    }
}
