//! Small AppKit drawing palette shared by the library, native window chrome and Bridge.
//! Geometry is in points, in a flipped coordinate system (origin at the top left).
use crate::{apple::*, t, tf};
use objc2::{class, msg_send, rc::Retained, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize};
use std::{cell::RefCell, collections::HashMap, io, path::Path};
pub type Rect = NSRect;
pub type Point = NSPoint;
pub type Size = NSSize;
pub const WHITE: u32 = 0xf5f6f9;
pub const MUTED: u32 = 0x9b9da7;
pub const LOW: u32 = 0x777985;
pub const STROKE: u32 = 0x25262b;
pub const ICE: u32 = 0xb9acff;
pub const GO: u32 = 0x66e4bc;
pub const AMBER: u32 = 0xffc478;
pub const RED: u32 = 0xff827c;
pub const BG: u32 = 0x0c0c0e;
pub const NORMAL: f64 = 0.;
pub const MED: f64 = 0.22;
pub const SEMI: f64 = 0.3;
pub const BOLD: f64 = 0.4;
pub const LEFT: u8 = 0;
pub const CENTER: u8 = 1;
pub const RIGHT: u8 = 2;
pub trait Shape {
    fn contains_pt(&self, p: Point) -> bool;
    fn inset(&self, d: f64) -> Rect;
    fn cx(&self) -> f64;
    fn cy(&self) -> f64;
    fn right(&self) -> f64;
    fn bottom(&self) -> f64;
}
impl Shape for Rect {
    fn contains_pt(&self, point: Point) -> bool {
        point.x >= self.origin.x
            && point.y >= self.origin.y
            && point.x < self.right()
            && point.y < self.bottom()
    }
    fn inset(&self, d: f64) -> Rect {
        r(
            self.origin.x + d,
            self.origin.y + d,
            self.size.width - 2. * d,
            self.size.height - 2. * d,
        )
    }
    fn cx(&self) -> f64 {
        self.origin.x + self.size.width / 2.
    }
    fn cy(&self) -> f64 {
        self.origin.y + self.size.height / 2.
    }
    fn right(&self) -> f64 {
        self.origin.x + self.size.width
    }
    fn bottom(&self) -> f64 {
        self.origin.y + self.size.height
    }
}
pub fn color(c: u32, a: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        (c >> 16 & 255) as f64 / 255.,
        (c >> 8 & 255) as f64 / 255.,
        (c & 255) as f64 / 255.,
        a,
    )
}
pub fn mix(x: u32, y: u32, t: f64) -> u32 {
    let t = t.clamp(0., 1.);
    let mut z = 0;
    for b in [0, 8, 16] {
        z |=
            ((((x >> b) & 255) as f64 * (1. - t) + ((y >> b) & 255) as f64 * t).round() as u32) << b
    }
    z
}
pub fn path(rect: Rect, rad: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, rad, rad)
}
pub fn fill(rect: Rect, rad: f64, c: u32) {
    paint(rect, rad, c, 1.)
}
pub fn paint(rect: Rect, rad: f64, c: u32, a: f64) {
    if rect.size.width <= 0. || rect.size.height <= 0. {
        return;
    }
    color(c, a).setFill();
    path(rect, rad).fill();
}
pub fn border(rect: Rect, rad: f64, c: u32, a: f64, t: f64) {
    let curve = path(rect.inset(t / 2.), (rad - t / 2.).max(0.));
    curve.setLineWidth(t);
    color(c, a).setStroke();
    curve.stroke()
}
pub fn line(start: Point, end: Point, c: u32, a: f64, thickness: f64) {
    let v = NSBezierPath::bezierPath();
    v.moveToPoint(start);
    v.lineToPoint(end);
    v.setLineWidth(thickness);
    color(c, a).setStroke();
    v.stroke();
}
pub fn dot(x: f64, y: f64, rad: f64, c: u32) {
    fill(r(x - rad, y - rad, rad * 2., rad * 2.), rad, c)
}
pub fn gradient(shape: &NSBezierPath, colors: &[u32], angle: f64) {
    let v: Vec<_> = colors.iter().map(|&c| color(c, 1.)).collect();
    if let Some(g) =
        NSGradient::initWithColors(NSGradient::alloc(), &NSArray::from_retained_slice(&v))
    {
        g.drawInBezierPath_angle(shape, angle)
    }
}
pub fn glow(x: f64, y: f64, rad: f64, c: u32, a: f64) {
    if let Some(g) = NSGradient::initWithStartingColor_endingColor(
        NSGradient::alloc(),
        &color(c, a),
        &color(c, 0.),
    ) {
        g.drawFromCenter_radius_toCenter_radius_options(
            p(x, y),
            0.,
            p(x, y),
            rad,
            NSGradientDrawingOptions::empty(),
        )
    }
}
pub fn save() {
    unsafe {
        let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
    }
}
pub fn restore() {
    unsafe {
        let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
    }
}
pub fn clip(rect: Rect, rad: f64) {
    save();
    path(rect, rad).addClip()
}
pub fn fit(rect: Rect, aspect: f64) -> Rect {
    let a = aspect.clamp(0.03, 50.);
    let w = rect.size.width.min(rect.size.height * a);
    let h = w / a;
    r(rect.cx() - w / 2., rect.cy() - h / 2., w, h)
}
thread_local! {
    static ATTR:RefCell<HashMap<(u64,u64,u32,u8),R>>=RefCell::new(HashMap::new());
    static SYMBOLS:RefCell<HashMap<(String,u32),R>>=RefCell::new(HashMap::new());
}
fn attrs(size: f64, weight: f64, c: u32, align: u8) -> R {
    ATTR.with(|m|{
        let key=(size.to_bits(),weight.to_bits(),c,align);
        let mut map=m.borrow_mut();if let Some(value)=map.get(&key){return value.clone()}
        if map.len()>600{map.clear()}
        unsafe{
            let font=NSFont::systemFontOfSize_weight(size,weight);
            let paragraph:R=msg_send![class!(NSMutableParagraphStyle),new];
            let _:()=msg_send![&*paragraph,setLineBreakMode:4usize];
            let _:()=msg_send![&*paragraph,setAlignment:match align{CENTER=>1isize,RIGHT=>2isize,_=>0isize}];
            let dict:R=msg_send![class!(NSMutableDictionary),dictionary];
            let _:()=msg_send![&*dict,setObject:&*font,forKey:&*ns("NSFont")];
            let _:()=msg_send![&*dict,setObject:&*color(c,1.),forKey:&*ns("NSColor")];
            let _:()=msg_send![&*dict,setObject:&*paragraph,forKey:&*ns("NSParagraphStyle")];
            map.insert(key,dict.clone());dict
        }
    })
}
pub fn width(title: &str, sz: f64, weight: f64) -> f64 {
    unsafe {
        let size: Size = msg_send![&*ns(title),sizeWithAttributes:&*attrs(sz,weight,WHITE,LEFT)];
        size.width.ceil()
    }
}
pub fn text(title: &str, rect: Rect, sz: f64, weight: f64, c: u32, align: u8) {
    unsafe {
        if title.is_empty() || rect.size.width < 1. || rect.size.height < 1. {
            return;
        }
        let dict = attrs(sz, weight, c, align);
        let v = ns(title);
        let measured: Size = msg_send![&*v,sizeWithAttributes:&*dict];
        let h = measured.height.ceil() + 1.;
        let y = ((rect.cy() - h / 2.) * 2.).round() / 2.;
        let _: () =
            msg_send![&*v,drawInRect:r(rect.origin.x,y,rect.size.width,h),withAttributes:&*dict];
    }
}
pub fn image(img: &O, rect: Rect, opacity: f64) {
    unsafe {
        let _: () = msg_send![img,drawInRect:rect,fromRect:r(0.,0.,0.,0.),operation:2usize,fraction:opacity,respectFlipped:true,hints:nil()];
    }
}
pub fn symbol(name: &str, rect: Rect, c: u32) {
    let value = SYMBOLS.with(|v| {
        let mut cache = v.borrow_mut();
        if cache.len() > 512 {
            cache.clear()
        }
        let key = (name.to_string(), c);
        if let Some(value) = cache.get(&key) {
            return Some(value.clone());
        }
        let img = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None)?;
        let config =
            NSImageSymbolConfiguration::configurationWithPaletteColors(&NSArray::from_slice(&[
                &*color(c, 1.),
            ]));
        let cfg = NSImageSymbolConfiguration::configurationWithPointSize_weight(17., MED);
        let merged = cfg.configurationByApplyingConfiguration(&config);
        let tinted = img.imageWithSymbolConfiguration(&merged)?;
        let item: R = Retained::into_super(tinted).into();
        cache.insert(key, item.clone());
        Some(item)
    });
    if let Some(v) = value {
        let size: Size = unsafe { msg_send![&*v, size] };
        if size.height > 0. {
            image(&v, fit(rect, size.width / size.height), 1.)
        }
    }
}
/// Myness uses the same path for the Dock, the sidebar and the Bridge.
/// During a pulse the crest travels from left to right, then comes to rest.
pub fn mark(rect: Rect) {
    brand(rect, 1.)
}
pub fn brand(rect: Rect, phase: f64) {
    let u = rect.size.width.min(rect.size.height) / 100.;
    let phase = phase.clamp(0., 1.);
    let wave = |offset: f64| {
        let t = ((phase - offset) / 0.67).clamp(0., 1.);
        (std::f64::consts::PI * t).sin().powi(2)
    };
    let left = wave(0.);
    let middle = wave(0.15);
    let right = wave(0.33);
    let point = |x: f64, y: f64| p(rect.cx() + (x - 50.) * u, rect.cy() + (y - 50.) * u);
    let blade = |points: &[(f64, f64)], colors: &[u32], angle: f64| {
        let path = NSBezierPath::bezierPath();
        path.moveToPoint(point(points[0].0, points[0].1));
        for segment in points[1..].as_chunks::<3>().0 {
            let xy = |i: usize| point(segment[i].0, segment[i].1);
            path.curveToPoint_controlPoint1_controlPoint2(xy(2), xy(0), xy(1))
        }
        path.closePath();
        gradient(&path, colors, angle);
    };
    let a = 18. - 8.8 * left;
    let b = 18. - 8.8 * right;
    let c = 73. + 6.2 * middle;
    // The turn of each fold is shared by the blades on either side.
    // Fractional overlap at the join avoids a seam on non-Retina displays.
    blade(
        &[
            (0., 80.),
            (10., 67.),
            (15.3, a + 8.1),
            (27., a + 1.6),
            (30., a + 0.1),
            (38., a + 7.),
            (40., a + 13.),
            (29., a + 14.),
            (32., 81.5),
            (0., 80.),
        ],
        &[0xa48bff, mix(0x9583ff, 0xd4caff, left), 0x4635ae],
        -60.,
    );
    blade(
        &[
            (33., a),
            (46., a),
            (47., c - 16.),
            (58., c - 10.),
            (55., c - 4.),
            (52., c),
            (46., c),
            (32., c),
            (35., a + 14.),
            (27., a + 1.6),
            (28.8, a + 0.6),
            (30.8, a),
            (33., a),
        ],
        &[mix(0xd0c6ff, 0xffffff, left), 0x9a8bff, 0x6353cb],
        72.,
    );
    blade(
        &[
            (46., c),
            (56., c - 9.),
            (57.2, b + 7.6),
            (68., b + 1.6),
            (70., b + 0.6),
            (78., b + 6.),
            (81., b + 12.),
            (71., b + 21.),
            (66., c),
            (46., c),
        ],
        &[0xb9a7ff, mix(0x9680fa, 0xe2d6ff, middle), 0x4938af],
        -55.,
    );
    blade(
        &[
            (74., b),
            (91., b),
            (84., 65.),
            (100., 80.),
            (70., 85.),
            (77., b + 17.),
            (68., b + 1.6),
            (69.8, b + 0.6),
            (71.8, b),
            (74., b),
        ],
        &[
            mix(0xe4ddff, 0xffffff, right),
            mix(0xae9bff, 0xd7caff, right),
            0x8c74fa,
        ],
        55.,
    );
}
pub fn window(
    mtm: MainThreadMarker,
    title: &str,
    w: f64,
    h: f64,
    full: bool,
    resizable: bool,
) -> Retained<NSWindow> {
    let mut style =
        NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
    if resizable {
        style |= NSWindowStyleMask::Resizable
    }
    if full {
        style |= NSWindowStyleMask::FullSizeContentView
    }
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            r(0., 0., w, h),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { win.setReleasedWhenClosed(false) }
    win.setTitle(&ns(title));
    win.setTitlebarAppearsTransparent(full);
    if full {
        win.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    }
    win.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    win.setTabbingMode(NSWindowTabbingMode::Disallowed);
    win.setBackgroundColor(Some(&color(BG, 1.)));
    win.setAcceptsMouseMovedEvents(true);
    unsafe {
        let look: R =
            msg_send![class!(NSAppearance),appearanceNamed:&*ns("NSAppearanceNameDarkAqua")];
        let _: () = msg_send![&*win,setAppearance:&*look];
        let _: () = msg_send![&*win,setRestorable:false];
    }
    let mut flags = NSWindowCollectionBehavior::Managed
        | NSWindowCollectionBehavior::ParticipatesInCycle
        | NSWindowCollectionBehavior::Primary;
    if resizable {
        flags |= NSWindowCollectionBehavior::FullScreenPrimary
    }
    win.setCollectionBehavior(flags);
    win.center();
    win
}
pub fn snapshot(view: &NSView, to: &Path) -> io::Result<()> {
    let b = view.bounds();
    let rep = view
        .bitmapImageRepForCachingDisplayInRect(b)
        .ok_or_else(|| crate::invalid(t!("No image", "Нет изображения")))?;
    view.cacheDisplayInRect_toBitmapImageRep(b, &rep);
    let data = encode_png(&rep).ok_or_else(|| crate::invalid(t!("PNG error", "Ошибка PNG")))?;
    std::fs::write(to, data)
}
pub fn alert(title: &str, subtitle: &str, actions: &[&str]) -> i64 {
    let mtm = MainThreadMarker::new().expect("main queue");
    let modal = NSAlert::new(mtm);
    modal.setMessageText(&ns(title));
    modal.setInformativeText(&ns(subtitle));
    for label in actions {
        modal.addButtonWithTitle(&ns(label));
    }
    modal.runModal() as i64 - 1000
}
pub fn pair_confirm(code: &str, host: bool) -> bool {
    let title = if host {
        t!(
            "Allow access to this Mac?",
            "Разрешить доступ к этому Маку?"
        )
    } else {
        t!("Connect to this Mac?", "Подключиться к Маку?")
    };
    let message=tf!("Compare the codes on both screens\n\n{code}\n\nConfirm only if they match. Myness will be able to view windows, control this Mac, and transfer files.","Сравни код на обоих экранах\n\n{code}\n\nПодтверждай только если коды совпадают. Myness сможет видеть окна, управлять этим Маком и передавать файлы.");
    alert(
        title,
        &message,
        &[t!("Cancel", "Отмена"), t!("Codes Match", "Коды совпадают")],
    ) == 1
}
