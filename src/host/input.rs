//! Window targeting and coordinate conversion based on the approach of OpenUU
//! (MIT © 2026 onekb), using the public Accessibility and CGEvent APIs.
use super::{capture, catalog};
use crate::{apple::*, invalid, key::*, main_sync, Input, Window};
use objc2::msg_send;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSScreen};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::{
    collections::BTreeSet,
    io,
    ptr::null_mut as null,
    time::{Duration, Instant},
};
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CFEqual(left: Ptr, right: Ptr) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> Ptr;
    fn AXUIElementCreateSystemWide() -> Ptr;
    fn AXUIElementCopyElementAtPosition(root: Ptr, x: f32, y: f32, element: *mut Ptr) -> i32;
    fn AXUIElementGetPid(e: Ptr, pid: *mut i32) -> i32;
    fn AXUIElementIsAttributeSettable(e: Ptr, key: Ptr, is_settable: *mut u8) -> i32;
    fn AXUIElementPerformAction(e: Ptr, key: Ptr) -> i32;
    fn AXUIElementSetMessagingTimeout(e: Ptr, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(e: Ptr, key: Ptr, value: *mut Ptr) -> i32;
    fn AXUIElementSetAttributeValue(e: Ptr, key: Ptr, value: Ptr) -> i32;
    fn AXValueGetValue(val: Ptr, ty: u32, dest: Ptr) -> bool;
    fn AXValueCreate(ty: u32, src: Ptr) -> Ptr;
    fn CGEventCreateKeyboardEvent(src: Ptr, code: u16, down: bool) -> Ptr;
    fn CGEventKeyboardSetUnicodeString(event: Ptr, len: usize, s: *const u16);
    fn CGEventCreateMouseEvent(src: Ptr, ty: u32, point: NSPoint, button: u32) -> Ptr;
    fn CGEventCreateScrollWheelEvent2(
        src: Ptr,
        units: u32,
        num: u32,
        v: i32,
        h: i32,
        z: i32,
    ) -> Ptr;
    fn CGEventSetLocation(event: Ptr, point: NSPoint);
    fn CGWarpMouseCursorPosition(point: NSPoint) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: bool) -> i32;
    fn CGEventSetFlags(event: Ptr, flags: u64);
    fn CGEventSetIntegerValueField(event: Ptr, key: u32, value: i64);
    fn CGEventSetType(event: Ptr, ty: u32);
    fn CGEventPost(tap: u32, event: Ptr);
    fn CGEventPostToPid(pid: i32, event: Ptr);
}
fn with_key<T>(k: &str, f: impl FnOnce(Ptr) -> T) -> T {
    let key = ns(k);
    f((&*key as *const objc2_foundation::NSString)
        .cast_mut()
        .cast())
}
unsafe fn attr(obj: Ptr, key: &str) -> Option<Owned> {
    let mut value = Owned(null());
    let rc = with_key(key, |k| AXUIElementCopyAttributeValue(obj, k, &mut value.0));
    (rc == 0 && !value.0.is_null()).then_some(value)
}
unsafe fn set(obj: Ptr, k: &str, value: Ptr) -> bool {
    with_key(k, |key| AXUIElementSetAttributeValue(obj, key, value)) == 0
}
unsafe fn same(obj: Ptr, rect: NSRect) -> bool {
    let (Some(pos), Some(size)) = (attr(obj, "AXPosition"), attr(obj, "AXSize")) else {
        return false;
    };
    let mut pt = NSPoint::default();
    let mut sz = NSSize::default();
    AXValueGetValue(pos.0, 1, (&mut pt as *mut NSPoint).cast())
        && AXValueGetValue(size.0, 2, (&mut sz as *mut NSSize).cast())
        && (rect.origin.x - pt.x).abs() < 3.
        && (rect.origin.y - pt.y).abs() < 3.
        && (rect.size.width - sz.width).abs() < 3.
        && (rect.size.height - sz.height).abs() < 3.
}
/// Never pick an arbitrary other window of this app if mapping is ambiguous.
fn lookup(w: &Window, rect: NSRect) -> Option<(Owned, Owned)> {
    unsafe {
        if w.pid <= 0 || w.id == 0 {
            return None;
        }
        let app = Owned(AXUIElementCreateApplication(w.pid));
        if app.0.is_null() {
            return None;
        }
        AXUIElementSetMessagingTimeout(app.0, 0.18);
        let list = attr(app.0, "AXWindows")?;
        let mut matches = Vec::new();
        for i in 0..CFArrayGetCount(list.0).min(100) {
            let e = CFArrayGetValueAtIndex(list.0, i);
            if let Some(n) = attr(e, "AXWindowNumber") {
                let number: u32 = msg_send![n.0.cast::<O>(), unsignedIntValue];
                if number == w.id {
                    return Some((app, Owned(CFRetain(e))));
                }
                continue;
            }
            if same(e, rect) {
                matches.push(e)
            }
        }
        if matches.len() > 1 {
            matches.retain(|e| {
                let Some(title) = attr(*e, "AXTitle") else {
                    return false;
                };
                let t = title.0.cast::<O>();
                let ok: bool = msg_send![t,isEqual:&*ns(&w.title)];
                ok
            });
        }
        (matches.len() == 1).then(|| (app, Owned(CFRetain(matches[0]))))
    }
}
pub fn raise(w: &Window) -> bool {
    if w.id == 0 {
        return true;
    }
    let Some(rect) = catalog::bounds(w.id, w.pid) else {
        return false;
    };
    let ax = lookup(w, rect);
    let pid = w.pid;
    let restore_emulator =
        !w.visible && w.app == crate::live::ANDROID && catalog::android_owner(pid);
    let active = main_sync(move || {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_some_and(|app| {
            if app.isHidden() {
                app.unhide();
            }
            if restore_emulator && !app.isActive() {
                // Qt has no bundle identifier. Hand off activation to the
                // process that owns the selected window, never a sibling AVD.
                let host = objc2_app_kit::NSApplication::sharedApplication(
                    objc2::MainThreadMarker::new().unwrap(),
                );
                host.activate();
                host.yieldActivationToApplication(&app);
                return app.activateFromApplication_options(
                    &NSRunningApplication::currentApplication(),
                    NSApplicationActivationOptions::empty(),
                );
            }
            app.isActive() || app.activateWithOptions(NSApplicationActivationOptions::empty())
        })
    });
    if let Some((app, e)) = ax {
        unsafe {
            if !w.visible {
                set(e.0, "AXMinimized", kCFBooleanFalse);
            }
            set(app.0, "AXFrontmost", kCFBooleanTrue);
            with_key("AXRaise", |k| AXUIElementPerformAction(e.0, k));
            set(e.0, "AXMain", kCFBooleanTrue);
            set(app.0, "AXFocusedWindow", e.0);
        }
        return true;
    }
    // Some applications expose no AX attributes. Only target their unique, verified window.
    active
        && catalog::snapshot(Some(&w.app))
            .1
            .iter()
            .filter(|row| row.pid == w.pid)
            .count()
            == 1
}
// A staged document has a thumbnail rectangle in WindowServer and a full-size
// rectangle in AX. When AXWindowNumber is absent both lists must independently
// identify exactly one window in this process with the unmodified title.
fn unambiguous_staged<T>(
    w: &Window,
    mut server: impl Iterator<Item = u32>,
    mut accessible: impl Iterator<Item = (T, Option<u32>)>,
) -> Option<T> {
    if w.visible
        || w.title.trim().is_empty()
        || w.title.chars().count() >= 180
        || server.next()? != w.id
        || server.next().is_some()
    {
        return None;
    }
    let (candidate, number) = accessible.next()?;
    (number.is_none_or(|id| id == w.id) && accessible.next().is_none()).then_some(candidate)
}

