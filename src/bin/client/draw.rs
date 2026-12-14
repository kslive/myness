//! Library, device browser and viewer chrome. The library never requests a desktop.
use crate::{model::*, surface::Surface, widgets::*, Client, Viewer};
use myness::{apple::*, paint::*, *};
use std::collections::HashMap;

pub const BAR: f64 = 68.;
pub const VIEW_BAR: f64 = 48.;

const ROOT: u32 = 0x0c0c0e;

const SIDE: u32 = 0x09090b;
const INK: u32 = 0xe6e7ea;
const MUTED2: u32 = 0x838792;

pub fn logo_bounds(full: bool) -> Rect {
    r(if full { 16. } else { 89. }, 11., 44., 45.)
}
pub fn logo(full: bool, motion: &Motion, now: u64, animated: bool) {
    let frame = logo_bounds(full);
    let phase = motion.phase(now, animated);
    let throb = (std::f64::consts::PI * phase).sin().powi(2);
    fill(frame, 0., ROOT);
    if throb > 0.001 {
        glow(frame.cx(), frame.cy(), 22., 0x9c80ff, 0.22 * throb)
    }
    brand(frame.inset(5. - throb * 1.7), phase);
}
fn header(app: &Client, v: &mut Canvas) {
    let w = v.w();
    fill(r(0., 0., w, BAR), 0., ROOT);
    let brand = if app.full() { 23. } else { 95. };
    v.region(
        r(brand - 5., 12., 130., 43.),
        Action::Brand,
        t!("Back to Apps", "К приложениям"),
    );
    logo(app.full(), v.motion, v.t, v.animate);
    text(
        "Myness",
        r(brand + 40., 12., 96., 43.),
        20.,
        BOLD,
        WHITE,
        LEFT,
    );
    let mid = (w / 2.).round();
    let track = r(mid - 135., 16., 270., 36.);
    fill(track, 11., 0x191a1f);
    border(track, 11., WHITE, 0.05, 0.75);
    let root = app.nav.root(app.mode);
    let value =
        v.motion
            .moves
            .section
            .to(if root == Mode::Screens { 1. } else { 0. }, v.t, v.animate);
    let thumb = r(
        track.origin.x + 3. + 148. * value,
        19.,
        148. - 32. * value,
        30.,
    );
    gradient(&path(thumb, 8.5), &[0x393b44, 0x2d2f37], 90.);
    border(thumb, 8.5, WHITE, 0.11, 0.8);
    for (mode, icon, title, x, bw) in [
        (
            Mode::Library,
            "square.grid.2x2",
            t!("Apps", "Приложения"),
            3.,
            148.,
        ),
        (
            Mode::Screens,
            "display",
            t!("Screens", "Экраны"),
            151.,
            116.,
        ),
    ] {
        let d = r(track.origin.x + x, 19., bw, 30.);
        let active = root == mode;
        let t = v.region(d, Action::Mode(mode), title);
        if !active && t > 0. {
            paint(d, 8.5, WHITE, 0.045 * t);
        }
        let ink = if active { WHITE } else { mix(MUTED, WHITE, t) };
        let sz = width(title, 13., SEMI);
        let x = d.cx() - (sz + 23.) * 0.5;
        symbol(icon, r(x, d.cy() - 7.5, 15., 15.), ink);
        text(
            title,
            r(x + 22., d.origin.y, sz + 3., 30.),
            13.,
            SEMI,
            ink,
            LEFT,
        );
    }
    let count = app.hosts.iter().filter(|h| h.online()).count();
    let paired = app.hosts.iter().filter(|h| h.trusted()).count();
    if paired != 0 {
        let rect = r(w - 182., 17., 112., 34.);
        let t = v.region(
            rect,
            Action::Mode(Mode::Devices),
            t!("Devices and Access", "Устройства и доступ"),
        );
        if t > 0. || app.mode == Mode::Devices {
            paint(rect, 10., WHITE, 0.075 * t.max(0.65))
        }
        let label = tf!("{count} of {paired} online", "{count} из {paired} в сети");
        let tx = width(&label, 12.5, MED);
        status(rect.cx() - tx * 0.5 - 6., rect.cy(), count > 0, count > 0);
        text(
            &label,
            r(rect.cx() - tx * 0.5 + 5., rect.origin.y, tx + 4., 34.),
            12.5,
            MED,
            if t > 0. { WHITE } else { 0xb9bbc6 },
            LEFT,
        );
        line(p(w - 64., 24.), p(w - 64., 44.), WHITE, 0.1, 1.);
    }
    v.button(
        r(w - 54., 16., 36., 36.),
        Action::Mode(Mode::Settings),
        "gearshape",
        t!("Settings", "Настройки"),
        matches!(app.mode, Mode::Settings | Mode::Quality),
    );
    line(p(0., BAR - 0.5), p(w, BAR - 0.5), WHITE, 0.072, 1.);
}
fn sidebar(app: &Client, v: &mut Canvas) {
    let w = if v.w() < 990. { 213. } else { 244. };
    let h = v.h();
    v.map.side_width = w;
    fill(r(0., BAR, w, h - BAR), 0., SIDE);
    line(p(w - 0.5, BAR), p(w - 0.5, h), WHITE, 0.072, 1.);
    text(
        t!("Macs", "Маки"),
        r(24., BAR + 18., w - 82., 28.),
        14.,
        SEMI,
        0xcacdd5,
        LEFT,
    );
    v.button(
        r(w - 49., BAR + 16., 32., 32.),
        Action::Mode(Mode::Devices),
        "plus",
        t!("Add Mac", "Добавить Mac"),
        false,
    );
    let shelf = if app.viewers.is_empty() { 0. } else { 65. };
    let viewport = r(0., BAR + 58., w - 1., h - BAR - 128. - shelf);
    v.clip = viewport;
    clip(viewport, 0.);
    let compact = w < 230.;
    let dy = if h < 615. { 83. } else { 95. };
    let mut y = viewport.origin.y - app.side_scroll;
    if let Some(idx) = app
        .hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| h.trusted())
        .position(|(idx, _)| idx == app.selected)
    {
        let location = v.motion.moves.selection.to(idx as f64, v.t, v.animate);
        let tint = accent(app.selected);
        let d = r(13., y + dy * location, w - 26., dy - 8.);
        fill(d, 15., 0x191c23);
        clip(d, 15.);
        glow(42., d.cy() + 10., 112., tint, 0.12);
        restore();
        border(d, 15., tint, 0.28, 1.);
    }
    for (i, host) in app.hosts.iter().enumerate().filter(|(_, h)| h.trusted()) {
        let d = r(13., y, w - 26., dy - 8.);
        let hot = v.region(d, Action::Select(i), &host.peer.label);
        let active = i == app.selected;
        let c = accent(i);
        if hot > 0. {
            paint(
                d,
                15.,
                WHITE,
                if active { 0.026 * hot } else { 0.049 * hot },
            );
            clip(d, 15.);
            glow(42., d.cy() + 10., 112., c, 0.05 * hot);
            restore();
        }
        let dw = if compact { 58. } else { 74. };
        let x = if compact { 24. } else { 25. };
        device(
            r(x - 1., d.cy() - dw * 0.38 - hot * 1.6, dw, dw * 0.76),
            &host.peer.kind,
            i,
            hot,
        );
        let tx = x + dw + if compact { 10. } else { 13. };
        let cap = host.peer.label.chars().count() < 6 && i < 9;
        let avail = d.right() - tx - if cap { 42. } else { 10. };
        text(
            &host.peer.label,
            r(tx, d.cy() - 24., avail, 26.),
            if cap { 17. } else { 14. },
            SEMI,
            if active { WHITE } else { INK },
            LEFT,
        );
        if cap {
            text(
                &format!("⌘{}", i + 1),
                r(d.right() - 40., d.cy() - 22., 29., 21.),
                11.,
                MED,
                if active { 0xaeb8c7 } else { 0x6f737f },
                RIGHT,
            )
        }
        status(
            tx + 3.5,
            d.cy() + 13.,
            host.ready() && host.rights.control,
            host.online(),
        );
        text(
            host.status(),
            r(tx + 14., d.cy() + 2., d.right() - tx - 18., 22.),
            12.,
            NORMAL,
            if active { 0xc3c7d0 } else { MUTED },
            LEFT,
        );
        y += dy;
    }
    let add = r(15., y + 4., w - 30., 39.);
    let near = app.hosts.iter().filter(|h| !h.trusted()).count();
    let label = if near > 0 {
        tf!("New Macs  ·  {near}", "Новые Маки  ·  {near}")
    } else {
        t!("Add Mac", "Добавить Mac").into()
    };
    let t = v.region(add, Action::Mode(Mode::Devices), &label);
    if t > 0. {
        paint(add, 11., WHITE, 0.075 * t);
    }
    let ink = if near > 0 { ICE } else { mix(MUTED, WHITE, t) };
    symbol("plus.circle", r(28., add.cy() - 8.5, 17., 17.), ink);
    text(
        &label,
        r(54., add.origin.y, w - 76., 39.),
        13.,
        MED,
        ink,
        LEFT,
    );
    y = add.bottom() + 12.;
    restore();
    v.map.max_side = (y + app.side_scroll - viewport.bottom()).max(0.);
    v.bar(viewport, app.side_scroll, v.map.max_side);
    v.clip = v.rect;
    if shelf > 0. {
        let mut viewers = app.viewers.iter().collect::<Vec<_>>();
        viewers.sort_by_key(|(key, _)| **key);
        let count = viewers.len();
        let limit = if compact { 4 } else { 5 };
        let shown = if count > limit { limit - 1 } else { count };
        let ty = h - 116.;
        line(p(22., ty - 9.), p(w - 22., ty - 9.), WHITE, 0.08, 0.8);
        for (i, (&key, viewer)) in viewers.into_iter().take(shown).enumerate() {
            let slot = r(17. + i as f64 * 42., ty, 40., 43.);
            let hot = v.region(slot, Action::Overview(key), &viewer.title);
            if hot > 0. {
                paint(slot, 10., WHITE, hot * 0.08)
            }
            let host = app
                .hosts
                .iter()
                .enumerate()
                .find(|(_, h)| h.id == viewer.stream.host);
            let item = host.and_then(|(_, host)| {
                viewer
                    .stream
                    .target
                    .as_ref()
                    .and_then(|row| host.app(&row.app))
            });
            let box_ = r(slot.cx() - 17., ty + 3. - hot * 1.7, 34., 34.);
            if let Some(item) = item {
                icon(&app.icons, item, box_)
            } else {
                symbol("display", box_.inset(5.), INK)
            }
            let c = host.map(|(i, _)| accent(i)).unwrap_or(ICE);
            dot(
                slot.cx(),
                slot.bottom() - 4.,
                2.,
                if viewer.stream.reason.is_empty() {
                    c
                } else {
                    MUTED2
                },
            );
        }
        if count > shown {
            let slot = r(17. + shown as f64 * 42., ty, 40., 43.);
            let t = v.region(slot, Action::Sessions, t!("Open Windows", "Открытые окна"));
            fill(slot.inset(2.), 10., mix(0x17181c, 0x272a31, t));
            text(
                &format!("+{}", count - shown),
                slot,
                12.5,
                SEMI,
                INK,
                CENTER,
            )
        }
    }
    line(p(22., h - 62.), p(w - 22., h - 62.), WHITE, 0.08, 0.8);
    let inbox = r(13., h - 52., w - 26., 39.);
    let t = v.region(
        inbox,
        Action::Inbox,
        t!(
            "Show received files in Finder",
            "Показать полученные файлы в Finder"
        ),
    );
    if t > 0. {
        paint(inbox, 10., WHITE, t * 0.08)
    }
    symbol(
        "tray.and.arrow.down",
        r(26., inbox.cy() - 9., 18., 18.),
        mix(MUTED, WHITE, t),
    );
    text(
        t!("Received Files", "Полученные файлы"),
        r(54., inbox.origin.y, w - 79., 39.),
        12.5,
        MED,
        mix(0xb7bac4, WHITE, t),
        LEFT,
    );
}
fn tabs(app: &Client, v: &mut Canvas, x: f64, right: f64) {
    let mut at = x - 5.;
    let y = BAR + 80.;
    let filters = [
        Filter::All,
        Filter::Active,
        Filter::Favorites,
        Filter::Recent,
    ];
    let mut offset = 0.;
    let mut desired = None;
    for f in filters {
        let bw = width(f.title(), 12.5, MED) + 22.;
        if at + offset + bw > right - 89. && f == Filter::Recent {
            break;
        }
        if app.filter == f {
            desired = Some((offset, bw))
        }
        offset += bw + 4.;
    }
    let intent = desired.or_else(|| {
        matches!(app.filter, Filter::Group(_)).then(|| {
            let avail = right - at - offset;
            (
                offset,
                if avail < 156. {
                    30.
                } else {
                    (width(app.filter.title(), 12.5, MED) + 39.).min(avail - 78.)
                },
            )
        })
    });
    if let Some((x, w)) = intent {
        let tx = v.motion.moves.tab.to(x, v.t, v.animate);
        let tw = v.motion.moves.tab_width.to(w, v.t, v.animate);
        let d = r(at + tx, y, tw, 30.);
        fill(d, 9., 0x282a31);
        border(d, 9., WHITE, 0.065, 0.8);
    }
    for f in filters {
        let title = f.title();
        let sw = width(title, 12.5, MED) + 22.;
        if at + sw > right - 89. && f == Filter::Recent {
            break;
        }
        let b = r(at, y, sw, 30.);
        let hot = v.region(b, Action::Filter(f), title);
        let on = app.filter == f;
        if !on && hot > 0. {
            paint(b, 9., 0xffffff, hot * 0.05)
        }
        text(
            title,
            b,
            12.5,
            MED,
            if on { WHITE } else { mix(MUTED, WHITE, hot) },
            CENTER,
        );
        at += sw + 4.;
    }
    let on = matches!(app.filter, Filter::Group(_));
    if right - at >= 156. {
        let title = if on {
            app.filter.title()
        } else {
            t!("Categories", "Категории")
        };
        let b = r(
            at,
            y,
            (width(title, 12.5, MED) + 39.).min(right - at - 78.),
            30.,
        );
        let hot = v.region(
            b,
            Action::Categories,
            t!("Show Categories", "Показать категории"),
        );
        if !on && hot > 0. {
            paint(b, 9., WHITE, 0.05 * hot)
        }
        let c = if on { WHITE } else { mix(MUTED, WHITE, hot) };
        text(
            title,
            r(at + 10., y, b.size.width - 29., 30.),
            12.5,
            MED,
            c,
            LEFT,
        );
        symbol("chevron.down", r(b.right() - 20., b.cy() - 5., 10., 10.), c);
    } else {
        v.button(
            r(at, y, 30., 30.),
            Action::Categories,
            "line.3.horizontal.decrease",
            t!("Categories", "Категории"),
            on,
        )
    }
    let pos = v
        .motion
        .moves
        .layout
        .to(if app.prefs.list { 1. } else { 0. }, v.t, v.animate);
    paint(r(right - 63. + 34. * pos, y, 30., 30.), 8., WHITE, 0.087);
    for (i, icon) in ["square.grid.2x2", "list.bullet"].into_iter().enumerate() {
        let d = r(right - 63. + i as f64 * 34., y, 30., 30.);
        let active = (i == 1) == app.prefs.list;
        let t = v.region(
            d,
            Action::List(i == 1),
            if i == 0 {
                t!("Grid", "Сетка")
            } else {
                t!("List", "Список")
            },
        );
        if !active && t > 0. {
            paint(d, 8., WHITE, t * 0.045)
        }
        symbol(
            icon,
            d.inset(7.),
            if active { WHITE } else { mix(MUTED2, WHITE, t) },
        );
    }
}
pub fn icon(icons: &HashMap<String, R>, app: &App, rect: Rect) {
    if let Some(img) = icons.get(&app.icon_key) {
        image(img, rect, 1.)
    } else {
        let tile = rect.inset(rect.size.width * 0.09);
        fill(tile, tile.size.width * 0.224, 0x24262e);
        let title = app.name.chars().next().unwrap_or('·').to_string();
        text(&title, tile, tile.size.width * 0.43, SEMI, 0xb7becc, CENTER)
    }
}
fn quit_button(v: &mut Canvas, bounds: Rect, h: &Host, item: &App, pending: bool, pinned: bool) {
    let point = v.motion.point.get();
    let action = if pending {
        Action::Ignore
    } else {
        Action::Quit(h.id.clone(), item.id.clone()).in_favorites(pinned)
    };
    let label = if pending {
        tf!("Quitting {}…", "Завершаю {}…", item.name)
    } else {
        tf!(
            "Quit {} on {}",
            "Завершить {} на {}",
            item.name,
            h.peer.label
        )
    };
    let press = v.motion.pressure(&action, v.t, v.animate);
    let hover = v.region(bounds, action, &label);
    let t = if bounds.contains_pt(point) {
        hover.max(0.13)
    } else {
        hover
    };
    let side = if bounds.size.width >= 32. { 26. } else { 21. };
    let rect = r(
        bounds.cx() - side * 0.5,
        bounds.cy() - side * 0.5,
        side,
        side,
    )
    .inset(press * 0.8);
    let radius = rect.size.width * 0.5;
    fill(rect, radius, mix(0x202126, 0x522527, t));
    border(rect, radius, mix(WHITE, 0xff807b, t), 0.11 + 0.22 * t, 0.8);
    if pending {
        spinner(rect.cx(), rect.cy(), 6., v.t);
    } else {
        let inset = if side > 23. { 5.4 } else { 4.4 };
        symbol("power", rect.inset(inset), mix(0xb5b6c0, 0xff8582, t));
    }
}
fn tile(app: &Client, v: &mut Canvas, b: Rect, item: &App, group: Filter, fav: bool) {
    let list = app.prefs.list;
    let i = app.selected;
    let host = &app.hosts[i];
    let pinned = group == Filter::Favorites;
    let count = host.count(&item.id);
    let busy = host.pending.contains(&item.id);
    let running = item.active || count > 0;
    let quit = running && host.can_quit(&item.id);
    let exiting = quit && app.is_quitting(&host.id, &item.id);
    let open = if exiting {
        Action::Ignore
    } else {
        Action::Open(i, item.id.clone()).in_favorites(pinned)
    };
    let pressure = v.motion.pressure(&open, v.t, v.animate);
    let hover = v.region(b, open, &item.name);
    let pointed = b.contains_pt(v.motion.point.get());
    let focus = app
        .highlight
        .as_ref()
        .is_some_and(|(section, id)| *section == group && id == &item.id);
    let t = if pointed { hover.max(0.04) } else { hover };
    if list {
        line(
            p(b.origin.x + 50., b.bottom()),
            p(b.right() - 5., b.bottom()),
            WHITE,
            0.052,
            0.75,
        );
    }
    if t > 0. || pointed || focus {
        paint(
            b,
            12.,
            if focus { 0x77aeff } else { 0xf6f7ff },
            if focus { 0.12 } else { t * 0.055 },
        );
        if focus {
            border(b, 12., ICE, 0.54, 1.)
        }
    }
    let d = if list { 37. } else { 61. + t * 2. };
    let panel = if list {
        r(b.origin.x + 8., b.cy() - d / 2., d, d)
    } else {
        r(b.cx() - d / 2., b.origin.y + 5. - t * 2.2, d, d)
    };
    icon(&app.icons, item, panel.inset(d * 0.032 * pressure));
    if busy {
        let q = if list {
            p(b.right() - 88., b.cy())
        } else {
            p(panel.right() - 4., panel.bottom() - 8.)
        };
        paint(r(q.x - 10., q.y - 10., 20., 20.), 10., 0x090b0f, 0.87);
        spinner(q.x, q.y, 6., v.t);
    }
    let title = if list {
        r(
            b.origin.x + 55.,
            b.origin.y,
            b.size.width - if quit { 233. } else { 205. },
            b.size.height,
        )
    } else {
        r(b.origin.x + 3., b.origin.y + 68., b.size.width - 6., 20.)
    };
    text(
        &item.name,
        title,
        if list { 13.5 } else { 12.7 },
        MED,
        mix(INK, WHITE, t),
        if list { LEFT } else { CENTER },
    );
    if list && count > 0 {
        let cap = i18n::windows(count);
        text(
            &cap,
            r(
                b.right() - if quit { 184. } else { 156. },
                b.origin.y,
                88.,
                b.size.height,
            ),
            12.,
            NORMAL,
            MUTED,
            RIGHT,
        )
    }
    if !list && count > 1 {
        let bx = panel.right() - 12.;
        let by = panel.bottom() - 11.;
        fill(r(bx - 10., by - 9., 21., 18.), 7., 0x343740);
        border(r(bx - 10., by - 9., 21., 18.), 7., 0xffffff, 0.16, 0.8);
        text(
            &count.to_string(),
            r(bx - 10., by - 9., 21., 18.),
            10.,
            SEMI,
            WHITE,
            CENTER,
        );
    }
    if running {
        let pt = if list {
            p(b.right() - if quit { 83. } else { 55. }, b.cy())
        } else {
            p(b.cx(), b.origin.y + 94.)
        };
        dot(pt.x, pt.y, 2.3, if count > 0 { GO } else { 0x858997 });
    }
    if quit {
        let rect = if list {
            r(b.right() - 39., b.cy() - 14., 28., 28.)
        } else {
            r((b.cx() - 43.).max(b.origin.x), b.origin.y, 26., 26.)
        };
        quit_button(v, rect, host, item, exiting, pinned);
    }
    if fav || pointed {
        let star = if list {
            r(
                b.right() - if quit { 67. } else { 39. },
                b.cy() - 14.,
                28.,
                28.,
            )
        } else {
            r(b.right() - 26., b.origin.y + 1., 26., 26.)
        };
        let hot = v.region(
            star,
            Action::Favorite(i, item.id.clone()).in_favorites(pinned),
            if fav {
                t!("Remove from Favorites", "Убрать из избранного")
            } else {
                t!("Add to Favorites", "В избранное")
            },
        );
        symbol(
            if fav { "star.fill" } else { "star" },
            star.inset(6.6),
            if fav {
                0xffcf78
            } else {
                mix(MUTED, WHITE, hot)
            },
        )
    }
}
fn no_results(_v: &Canvas, rect: Rect, icon: &str, title: &str, sub: &str) {
    let cy = rect.cy() - 12.;
    symbol(icon, r(rect.cx() - 20., cy - 51., 40., 40.), LOW);
    text(
        title,
        r(rect.origin.x, cy, rect.size.width, 28.),
        18.,
        SEMI,
        WHITE,
        CENTER,
    );
    text(
        sub,
        r(rect.origin.x, cy + 34., rect.size.width, 23.),
        13.,
        NORMAL,
        MUTED,
        CENTER,
    );
}
fn library(app: &Client, v: &mut Canvas) {
    sidebar(app, v);
    let Some(host) = app.hosts.get(app.selected) else {
        return;
    };
    let side = v.map.side_width;
    let margin = if v.w() < 900. { 22. } else { 31. };
    let x = side + margin;
    let right = v.w() - margin;
    let avail = right - x;
    let searchw = (avail * 0.305).clamp(171., 255.);
    let q = r(right - searchw, BAR + 27., searchw, 34.);
    let title = t!("Apps", "Приложения");
    let size = if avail < 610. { 25. } else { 27. };
    let tx = width(title, size, BOLD);
    text(
        title,
        r(x, BAR + 18., tx + 5., 46.),
        size,
        BOLD,
        WHITE,
        LEFT,
    );
    if q.origin.x > x + tx + 54. && !host.catalog.is_empty() {
        let badge = host.catalog.len().to_string();
        let d = r(x + tx + 11., BAR + 31., width(&badge, 12.5, MED) + 14., 22.);
        fill(d, 7., 0x22242b);
        text(&badge, d, 12.5, MED, 0xb2b6c3, CENTER);
    }
    let hot = v.region(q, Action::Search, t!("Search Apps", "Поиск приложений"));
    fill(q, 10., mix(0x1a1b20, 0x202126, hot));
    border(
        q,
        10.,
        if app.typing { ICE } else { WHITE },
        if app.typing { 0.75 } else { 0.065 },
        1.,
    );
    symbol(
        "magnifyingglass",
        r(q.origin.x + 11., q.origin.y + 9., 15., 15.),
        MUTED,
    );
    v.map.search = r(q.origin.x + 32., q.origin.y + 7., searchw - 74., 21.);
    if app.query.is_empty() && !app.typing {
        text(
            t!("Search", "Поиск"),
            v.map.search,
            13.,
            NORMAL,
            MUTED,
            LEFT,
        );
        shortcut(r(q.right() - 39., q.origin.y + 6.5, 32., 21.), "⌘K");
    } else if !app.query.is_empty() {
        v.button(
            r(q.right() - 31., q.origin.y + 3., 28., 28.),
            Action::Cancel,
            "xmark.circle.fill",
            t!("Clear Search", "Очистить поиск"),
            false,
        );
    }
    tabs(app, v, x, right);
    line(p(x, BAR + 125.5), p(right, BAR + 125.5), WHITE, 0.08, 0.8);
    let view = r(side, BAR + 127., v.w() - side, v.h() - BAR - 127.);
    v.map.body = view;
    if host.catalog.is_empty() && host.loading && host.error.is_empty() && now_us() < 8_000_000 {
        spinner(view.cx(), view.cy() - 14., 11., v.t);
        text(
            t!("Finding apps", "Ищем приложения"),
            r(side, view.cy() + 8., view.size.width, 23.),
            13.,
            MED,
            MUTED,
            CENTER,
        );
        return;
    }
    if !host.online() {
        let sub = if host.error.is_empty() {
            t!(
                "Open Myness Bridge on the same network",
                "Открой Myness Bridge в той же сети"
            )
        } else {
            &host.error
        };
        no_results(
            v,
            r(x, view.origin.y - 24., avail, view.size.height),
            "wifi.slash",
            t!("Mac unavailable", "Мак пока недоступен"),
            sub,
        );
        v.pill(
            r(view.cx() - 69., view.cy() + 42., 138., 34.),
            Action::Reload(app.selected),
            t!("Retry", "Повторить"),
            false,
        );
        return;
    }
    let mut y = view.origin.y + 16. - app.scroll;
    v.clip = view;
    clip(view, 0.);
    if !host.rights.capture || !host.rights.control {
        let need_control = host.rights.capture;
        let d = r(x, y, avail, 48.);
        fill(d, 11., 0x252117);
        symbol(
            "exclamationmark.circle",
            r(x + 15., d.cy() - 9., 18., 18.),
            AMBER,
        );
        text(
            if need_control {
                t!(
                    "Control requires Accessibility access",
                    "Для управления нужен Универсальный доступ"
                )
            } else {
                t!(
                    "Allow Screen Recording in Myness Bridge",
                    "Разреши запись экрана в Myness Bridge"
                )
            },
            r(x + 43., y, avail - 180., 48.),
            12.8,
            MED,
            AMBER,
            LEFT,
        );
        v.pill(
            r(right - 119., y + 8., 110., 32.),
            Action::Access(app.selected, need_control),
            t!("Allow", "Разрешить"),
            false,
        );
        y += 66.;
    }
    let list = app.prefs.list;
    let n = if list {
        1
    } else {
        ((avail + 10.) / 112.).floor().clamp(4., 12.) as usize
    };
    v.map.columns = n;
    let gap = if list { 0. } else { 7. };
    let w = (avail + gap) / n as f64 - gap;
    let h = if list { 51. } else { 105. };
    let history = app.prefs.hosts.get(&host.id);
    let sections = sections(host, history, app.filter, &app.query);
    if sections.is_empty() {
        let (icon, title, sub) = if !app.query.is_empty() {
            (
                "magnifyingglass",
                t!("No results", "Ничего не найдено"),
                t!(
                    "Try another app name or category",
                    "Попробуй другое название или категорию"
                ),
            )
        } else if app.filter == Filter::Favorites {
            (
                "star",
                t!("Favorites will appear here", "Здесь будут избранные"),
                t!(
                    "Select the star next to an app",
                    "Нажми на звезду рядом с приложением"
                ),
            )
        } else if app.filter == Filter::Recent {
            (
                "clock",
                t!("Nothing here yet", "Пока пусто"),
                t!(
                    "Apps you open will appear here",
                    "Здесь появятся приложения, которые ты открывал"
                ),
            )
        } else {
            (
                "square.stack",
                t!("No apps in this list", "Нет приложений в этом списке"),
                t!("Try another category", "Попробуй другую категорию"),
            )
        };
        if host.loading {
            spinner(view.cx(), view.cy(), 11., v.t)
        } else {
            no_results(v, view, icon, title, sub)
        }
    }
    for (group, items) in sections {
        let title = group.title();
        if y + 30. >= view.origin.y && y < view.bottom() {
            text(title, r(x, y, avail - 52., 23.), 15., SEMI, 0xe5e6ed, LEFT);
            let tx = width(title, 15., SEMI);
            text(
                &items.len().to_string(),
                r(x + tx + 9., y + 0.5, 42., 23.),
                12.5,
                MED,
                MUTED2,
                LEFT,
            );
        }
        y += 31.;
        for (j, a) in items.iter().enumerate() {
            let tx = x + (j % n) as f64 * (w + gap);
            let ty = y + (j / n) as f64 * h;
            if ty + h < view.origin.y || ty >= view.bottom() {
                continue;
            }
            let fav = history.is_some_and(|f| f.favorites.contains(&a.id));
            tile(app, v, r(tx, ty, w, h - 3.), a, group, fav);
        }
        y += items.len().div_ceil(n) as f64 * h + 21.;
    }
    restore();
    v.clip = v.rect;
    v.map.max_scroll = (y + app.scroll - view.bottom()).max(0.);
    v.bar(view, app.scroll, v.map.max_scroll);
}