fn staged_close_target(w: &Window) -> Option<(Owned, Owned)> {
    if w.visible || w.pid <= 0 || w.id == 0 {
        return None;
    }
    let rows = catalog::raw(0)?;
    let server = rows.iter().filter_map(|row| {
        let (pid, id, _) = catalog::geometry(&row)?;
        (pid == w.pid
            && number(&row, "kCGWindowLayer") == 0.
            && obj_string(&row, "kCGWindowName") == w.title)
            .then_some(id)
    });
    unsafe {
        let app = Owned(AXUIElementCreateApplication(w.pid));
        if app.0.is_null() {
            return None;
        }
        AXUIElementSetMessagingTimeout(app.0, 0.18);
        let list = attr(app.0, "AXWindows")?;
        let n = CFArrayGetCount(list.0);
        if !(1..=100).contains(&n) {
            return None;
        }
        let needle = ns(&w.title);
        let accessible = (0..n).filter_map(|i| {
            let e = CFArrayGetValueAtIndex(list.0, i);
            let title = attr(e, "AXTitle")?;
            let exact: bool = msg_send![title.0.cast::<O>(), isEqual:&*needle];
            if !exact {
                return None;
            }
            let number =
                attr(e, "AXWindowNumber").map(|v| msg_send![v.0.cast::<O>(), unsignedIntValue]);
            Some((e, number))
        });
        let item = unambiguous_staged(w, server, accessible)?;
        Some((app, Owned(CFRetain(item))))
    }
}

pub fn close_window(w: &Window) -> bool {
    if !access().control || w.id == 0 {
        return false;
    }
    let Some(rect) = catalog::bounds(w.id, w.pid) else {
        return false;
    };
    let direct = lookup(w, rect);
    let staged = direct.is_none();
    let Some((_app, win)) = direct.or_else(|| staged_close_target(w)) else {
        return false;
    };
    unsafe {
        let Some(close) = attr(win.0, "AXCloseButton") else {
            return false;
        };
        if staged && !staged_close_target(w).is_some_and(|(_, item)| CFEqual(item.0, win.0) != 0) {
            return false;
        }
        if catalog::bounds(w.id, w.pid) != Some(rect) {
            return false;
        }
        with_key("AXPress", |key| AXUIElementPerformAction(close.0, key)) == 0
    }
}
/// AppKit uses lower-left coordinates, AX uses upper-left coordinates on
/// the primary display. Respect the menu bar, Dock and additional monitors.
fn work_area(rect: NSRect) -> NSRect {
    let primary = capture::screen_rect();
    main_sync(move || {
        let mtm = objc2::MainThreadMarker::new().unwrap();
        let mut best = primary;
        let mut max_overlap = 0.;
        for screen in NSScreen::screens(mtm).iter() {
            let area = screen.visibleFrame();
            let top = primary.size.height - area.origin.y - area.size.height;
            let x = (area.origin.x + area.size.width).min(rect.origin.x + rect.size.width)
                - area.origin.x.max(rect.origin.x);
            let y = (top + area.size.height).min(rect.origin.y + rect.size.height)
                - top.max(rect.origin.y);
            let score = x.max(0.) * y.max(0.);
            if score > max_overlap {
                best = r(area.origin.x, top, area.size.width, area.size.height);
                max_overlap = score
            }
        }
        best
    })
}
fn constrained(rect: NSRect, area: NSRect, width: u32, height: u32) -> NSRect {
    let w = width.clamp(160, 16384) as f64;
    let h = height.clamp(105, 16384) as f64;
    let scale = (area.size.width / w)
        .min(area.size.height / h)
        .clamp(0.01, 1.);
    let sz = s((w * scale).round().max(1.), (h * scale).round().max(1.));
    let x = rect
        .origin
        .x
        .min(area.origin.x + area.size.width - sz.width)
        .max(area.origin.x);
    let y = rect
        .origin
        .y
        .min(area.origin.y + area.size.height - sz.height)
        .max(area.origin.y);
    NSRect::new(p(x, y), sz)
}
pub fn resize(w: &Window, width: u32, height: u32) -> bool {
    if !access().control || w.id == 0 || width == 0 || height == 0 {
        return false;
    }
    let Some(rect) = catalog::bounds(w.id, w.pid) else {
        return false;
    };
    let mut desired = constrained(rect, work_area(rect), width, height);
    if rect == desired {
        return true;
    }
    let Some((_app, e)) = lookup(w, rect) else {
        return false;
    };
    unsafe {
        let mut can_size = 0u8;
        if with_key("AXSize", |key| {
            AXUIElementIsAttributeSettable(e.0, key, &mut can_size)
        }) != 0
            || can_size == 0
        {
            return false;
        }
        if attr(e.0, "AXFullScreen").is_some_and(|b| b.0 == kCFBooleanTrue) {
            return false;
        }
        let size = Owned(AXValueCreate(2, (&mut desired.size as *mut NSSize).cast()));
        if size.0.is_null() {
            return false;
        }
        if desired.origin != rect.origin {
            let origin = Owned(AXValueCreate(
                1,
                (&mut desired.origin as *mut NSPoint).cast(),
            ));
            if !origin.0.is_null() {
                set(e.0, "AXPosition", origin.0);
            }
        }
        set(e.0, "AXSize", size.0)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Target,
    Other,
    Confirmation,
    OtherDocument,
    Unavailable,
}

// Localized Window Server owner names can be truncated. Resolve the owner of
// the two full-screen overlay surfaces via its bundle identifier. Even a match
// still requires an independent AX hit on the selected window at this point.
fn overlay(bundle: &str, layer: f64) -> bool {
    matches!(
        (bundle, layer),
        ("com.apple.notificationcenterui", 21.) | ("com.apple.screencaptureui", 24.)
    )
}
fn system_surface(pid: i32, layer: f64) -> bool {
    if pid <= 0 || !matches!(layer, 21. | 24.) {
        return false;
    }
    main_sync(move || {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|a| a.bundleIdentifier())
            .is_some_and(|id| overlay(&id.to_string(), layer))
    })
}
impl Hit {
    fn message(self) -> io::Error {
        invalid(match self {
            Self::Confirmation => {
                "На Маке открыто подтверждение macOS. Открой его экран через «…»."
            }
            Self::OtherDocument => "Впереди другое окно приложения. Выбери его через «…».",
            Self::Unavailable => "Окно пока скрыто. Подними его через «…».",
            _ => "Не удалось вывести окно вперёд. Открой экран через «…».",
        })
    }
}
pub struct Control {
    window: Window,
    rect: NSRect,
    checked: Instant,
    focused: Option<Instant>,
    pressed: Option<Instant>,
    last: NSPoint,
    held: BTreeSet<u16>,
    buttons: BTreeSet<u16>,
    point: NSPoint,
    flags: u64,
}
// Coordinates are fractions of the rendered bounds. Use the full span
// inside the image and keep either endpoint on the selected surface.
fn axis(origin: f64, extent: f64, fraction: f64) -> f64 {
    origin + (extent * fraction.clamp(0., 1.)).min((extent - 1.).max(0.))
}
impl Control {
    pub fn new(w: Window) -> io::Result<Self> {
        let rect = if w.id == 0 {
            capture::screen_rect()
        } else {
            catalog::bounds(w.id, w.pid).ok_or_else(|| invalid("Окно закрыто"))?
        };
        Ok(Self {
            window: w,
            rect,
            checked: Instant::now(),
            focused: None,
            pressed: None,
            last: rect.origin,
            held: BTreeSet::new(),
            buttons: BTreeSet::new(),
            point: rect.origin,
            flags: 0,
        })
    }
    pub fn focus(&mut self) -> io::Result<()> {
        if !access().control {
            return Err(invalid("Для управления включи «Универсальный доступ»"));
        }
        if self.window.id != 0 {
            if !raise(&self.window) {
                self.focused = None;
                return Err(invalid("Не удалось выбрать окно. Нажми на него ещё раз."));
            }
            self.rect = catalog::bounds(self.window.id, self.window.pid)
                .ok_or_else(|| invalid("Окно закрыто"))?;
        }
        self.focused = Some(Instant::now());
        Ok(())
    }
    fn check(&mut self, force: bool) -> io::Result<()> {
        if self.window.id == 0 {
            self.rect = capture::screen_rect();
            return Ok(());
        }
        if force || self.checked.elapsed() > Duration::from_millis(60) {
            self.rect = catalog::bounds(self.window.id, self.window.pid)
                .ok_or_else(|| invalid("Окно закрыто"))?;
            self.checked = Instant::now()
        }
        Ok(())
    }
    // The Window Server, not a process mailbox, performs AppKit mouse hit testing.
    // Re-check the uppermost visible window for an action. Never click through
    // an unrelated overlay or another document of the same application.
    fn ax_hit(&self) -> bool {
        unsafe {
            let system = Owned(AXUIElementCreateSystemWide());
            if system.0.is_null() {
                return false;
            }
            AXUIElementSetMessagingTimeout(system.0, 0.12);
            let mut hit = Owned(null());
            let mut pid = 0;
            if AXUIElementCopyElementAtPosition(
                system.0,
                self.point.x as f32,
                self.point.y as f32,
                &mut hit.0,
            ) != 0
                || hit.0.is_null()
            {
                return false;
            }
            let element = attr(hit.0, "AXWindow");
            let target = element.as_ref().map(|w| w.0).unwrap_or(hit.0);
            // System Settings can host a remote view supplied by a separate
            // extension process. Validate the containing AX window (including
            // its owner) rather than the PID of a leaf in that remote view.
            if AXUIElementGetPid(target, &mut pid) != 0 || pid != self.window.pid {
                return false;
            }
            if let Some(num) = attr(target, "AXWindowNumber") {
                let n: u32 = msg_send![num.0.cast::<O>(), unsignedIntValue];
                return n == self.window.id;
            }
            let Some((_, window)) = lookup(&self.window, self.rect) else {
                return false;
            };
            CFEqual(target, window.0) != 0
        }
    }
    fn hit(&self) -> Hit {
        if self.window.id == 0 {
            return Hit::Target;
        }
        let Some(list) = catalog::front_to_back() else {
            return Hit::Unavailable;
        };
        let mut decoration = false;
        for item in list.iter() {
            if number(&item, "kCGWindowIsOnscreen") == 0. || number(&item, "kCGWindowAlpha") < 0.03
            {
                continue;
            }
            let Some((pid, id, b)) = catalog::geometry(&item) else {
                continue;
            };
            if b.size.width < 2.
                || b.size.height < 2.
                || !crate::paint::Shape::contains_pt(&b, self.point)
            {
                continue;
            }
            let layer = number(&item, "kCGWindowLayer");
            if layer < 0. {
                continue;
            }
            if id == self.window.id && pid == self.window.pid {
                return if !decoration || self.ax_hit() {
                    Hit::Target
                } else {
                    Hit::Other
                };
            }
            if pid == self.window.pid {
                return Hit::OtherDocument;
            }
            // Only try AX validation behind known transparent system decorations.
            // Never ignore a real shield, permission prompt, document or sheet.
            match obj_string(&item, "kCGWindowOwnerName").as_str() {
                "SecurityAgent"
                | "universalAccessAuthWarn"
                | "loginwindow"
                | "UserNotificationCenter"
                | "CoreServicesUIAgent"
                | "AuthenticationServicesAgent" => return Hit::Confirmation,
                "Dock" | "Window Server" | "WindowManager" | "SystemUIServer" if layer > 0. => {
                    decoration = true
                }
                _ if system_surface(pid, layer) => decoration = true,
                _ => return Hit::Other,
            }
        }
        Hit::Unavailable
    }
    fn map(&self, i: &Input) -> NSPoint {
        p(
            axis(self.rect.origin.x, self.rect.size.width, i.x),
            axis(self.rect.origin.y, self.rect.size.height, i.y),
        )
    }
    fn bring_forward(&mut self, i: &Input) -> io::Result<()> {
        match self.hit() {
            Hit::Target => return Ok(()),
            Hit::Confirmation => return Err(Hit::Confirmation.message()),
            _ => {}
        }
        self.focus()?;
        let start = Instant::now();
        loop {
            self.check(true)?;
            self.point = self.map(i);
            let hit = self.hit();
            if hit == Hit::Target {
                return Ok(());
            }
            if hit == Hit::Confirmation
                || start.elapsed() > Duration::from_millis(if i.event == SCROLL { 70 } else { 235 })
            {
                return Err(hit.message());
            }
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    unsafe fn post(&self, event: &Owned, flags: u64, mouse: bool) {
        if event.0.is_null() {
            return;
        }
        CGEventSetFlags(event.0, flags & 0x00ff0000);
        if self.window.id == 0 || mouse {
            CGEventPost(0, event.0)
        } else {
            CGEventPostToPid(self.window.pid, event.0);
        }
    }
    fn mouse(&self, kind: u32, button: u16, n: i32, flags: u64) {
        unsafe {
            let e = Owned(CGEventCreateMouseEvent(
                null(),
                kind,
                self.point,
                button as u32,
            ));
            if e.0.is_null() {
                return;
            }
            CGEventSetIntegerValueField(e.0, 3, button as i64);
            if matches!(kind, 6 | 7 | 27) {
                CGEventSetIntegerValueField(e.0, 4, (self.point.x - self.last.x).round() as i64);
                CGEventSetIntegerValueField(e.0, 5, (self.point.y - self.last.y).round() as i64);
            }
            CGEventSetIntegerValueField(e.0, 1, n.clamp(1, 4) as i64);
            self.post(&e, flags, true)
        }
    }
    fn key(&self, code: u16, down: bool, flags: u64, chars: &str, repeat: bool, mod_change: bool) {
        unsafe {
            let e = Owned(CGEventCreateKeyboardEvent(null(), code, down));
            if e.0.is_null() {
                return;
            }
            if mod_change {
                CGEventSetType(e.0, 12)
            }
            if repeat {
                CGEventSetIntegerValueField(e.0, 8, 1)
            }
            if !chars.is_empty()
                && chars.len() <= 128
                && flags & 0x140000 == 0
                && chars
                    .chars()
                    .all(|c| !c.is_control() && !(0xf700..=0xf8ff).contains(&(c as u32)))
            {
                let utf: Vec<_> = chars.encode_utf16().collect();
                CGEventKeyboardSetUnicodeString(e.0, utf.len(), utf.as_ptr());
            }
            self.post(&e, flags, false)
        }
    }
    pub fn shortcut(&mut self, code: u16) -> io::Result<()> {
        self.check(true)?;
        self.focus()?;
        self.key(code, true, 1 << 20, "", false, false);
        self.key(code, false, 1 << 20, "", false, false);
        Ok(())
    }
    pub fn input(&mut self, i: Input) -> io::Result<()> {
        if i.event == RESET {
            self.reset();
            return Ok(());
        }
        if !i.x.is_finite() || !i.y.is_finite() {
            return Ok(());
        }
        if i.event == FOCUS {
            return self.focus();
        }
        if self.focused.is_none() {
            if i.event == MOVE {
                return Ok(());
            }
            self.focus()?;
        }
        if i.event == DOWN || i.event == KEYDOWN {
            if self
                .focused
                .is_none_or(|t| t.elapsed() > Duration::from_millis(750))
            {
                self.focus()?;
            }
            self.focused = Some(Instant::now());
        }
        self.check(matches!(i.event, DOWN | KEYDOWN))?;
        self.flags = i.flags;
        if i.event <= SCROLL {
            self.last = self.point;
            self.point = self.map(&i);
            if matches!(i.event, DOWN | SCROLL) {
                self.bring_forward(&i)?;
                unsafe {
                    CGWarpMouseCursorPosition(self.point);
                    CGAssociateMouseAndMouseCursorPosition(true);
                }
                if i.event == DOWN {
                    self.mouse(5, 0, 1, i.flags);
                    std::thread::sleep(Duration::from_millis(6));
                }
            }
        }
        match i.event {
            MOVE => {
                let btn = self.buttons.first().copied();
                self.mouse(
                    match btn {
                        Some(0) => 6,
                        Some(1) => 7,
                        Some(_) => 27,
                        _ => 5,
                    },
                    btn.unwrap_or_default(),
                    i.n,
                    i.flags,
                )
            }
            DOWN | UP if i.code < 5 => {
                if i.event == DOWN {
                    let hit = self.hit();
                    if hit != Hit::Target {
                        return Err(hit.message());
                    }
                    self.pressed = Some(Instant::now());
                    self.buttons.insert(i.code);
                } else if !self.buttons.remove(&i.code) {
                    return Ok(());
                } else if let Some(t) = self.pressed.take() {
                    std::thread::sleep(Duration::from_millis(12).saturating_sub(t.elapsed()));
                }
                let ty = match i.code {
                    0 => 1,
                    1 => 3,
                    _ => 25,
                } + u32::from(i.event == UP);
                self.mouse(ty, i.code, i.n, i.flags);
            }
            SCROLL => unsafe {
                let e = Owned(CGEventCreateScrollWheelEvent2(
                    null(),
                    0,
                    2,
                    i.n.clamp(-5000, 5000),
                    i.z.clamp(-5000, 5000),
                    0,
                ));
                if !e.0.is_null() {
                    CGEventSetLocation(e.0, self.point);
                    self.post(&e, i.flags, true)
                }
            },
            KEYDOWN | KEYUP if i.code <= 127 => {
                if i.event == KEYDOWN {
                    self.held.insert(i.code);
                } else if !self.held.remove(&i.code) {
                    return Ok(());
                }
                self.key(i.code, i.event == KEYDOWN, i.flags, &i.text, i.n > 0, false)
            }
            FLAGS if (54..=63).contains(&i.code) => {
                self.key(i.code, i.n != 0, i.flags, "", false, true)
            }
            _ => {}
        }
        Ok(())
    }
    pub fn reset(&mut self) {
        if self.window.id == 0 || catalog::bounds(self.window.id, self.window.pid).is_some() {
            for code in std::mem::take(&mut self.held) {
                self.key(code, false, 0, "", false, false)
            }
            for code in std::mem::take(&mut self.buttons) {
                self.mouse(
                    match code {
                        0 => 2,
                        1 => 4,
                        _ => 26,
                    },
                    code,
                    1,
                    0,
                )
            }
            for (mask, code) in [(1 << 17, 56), (1 << 18, 59), (1 << 19, 58), (1 << 20, 55)] {
                if self.flags & mask != 0 {
                    self.key(code, false, 0, "", false, true)
                }
            }
        }
        self.flags = 0;
        self.focused = None;
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        self.reset()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointer_matches_video_coordinates_and_stays_inside() {
        for (x, w) in [(12., 400.), (-1200., 720.), (0., 301.5)] {
            for f in [0., 0.25, 0.5, 0.75] {
                assert_eq!(axis(x, w, f), x + w * f);
            }
            assert_eq!(axis(x, w, -0.5), x);
            assert_eq!(axis(x, w, 1.), x + w - 1.);
            assert_eq!(axis(x, w, 1.2), x + w - 1.);
        }
        assert_eq!(axis(-12., 1., 0.5), -12.);
    }
    #[test]
    fn staged_close_requires_unique_exact_matches_in_both_lists() {
        let mut w = Window {
            app: "org.example.editor".into(),
            title: "Document".into(),
            id: 4,
            pid: 2,
            w: 150.,
            h: 120.,
            visible: false,
        };
        let select = |w: &Window, ids: &[u32], numbers: &[Option<u32>]| {
            unambiguous_staged(w, ids.iter().copied(), numbers.iter().copied().enumerate())
        };
        assert_eq!(select(&w, &[4], &[None]), Some(0));
        assert_eq!(select(&w, &[4], &[Some(4)]), Some(0));
        assert_eq!(select(&w, &[4], &[Some(9)]), None);
        assert_eq!(select(&w, &[9], &[None]), None);
        assert_eq!(select(&w, &[4, 9], &[None]), None);
        assert_eq!(select(&w, &[4], &[None, None]), None);
        assert_eq!(select(&w, &[], &[None]), None);
        assert_eq!(select(&w, &[4], &[]), None);
        w.visible = true;
        assert_eq!(select(&w, &[4], &[None]), None);
        w.visible = false;
        for title in [" ".into(), "文".repeat(180)] {
            w.title = title;
            assert_eq!(select(&w, &[4], &[None]), None);
        }
    }
    #[test]
    fn transparent_surface_classification() {
        assert!(overlay("com.apple.notificationcenterui", 21.));
        assert!(overlay("com.apple.screencaptureui", 24.));
        assert!(!overlay("com.apple.screencaptureui", 0.));
        assert!(!overlay("com.apple.notificationcenterui", 24.));
        assert!(!overlay("com.apple.SecurityAgent", 21.));
        assert!(!overlay("org.example.notificationcenterui", 21.));
    }
    #[test]
    fn proportional_limit_preserves_shape_and_coordinates() {
        let screen = r(-1440., 32., 1440., 808.);
        let outer = constrained(r(-380., 150., 320., 320.), screen, 1920, 1080);
        assert!(outer.origin.x >= -1440. && outer.origin.x + outer.size.width <= 0.);
        assert!(outer.origin.y >= 32. && outer.origin.y + outer.size.height <= 840.);
        assert!((outer.size.width / outer.size.height - 1920. / 1080.).abs() < 0.002);
        let b = constrained(r(100., 140., 300., 360.), r(0., 24., 1440., 875.), 880, 700);
        assert_eq!(b, r(100., 140., 880., 700.));
    }
}