pub fn screen_indices(app: &Client) -> Vec<usize> {
    let slots: Vec<_> = app
        .hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| h.trusted())
        .map(|(i, _)| i)
        .collect();
    let page = app.page.min(slots.len().saturating_sub(1) / 3);
    slots.into_iter().skip(page * 3).take(3).collect()
}
fn screens(app: &Client, v: &mut Canvas) {
    let w = v.w();
    let h = v.h();
    let ids = screen_indices(app);
    let n = ids.len();
    if n == 0 {
        return;
    }
    let all = app.hosts.iter().filter(|h| h.trusted()).count();
    let bounds = r(
        23.,
        BAR + 14.,
        w - 46.,
        h - BAR - if all > 3 { 83. } else { 37. },
    );
    let gap = 16.;
    // In a tall window, stagger two rows. In landscape, line up all screens.
    let cols = if n == 3 && bounds.size.width / bounds.size.height < 1.46 {
        2
    } else {
        n
    };
    let rows = n.div_ceil(cols);
    let bw = (bounds.size.width - gap * (cols - 1) as f64) / cols as f64;
    let bh = (bounds.size.height - gap * (rows - 1) as f64) / rows as f64;
    let max_h = bh.min((bw - 16.) / 1.53 + 63.);
    let rowstep = max_h + gap;
    let y0 = bounds.cy() - (rows as f64 * rowstep - gap) / 2.;
    for (j, &i) in ids.iter().enumerate() {
        let host = &app.hosts[i];
        let c = accent(i);
        let x = if cols == 2 && j == 2 {
            bounds.cx() - bw / 2.
        } else {
            bounds.origin.x + (j % cols) as f64 * (bw + gap)
        };
        let y = y0 + (j / cols) as f64 * rowstep;
        let d = r(x, y, bw, max_h);
        let t = v.region(
            d,
            Action::Desktop(i),
            &tf!("Open screen · {}", "Открыть экран · {}", host.peer.label),
        );
        let panel = r(x + 8., y + 8., bw - 16., max_h - 59.);
        v.map.screens.push((i, panel));
        fill(d, 18., 0x16171b);
        if t > 0. {
            clip(d, 18.);
            glow(d.cx(), d.bottom(), bw * 0.8, c, 0.12 * t);
            restore()
        }
        border(d, 18., if t > 0. { c } else { WHITE }, 0.1 + 0.38 * t, 1.);
        fill(panel, 12., 0x090a0d);
        let stream = app.screens.get(&host.id);
        let opened = app
            .viewers
            .values()
            .any(|v| v.stream.host == host.id && v.stream.target.is_none());
        if opened {
            symbol(
                "macwindow.on.rectangle",
                r(panel.cx() - 20., panel.cy() - 33., 40., 35.),
                c,
            );
            text(
                t!("Go to open window", "Перейти к открытому окну"),
                r(
                    panel.origin.x + 4.,
                    panel.cy() + 6.,
                    panel.size.width - 8.,
                    26.,
                ),
                12.5,
                MED,
                INK,
                CENTER,
            );
        } else if !stream.is_some_and(|s| (s.ready || s.poster) && s.reason.is_empty()) {
            if app.preview {
                wallpaper_sample(panel, i);
            } else if host.ready() && !stream.is_some_and(|s| !s.reason.is_empty()) {
                spinner(panel.cx(), panel.cy(), 9., v.t);
            } else {
                let desc = stream
                    .map(|s| s.reason.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if host.ready() {
                        t!("Connect", "Подключиться")
                    } else if host.online() {
                        t!("Allow Access", "Разрешить доступ")
                    } else {
                        t!("Offline", "Не в сети")
                    });
                device(
                    r(panel.cx() - 35., panel.cy() - 40., 70., 49.),
                    &host.peer.kind,
                    i,
                    t,
                );
                text(
                    &i18n::message(desc),
                    r(
                        panel.origin.x + 10.,
                        panel.cy() + 14.,
                        panel.size.width - 20.,
                        26.,
                    ),
                    12.5,
                    MED,
                    MUTED,
                    CENTER,
                );
            }
        }
        let base = d.bottom() - 25.;
        status(x + 22., base, host.ready(), host.online());
        text(
            &host.peer.label,
            r(x + 36., base - 16., (bw - 172.).max(60.), 32.),
            15.,
            SEMI,
            WHITE,
            LEFT,
        );
        let info = if stream.is_some_and(|s| s.poster) {
            t!("Updating…", "Обновляю…").to_string()
        } else {
            stream
                .filter(|s| s.ready && s.fps > 0)
                .map(|s| tf!("{} fps", "{} кадр/с", s.fps.min(s.max_fps.max(1))))
                .unwrap_or_else(|| host.status().to_string())
        };
        text(
            &info,
            r(d.right() - 143., base - 12., 80., 24.),
            12.,
            MED,
            MUTED,
            RIGHT,
        );
        shortcut(
            r(d.right() - 50., base - 11., 35., 22.),
            &format!("⌘{}", j + 1),
        );
    }
    if all > 3 {
        for (dir, ic, delta) in [(-1, "chevron.left", -79.), (1, "chevron.right", 47.)] {
            v.button(
                r(w / 2. + delta, h - 51., 32., 32.),
                Action::Next(dir),
                ic,
                t!("Change page", "Сменить страницу"),
                false,
            )
        }
        text(
            &format!("{} / {}", app.page + 1, all.div_ceil(3)),
            r(w / 2. - 45., h - 51., 90., 32.),
            13.,
            MED,
            WHITE,
            CENTER,
        );
    }
}
/// Synthetic preview only. Never read or save the user's actual desktop for artwork.
fn wallpaper_sample(rect: Rect, i: usize) {
    let a = accent(i);
    clip(rect, 12.);
    gradient(
        &path(rect, 0.),
        &[mix(a, 0x0b1021, 0.56), 0x111425, 0x090a0f],
        56.,
    );
    glow(rect.cx(), rect.cy(), rect.size.width * 0.42, a, 0.26);
    for j in 0..45 {
        let d = j as f64 / 45.;
        let ph = i as f64 * 1.95;
        let pos = |x: f64, y: f64| {
            p(
                rect.origin.x + x * rect.size.width,
                rect.origin.y + y * rect.size.height,
            )
        };
        let curve = objc2_app_kit::NSBezierPath::bezierPath();
        curve.moveToPoint(pos(-0.15, 0.6 - d * 0.39));
        curve.curveToPoint_controlPoint1_controlPoint2(
            pos(1.1, 0.26 + d * 0.52),
            pos(0.61, 1.36 - d * 0.51 + ph.cos() * 0.43),
            pos(0.53, -0.05 + d * 1.34),
        );
        curve.setLineWidth(1.1);
        color(mix(a, WHITE, d * d), 0.17 + 0.76 * d).setStroke();
        curve.stroke()
    }
    restore()
}
fn devices(app: &Client, v: &mut Canvas) {
    let w = v.w();
    let h = v.h();
    let view = r(0., BAR, w, h - BAR);
    v.map.body = view;
    let bw = (w - 90.).min(662.);
    let x = ((w - bw) / 2.).floor();
    v.clip = view;
    clip(view, 0.);
    let mut y = BAR + 27. - app.scroll;
    let count = app.hosts.iter().filter(|h| h.trusted()).count();
    if count == 0 {
        y += ((h - 650.) * 0.2).max(0.);
        glow(w / 2., y + 75., 225., 0x3768f1, 0.16);
        let a = v.appear();
        for (d, i, kind) in [(-103., 0, "book"), (102., 2, "mini"), (0., 1, "book")] {
            let dw = if i == 1 { 152. } else { 108. };
            device(
                r(
                    w / 2. + d * (0.6 + 0.4 * a) - dw / 2.,
                    y + 40. + if i == 1 { 2. } else { 13. },
                    dw,
                    dw * 0.68,
                ),
                kind,
                i,
                a,
            )
        }
        y += 161.;
        text(
            t!("Nearby Macs", "Твои Маки рядом"),
            r(x, y, bw, 40.),
            28.,
            BOLD,
            WHITE,
            CENTER,
        );
        y += 46.;
        text(
            t!(
                "Open Myness Bridge on another Mac on the same network.",
                "Открой Myness Bridge на другом Маке в этой же сети."
            ),
            r(x, y, bw, 22.),
            14.,
            NORMAL,
            MUTED,
            CENTER,
        );
        y += 23.;
        text(
            t!(
                "Select it below and compare the codes on both screens.",
                "Выбери его ниже и сравни код на обоих экранах."
            ),
            r(x, y, bw, 22.),
            14.,
            NORMAL,
            MUTED,
            CENTER,
        );
        y += 50.;
    } else {
        page_title(app, v, x, y, bw, t!("Macs and Access", "Маки и доступ"));
        y += 44.;
        text(
            t!(
                "Only paired devices can access windows.",
                "Доступ к окнам есть только у подтверждённых устройств."
            ),
            r(x, y, bw, 24.),
            13.5,
            NORMAL,
            MUTED,
            LEFT,
        );
        y += 40.;
    }
    for saved in [true, false] {
        let rows: Vec<_> = app
            .hosts
            .iter()
            .enumerate()
            .filter(|(_, h)| h.trusted() == saved)
            .collect();
        if saved && rows.is_empty() {
            continue;
        }
        text(
            if saved {
                t!("Paired", "Подключённые")
            } else {
                t!("Nearby", "Рядом")
            },
            r(x, y, bw, 24.),
            15.,
            SEMI,
            INK,
            LEFT,
        );
        y += 34.;
        if rows.is_empty() {
            fill(r(x, y, bw, 75.), 14., 0x16171b);
            if !app.unavailable {
                spinner(x + 32., y + 37., 9., v.t)
            } else {
                symbol("wifi.slash", r(x + 20., y + 26., 23., 23.), AMBER)
            }
            text(
                if app.unavailable {
                    t!(
                        "Check Local Network access",
                        "Проверь доступ к локальной сети"
                    )
                } else {
                    t!(
                        "Looking for Macs on the local network",
                        "Поиск Маков в локальной сети"
                    )
                },
                r(x + 60., y, bw - 213., 75.),
                13.,
                MED,
                MUTED,
                LEFT,
            );
            v.pill(
                r(x + bw - 141., y + 21., 126., 33.),
                Action::Network,
                t!("Local Network", "Доступ к сети"),
                false,
            );
            y += 87.;
        }
        for (i, host) in rows {
            let d = r(x, y, bw, 80.);
            fill(d, 14., 0x17181d);
            border(d, 14., WHITE, 0.055, 0.8);
            device(r(x + 18., y + 15., 74., 50.), &host.peer.kind, i, 0.);
            let tx = x + 107.;
            text(
                &host.peer.label,
                r(tx, y + 15., bw - 356., 23.),
                15.,
                SEMI,
                WHITE,
                LEFT,
            );
            let subtitle = if !host.error.is_empty() {
                i18n::message(&host.error).into_owned()
            } else if host.online() {
                format!("{}  ·  Bridge {}", host.status(), host.version)
            } else {
                host.status().to_string()
            };
            text(
                &subtitle,
                r(tx, y + 40., bw - 356., 23.),
                12.5,
                NORMAL,
                if host.online() && host.ready() {
                    GO
                } else {
                    MUTED
                },
                LEFT,
            );
            if saved {
                if host.online() && (!host.rights.control || !host.rights.capture) {
                    v.pill(
                        r(d.right() - 218., y + 24., 110., 32.),
                        Action::Access(i, host.rights.capture),
                        t!("Allow", "Разрешить"),
                        false,
                    );
                } else if !host.online() {
                    v.pill(
                        r(d.right() - 218., y + 24., 110., 32.),
                        Action::Reload(i),
                        t!("Retry", "Повторить"),
                        false,
                    )
                } else {
                    v.pill(
                        r(d.right() - 218., y + 24., 110., 32.),
                        Action::Select(i),
                        t!("Open", "Открыть"),
                        false,
                    )
                }
                v.button(
                    r(d.right() - 94., y + 22., 36., 36.),
                    Action::Rename(i),
                    "pencil",
                    t!("Rename", "Переименовать"),
                    false,
                );
                v.button(
                    r(d.right() - 51., y + 22., 36., 36.),
                    Action::Forget(i),
                    "minus.circle",
                    t!("Forget Mac", "Забыть Mac"),
                    false,
                );
            } else if host.meta.is_none() {
                v.pill(
                    r(d.right() - 156., y + 22., 137., 36.),
                    Action::Pair(i),
                    t!("Connect", "Подключить"),
                    true,
                )
            } else {
                spinner(d.right() - 51., d.cy(), 9., v.t)
            }
            y += 90.;
        }
        y += 24.;
    }
    text(
        t!(
            "To pair another Mac, choose “Pair New Mac” in the Bridge menu.",
            "Для нового подключения выбери «Подключить новый Mac» в меню Bridge."
        ),
        r(x, y, bw, 25.),
        12.5,
        NORMAL,
        MUTED,
        LEFT,
    );
    y += 55.;
    restore();
    v.clip = v.rect;
    v.map.max_scroll = (y + app.scroll - v.h()).max(0.);
    v.bar(view, app.scroll, v.map.max_scroll);
}

fn settings(app: &Client, v: &mut Canvas) {
    let view = r(0., BAR, v.w(), v.h() - BAR);
    v.map.body = view;
    let bw = (v.w() - 90.).min(673.);
    let x = ((v.w() - bw) / 2.).floor();
    v.clip = view;
    clip(view, 0.);
    let mut y = BAR + 26. - app.scroll;
    page_title(app, v, x, y, bw, t!("Settings", "Настройки"));
    text(
        &format!("Myness  ·  {}", BUILD),
        r(x, y, bw, 40.),
        12.5,
        NORMAL,
        MUTED,
        RIGHT,
    );
    y += 58.;
    let local_access = if app.prefs.orca_local && !app.preview && !crate::exercising() {
        Some(access())
    } else {
        None
    };
    let missing = local_access
        .as_ref()
        .is_some_and(|p| !p.capture || !p.control);
    let row = 62.;
    for (index, (glyph, title, sub, action, on)) in [
        (
            "desktopcomputer",
            t!("Macs and Access", "Маки и доступ"),
            t!(
                "Find, rename, or disconnect a Mac",
                "Найти, переименовать или отключить устройство"
            ),
            Action::Mode(Mode::Devices),
            None,
        ),
        (
            "iphone.and.ipad",
            t!("This Mac in Orca", "Этот Mac в Orca"),
            if missing {
                t!(
                    "Allow screen recording and control in macOS",
                    "Нужны запись экрана и управление в macOS"
                )
            } else if app.prefs.orca_local {
                t!(
                    "Apps and desktop available through Myness in Orca",
                    "Окна и экран доступны через плагин Myness"
                )
            } else {
                t!(
                    "Share this Mac with paired Orca clients",
                    "Открывать окна и экран с телефона или планшета"
                )
            },
            Action::ShareLocal,
            Some(app.prefs.orca_local),
        ),
        (
            "slider.horizontal.3",
            t!("Video Quality", "Качество видео"),
            t!(
                "Set a separate mode for each Mac",
                "Отдельный режим для каждого Мака"
            ),
            Action::Mode(Mode::Quality),
            None,
        ),
        (
            "arrow.up.left.and.arrow.down.right",
            t!("Sync Window Size", "Синхронизация размеров"),
            t!(
                "Resize the remote app as you resize this window",
                "Менять размер приложения на другом Маке вместе с этим окном"
            ),
            Action::Fit,
            Some(app.prefs.fit_window),
        ),
        (
            "sparkles",
            t!("Animations", "Анимации"),
            t!(
                "Smooth transitions and highlights",
                "Плавные переходы и подсветка элементов"
            ),
            Action::Animation,
            Some(!app.prefs.quiet),
        ),
        (
            "globe",
            t!("Language", "Язык"),
            t!("Myness interface", "Интерфейс Myness"),
            Action::Language(i18n::current()),
            None,
        ),
        (
            "tray.and.arrow.down",
            t!("Files", "Файлы"),
            t!(
                "Show the folder for received files",
                "Показать папку полученных файлов"
            ),
            Action::Inbox,
            None,
        ),
        (
            "arrow.triangle.2.circlepath",
            t!("Updates", "Обновления"),
            if update::enabled() {
                t!(
                    "Verify the signature before installation",
                    "Проверка подписи перед установкой"
                )
            } else {
                t!(
                    "Local build without an update channel",
                    "Локальная сборка без канала обновлений"
                )
            },
            Action::Update,
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if matches!(index, 0 | 3 | 6) {
            if index > 0 {
                y += 16.
            }
            let group = r(x, y, bw, row * if index == 6 { 2. } else { 3. });
            fill(group, 15., 0x161618);
            border(group, 15., WHITE, 0.060, 0.8);
        } else {
            line(p(x + 54., y), p(x + bw - 18., y), WHITE, 0.07, 0.7)
        }
        let d = r(x, y, bw, row);
        let t = if matches!(action, Action::Language(_)) {
            0.
        } else {
            let mut action_rect = d;
            if missing && action == Action::ShareLocal {
                action_rect.origin.x = d.right() - 78.;
                action_rect.size.width = 78.;
            }
            v.region(action_rect, action.clone(), title)
        };
        if t > 0. {
            paint(d.inset(3.), 11., WHITE, 0.053 * t)
        }
        symbol(glyph, r(x + 18., d.cy() - 10., 20., 20.), 0xc4c9d6);
        text(
            title,
            r(x + 55., y + 10., bw - 200., 23.),
            14.,
            SEMI,
            WHITE,
            LEFT,
        );
        text(
            sub,
            r(
                x + 55.,
                y + 32.,
                bw - if action == Action::ShareLocal && missing {
                    260.
                } else {
                    168.
                },
                22.,
            ),
            12.5,
            NORMAL,
            MUTED,
            LEFT,
        );
        if let Action::Language(choice) = action {
            let track = r(d.right() - 302., d.cy() - 17., 284., 34.);
            fill(track, 10., 0x0c0c0e);
            border(track, 10., WHITE, 0.06, 0.8);
            let u = (track.size.width - 6.) / 3.;
            let slide = v
                .motion
                .moves
                .language
                .to(choice as u8 as f64, v.t, v.animate)
                .clamp(0., 2.);
            let part = |index: f64| r(track.origin.x + 3. + u * index, track.origin.y + 3., u, 28.);
            gradient(&path(part(slide), 8.), &[0x393843, 0x2b2b32], 90.);
            border(part(slide), 8., WHITE, 0.085, 0.8);
            for (j, lang) in i18n::OPTIONS.into_iter().enumerate() {
                let area = part(j as f64);
                let label = lang.label();
                let t = v.region(area, Action::Language(lang), label);
                if t > 0. && lang != choice {
                    paint(area, 8., WHITE, t * 0.08)
                }
                text(
                    label,
                    area,
                    12.,
                    MED,
                    if lang == choice {
                        WHITE
                    } else {
                        mix(MUTED, WHITE, t)
                    },
                    CENTER,
                )
            }
        } else if let Some(on) = on {
            let own = action == Action::Animation;
            let enabled = v.animate || (own && app.system_motion && !app.preview);
            if missing && action == Action::ShareLocal {
                let b = r(d.right() - 184., d.cy() - 14., 106., 28.);
                let title = t!("Permissions…", "Доступы…");
                let t = v.region(b, Action::LocalAccess, title);
                paint(b, 8., ICE, 0.12 + 0.12 * t);
                text(title, b, 12., MED, ICE, CENTER);
            }
            let i = if action == Action::ShareLocal {
                2
            } else {
                usize::from(own)
            };
            let position = v.motion.moves.toggle[i].to(u8::from(on) as f64, v.t, enabled);
            crate::motion::toggle(p(d.right() - 42., d.cy()), position, t)
        } else {
            if action == Action::Mode(Mode::Quality) {
                let level = app
                    .hosts
                    .get(app.selected)
                    .map(|h| app.prefs.level(&h.id))
                    .unwrap_or_default();
                let different = app
                    .hosts
                    .iter()
                    .any(|h| h.trusted() && app.prefs.level(&h.id) != level);
                let summary = if different {
                    t!("Custom", "По Макам")
                } else {
                    levels()[level as usize]
                };
                text(
                    summary,
                    r(d.right() - 127., y, 83., row),
                    13.,
                    MED,
                    MUTED,
                    RIGHT,
                )
            }
            symbol(
                "chevron.right",
                r(d.right() - 33., d.cy() - 7., 14., 14.),
                MUTED,
            );
        }
        y += row;
    }
    y += 12.;
    text(
        t!(
            "Use ⌘C and ⌘V to share the clipboard. Enable audio for each window separately.",
            "Буфер передаётся по ⌘C и ⌘V. Звук включается отдельно для каждого окна."
        ),
        r(x, y + 5., bw, 26.),
        12.5,
        NORMAL,
        MUTED,
        LEFT,
    );
    y += 60.;
    restore();
    v.clip = v.rect;
    v.map.max_scroll = (y - v.h() + app.scroll).max(0.);
    v.bar(view, app.scroll, v.map.max_scroll);
}
pub fn main(app: &Client, v: &mut Canvas) {
    fill(v.rect, 0., ROOT);
    header(app, v);
    if app.mode == Mode::Settings {
        settings(app, v)
    } else if app.mode == Mode::Quality {
        quality(app, v)
    } else if app.mode == Mode::Devices || !app.hosts.iter().any(|h| h.trusted()) {
        devices(app, v)
    } else if app.mode == Mode::Screens {
        screens(app, v)
    } else {
        library(app, v)
    }
    if let Some(m) = app.message.as_ref().filter(|m| m.until > v.t) {
        let open = t!("Show Screen", "Показать экран");
        let extra = if m.screen.is_some() {
            width(open, 13., SEMI) + 30.
        } else {
            0.
        };
        let bw = (width(&m.text, 13., MED) + 42. + extra).min(v.w() - 60.);
        let d = r(v.w() / 2. - bw / 2., v.h() - 61., bw, 42.);
        fill(d, 12., 0x30333b);
        border(d, 12., WHITE, 0.17, 0.8);
        v.region(d, Action::Ignore, &m.text);
        text(
            &m.text,
            r(d.origin.x + 8., d.origin.y, bw - extra - 16., d.size.height),
            13.,
            MED,
            WHITE,
            CENTER,
        );
        if let Some(host) = &m.screen {
            v.pill(
                r(d.right() - extra, d.origin.y + 5., extra - 5., 32.),
                Action::ReviewScreen(host.clone()),
                open,
                true,
            );
        }
    }
}
fn info(stream: &Surface) -> String {
    if !stream.reason.is_empty() {
        return if crate::control::gone(&stream.reason) {
            t!("Closed", "Закрыто").into()
        } else {
            t!("Paused", "Пауза").into()
        };
    }
    if stream.shelved {
        return t!("Show Window", "Показать окно").into();
    }
    if !stream.ready {
        return t!("Connecting…", "Соединение…").into();
    }
    let mut parts = vec![];
    if stream.pixels.0 > 0 {
        parts.push(format!("{} × {}", stream.pixels.0, stream.pixels.1))
    }
    if stream.fps > 0 {
        parts.push(tf!(
            "{} fps",
            "{} кадр/с",
            stream.fps.min(stream.max_fps.max(1))
        ))
    }
    if stream.link.lag > 0 {
        parts.push(tf!("{} ms", "{} мс", stream.link.lag.div_ceil(1000)))
    }
    parts.join("  ·  ")
}
pub fn viewer(app: &Client, viewer: &Viewer, v: &mut Canvas) {
    let stream = &viewer.stream;
    let f = viewer.stage.full();
    let w = v.w();
    let h = v.h();
    let top = VIEW_BAR;
    let visibility = v.motion.moves.toolbar.to(
        if !f || viewer.show_bar { 1. } else { 0. },
        v.t,
        v.animate && f,
    );
    let extent = if f { 0. } else { VIEW_BAR };
    let d = r(0., extent, w, h - extent);
    let cover = if f {
        (visibility.clamp(0., 1.) * top).round()
    } else {
        top
    };
    let offset = cover - top;
    v.map.display = d;
    v.map.cover = if f { cover } else { 0. };
    fill(v.rect, 0., 0x060609);
    if cover > 0. {
        fill(r(0., offset, w, top), 0., ROOT);
        let mut x = if f { 14. } else { 86. };
        if let Some(host) = app.hosts.iter().find(|h| h.id == stream.host) {
            if let Some(item) = stream.target.as_ref().and_then(|row| host.app(&row.app)) {
                icon(&app.icons, item, r(x, offset + 10., 28., 28.));
                x += 34.;
            } else {
                symbol("display", r(x + 1., offset + 15., 19., 18.), MUTED);
                x += 28.
            }
        }
        let quit_target = stream.target.as_ref().and_then(|row| {
            let host = app.hosts.iter().find(|h| h.id == stream.host)?;
            let item = host.app(&row.app)?;
            (host.can_quit(&row.app) && (stream.ready || item.active)).then_some((host, item))
        });
        let extra = if quit_target.is_some() && w >= 535. {
            38.
        } else {
            0.
        };
        let text_width = (w - x - 209. - extra).max(40.);
        let title = viewer
            .message
            .as_ref()
            .filter(|(_, end)| *end > v.t)
            .map(|(msg, _)| msg.as_str())
            .unwrap_or(&viewer.title);
        let has_info = text_width > 459. && viewer.message.is_none();
        let tw = if has_info {
            (text_width * 0.49).min(310.)
        } else {
            text_width
        };
        let show_label = t!("Show Window", "Показать окно");
        if stream.shelved {
            let at = if has_info { x + tw + 6. } else { x };
            v.region(
                r(at, offset, text_width - (at - x), top),
                Action::Raise,
                show_label,
            );
        }
        text(
            if stream.shelved && !has_info {
                show_label
            } else {
                title
            },
            r(x, offset, tw, top),
            13.,
            SEMI,
            if viewer.message.is_some() || stream.shelved && !has_info {
                ICE
            } else {
                INK
            },
            LEFT,
        );
        if has_info {
            text(
                &info(stream),
                r(x + tw + 6., offset, text_width - tw - 12., top),
                11.5,
                MED,
                if stream.shelved { ICE } else { MUTED },
                RIGHT,
            );
        }
        let b = |i: f64| r(w - 48. - i * 38., offset + 7., 34., 34.);
        if let Some((host, item)) = quit_target.filter(|_| extra > 0.) {
            quit_button(
                v,
                b(5.),
                host,
                item,
                app.is_quitting(&host.id, &item.id),
                false,
            );
        }
        v.button(
            b(4.),
            Action::More,
            "ellipsis",
            t!("Window Options", "Управление окном"),
            false,
        );
        if stream.ready && stream.reason.is_empty() {
            v.button(
                b(3.),
                Action::File,
                "arrow.up.doc",
                t!("Send File", "Отправить файл"),
                false,
            );
            v.button(
                b(2.),
                Action::Volume,
                if stream.sound {
                    "speaker.wave.2.fill"
                } else {
                    "speaker.slash"
                },
                t!("Audio", "Звук"),
                stream.sound,
            );
        }
        v.button(
            b(1.),
            Action::Level,
            "slider.horizontal.3",
            t!("Quality and Size", "Качество и размер"),
            false,
        );
        v.button(
            b(0.),
            Action::Maximize,
            if f {
                "arrow.down.forward.and.arrow.up.backward"
            } else {
                "arrow.up.left.and.arrow.down.right"
            },
            t!("Enter Full Screen", "На весь экран"),
            false,
        );
        if let Some((n, total)) = stream.transfer {
            fill(
                r(0., cover - 2., w * n as f64 / (total as f64).max(1.), 2.),
                0.,
                ICE,
            );
        }
    }
    if !stream.reason.is_empty() || !stream.ready {
        let host = app
            .hosts
            .iter()
            .enumerate()
            .find(|(_, h)| h.id == stream.host);
        let item =
            host.and_then(|(_, host)| stream.target.as_ref().and_then(|row| host.app(&row.app)));
        let name = item
            .map(|i| i.name.as_str())
            .unwrap_or(t!("Screen", "Экран"));
        let label = host
            .map(|(_, h)| h.peer.label.as_str())
            .unwrap_or(t!("Mac", "Мак"));
        let color = accent(host.map(|(i, _)| i).unwrap_or_default());
        let quitting = stream
            .target
            .as_ref()
            .is_some_and(|row| app.is_quitting(&stream.host, &row.app));
        let waiting = quitting
            || viewer.opening != 0
            || stream.reason.is_empty() && !stream.shelved
            || viewer.retry_at != 0;
        let y = d.cy() - if waiting { 12. } else { 42. };
        let x = d.cx();
        let phase = if waiting && v.animate {
            (v.t % 1_500_000) as f64 * std::f64::consts::TAU / 1_500_000.
        } else {
            0.
        };
        let side = if d.size.height < 235. { 49. } else { 65. };
        let lift = 2.2 * phase.sin();
        clip(d, 0.);
        glow(x, y + lift, 132., color, 0.09 + 0.022 * phase.sin());
        let b = r(x - side * 0.5, y - side * 0.5 + lift, side, side);
        if let Some(item) = item {
            icon(&app.icons, item, b)
        } else {
            mark(b.inset(6.))
        }
        if waiting {
            let center = y + side * 0.5 + 17.;
            let reason = if quitting {
                t!("Quitting…", "Завершаю…")
            } else if viewer.opening != 0 {
                t!("Reopening", "Открываю снова")
            } else if viewer.retry_at != 0 {
                t!("Reconnecting", "Восстанавливаю связь")
            } else {
                t!("Connecting", "Подключаюсь")
            };
            let tx = width(reason, 13., MED);
            spinner(x - tx / 2. - 10., center, 6., v.t);
            text(
                reason,
                r(x - tx / 2. + 5., center - 12., tx + 5., 24.),
                13.,
                MED,
                INK,
                LEFT,
            );
        } else {
            let closed = viewer.closed();
            let title = if closed || stream.shelved {
                name
            } else {
                t!("Couldn’t connect", "Не удалось подключиться")
            };
            let reason = if stream.shelved {
                tf!("Window hidden on {label}", "Окно скрыто на {label}")
            } else if closed {
                tf!("Window closed on {label}", "Окно закрыто на {label}")
            } else {
                i18n::message(&stream.reason).into_owned()
            };
            let ty = y + side * 0.5 + 3.;
            text(
                title,
                r(d.origin.x + 18., ty, d.size.width - 36., 24.),
                17.,
                SEMI,
                WHITE,
                CENTER,
            );
            text(
                &reason,
                r(d.origin.x + 10., ty + 25., d.size.width - 20., 21.),
                12.8,
                NORMAL,
                MUTED,
                CENTER,
            );
            v.pill(
                r(x - 147., ty + 60., 105., 34.),
                Action::CloseHere,
                t!("Close", "Закрыть"),
                false,
            );
            v.pill(
                r(x - 34., ty + 60., 181., 34.),
                if stream.shelved {
                    Action::Raise
                } else {
                    Action::Reconnect
                },
                if stream.shelved {
                    t!("Show Window", "Показать окно")
                } else if closed {
                    t!("Reopen", "Открыть снова")
                } else {
                    t!("Retry", "Повторить")
                },
                true,
            );
        }
        restore();
    }
}

fn page_title(app: &Client, v: &mut Canvas, x: f64, y: f64, w: f64, title: &str) {
    let prev = match app.nav.parent() {
        Some(Mode::Settings) => t!("Back to Settings", "К настройкам"),
        Some(Mode::Devices) => t!("Back to Devices", "К устройствам"),
        Some(Mode::Screens) => t!("Back to Screens", "К экранам"),
        _ => t!("Back to Apps", "К приложениям"),
    };
    let section = r(x, y + 3., 34., 34.);
    fill(section, 11., 0x1b1d22);
    border(section, 11., WHITE, 0.06, 0.75);
    v.button(section, Action::Back, "chevron.left", prev, false);
    text(title, r(x + 48., y, w - 170., 40.), 25., BOLD, WHITE, LEFT);
}
fn quality(app: &Client, v: &mut Canvas) {
    let view = r(0., BAR, v.w(), v.h() - BAR);
    v.map.body = view;
    let bw = (v.w() - 90.).min(673.);
    let x = ((v.w() - bw) / 2.).floor();
    v.clip = view;
    clip(view, 0.);
    let mut y = BAR + 32. - app.scroll;
    page_title(app, v, x, y, bw, t!("Video Quality", "Качество видео"));
    text(
        t!(
            "Each mode applies to all windows on that Mac.",
            "Режим применяется ко всем окнам выбранного Мака."
        ),
        r(x, y + 44., bw, 22.),
        13.,
        NORMAL,
        MUTED,
        LEFT,
    );
    y += 91.;
    for (i, h) in app.hosts.iter().enumerate().filter(|(_, h)| h.trusted()) {
        let d = r(x, y, bw, 102.);
        fill(d, 16., 0x17181c);
        border(d, 16., WHITE, 0.052, 0.8);
        device(r(x + 18., y + 24., 73., 55.), &h.peer.kind, i, 0.);
        text(
            &h.peer.label,
            r(x + 105., y + 23., 148., 25.),
            16.,
            SEMI,
            WHITE,
            LEFT,
        );
        status(x + 109., y + 63., h.ready() && h.rights.control, h.online());
        text(
            h.status(),
            r(x + 120., y + 51., 132., 24.),
            12.5,
            NORMAL,
            MUTED,
            LEFT,
        );
        let mode = app.prefs.level(&h.id);
        let track = r(d.right() - 392., y + 22., 370., 34.);
        fill(track, 10., 0x0d0e12);
        border(track, 10., WHITE, 0.05, 0.8);
        let step = h.level_slide.to(mode as f64, v.t, v.animate).clamp(0., 3.);
        let slider = r(
            track.origin.x + 3. + 91. * step,
            track.origin.y + 3.,
            91.,
            28.,
        );
        gradient(&path(slider, 8.), &[0x393843, 0x2b2b32], 90.);
        border(slider, 8., WHITE, 0.09, 0.8);
        for (j, label) in levels().into_iter().enumerate() {
            let b = r(
                track.origin.x + 3. + 91. * j as f64,
                track.origin.y + 3.,
                91.,
                28.,
            );
            let active = j as u8 == mode;
            let t = v.region(b, Action::HostQuality(i, j as u8), label);
            if !active && t > 0. {
                paint(b, 8., WHITE, t * 0.08)
            }
            text(
                label,
                b,
                12.5,
                SEMI,
                if active { WHITE } else { mix(MUTED, WHITE, t) },
                CENTER,
            );
        }
        let hint = [
            t!(
                "Adapts to network latency",
                "Подстраивается под задержку в сети"
            ),
            t!(
                "Use less bandwidth on unstable networks · up to 45 fps",
                "Меньше трафика при помехах · до 45 кадр/с"
            ),
            t!(
                "Up to 2048 pixels on the long edge · 60 fps",
                "До 2048 пикселей по длинной стороне · 60 кадр/с"
            ),
            t!(
                "Up to 3840 pixels on the long edge · 60 fps",
                "До 3840 пикселей по длинной стороне · 60 кадр/с"
            ),
        ][mode as usize];
        text(
            hint,
            r(track.origin.x, y + 60., track.size.width, 22.),
            12.,
            NORMAL,
            MUTED,
            RIGHT,
        );
        y += 113.;
    }
    if !app.hosts.iter().any(|h| h.trusted()) {
        v.pill(
            r(x, y, 186., 36.),
            Action::Mode(Mode::Devices),
            t!("Connect a Mac", "Подключить Мак"),
            true,
        );
        y += 55.;
    }
    restore();
    v.clip = v.rect;
    v.map.max_scroll = (y + app.scroll - v.h() + 20.).max(0.);
    v.bar(view, app.scroll, v.map.max_scroll)
}
