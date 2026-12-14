use crate::{
    network::Job,
    surface::normalized,
    widgets::{Action, WindowChoice},
    *,
};
use objc2_app_kit::{NSEvent, NSOpenPanel, NSScreen, NSWorkspace};
use objc2_foundation::NSURL;
use std::path::PathBuf;
const CMD: u64 = 1 << 20;
const CONTROL: u64 = 1 << 18;
const OPTION: u64 = 1 << 19;
const SHIFT: u64 = 1 << 17;
pub fn gone(reason: &str) -> bool {
    ["Окно закрыто", "Окно уже закрыто", "Удалённое окно закрыто"]
        .iter()
        .any(|s| reason.starts_with(s))
}
pub use myness::stage::same_window;
impl Client {
    pub fn choose_window(&mut self, i: usize, app: &str, at: Point) {
        let Some(h) = self.hosts.get(i) else { return };
        let mut windows: Vec<_> = h.windows_for(app).collect();
        if app == SIMULATOR {
            windows.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
        }
        let mut rows: Vec<_> = windows
            .iter()
            .enumerate()
            .map(|(n, w)| {
                (
                    format!(
                        "{}   {}{}",
                        n + 1,
                        w.title,
                        if w.visible {
                            ""
                        } else {
                            t!("  ·  Hidden", "  ·  Скрыто")
                        }
                    ),
                    Action::Window(WindowChoice::new(&h.id, w)),
                )
            })
            .collect();
        if rows.is_empty() || windows.iter().all(|w| !w.visible) {
            rows.insert(
                0,
                (
                    t!("Open", "Открыть").into(),
                    Action::Open(i, app.to_owned()),
                ),
            );
        }
        let quit = h.can_quit(app) && (!windows.is_empty() || h.app(app).is_some_and(|a| a.active));
        if quit || (windows.len() == 1 && h.supports_dismiss() && h.rights.control) {
            rows.push((String::new(), Action::Cancel));
            if windows.len() == 1 && h.supports_dismiss() && h.rights.control {
                rows.push((
                    tf!("Close Window on {}", "Закрыть окно на {}", h.peer.label),
                    Action::CloseRemote(WindowChoice::new(&h.id, windows[0])),
                ));
            }
            if quit && !windows.iter().any(|w| w.visible) {
                rows.push((
                    tf!("Show Screen on {}", "Показать экран {}", h.peer.label),
                    Action::Desktop(i),
                ));
            }
            if quit {
                rows.push((
                    tf!("Quit App on {}", "Завершить приложение на {}", h.peer.label),
                    Action::Quit(h.id.clone(), app.into()),
                ));
            }
        }
        let fav = self
            .prefs
            .hosts
            .get(&h.id)
            .is_some_and(|p| p.favorites.iter().any(|a| a == app));
        rows.push((String::new(), Action::Cancel));
        rows.push((
            (if fav {
                t!("Remove from Favorites", "Убрать из избранного")
            } else {
                t!("Add to Favorites", "Добавить в избранное")
            })
            .into(),
            Action::Favorite(i, app.to_owned()),
        ));
        let anchor = if at.x <= 0. {
            p(self.main.view.bounds().cx(), 209.)
        } else {
            at
        };
        gui::menu(&self.main, anchor, rows)
    }
    pub fn open_viewer(&mut self, i: usize, target: Option<Window>) {
        self.present_viewer(i, target, 0)
    }
    pub fn present_viewer(&mut self, i: usize, target: Option<Window>, owner: u64) {
        self.resume_until = 0;
        self.attach_viewer(i, target, owner, false)
    }
    pub fn attach_viewer(
        &mut self,
        i: usize,
        target: Option<Window>,
        owner: u64,
        background: bool,
    ) {
        let Some(h) = self.hosts.get(i) else { return };
        if !h.ready() {
            if h.online() {
                self.action(0, Action::Access(i, false), Point::default())
            } else {
                self.note(0, t!("Mac offline", "Мак не в сети"))
            }
            return;
        }
        let Some(found) = &h.found else {
            self.note(
                0,
                t!(
                    "Looking for this Mac on the local network",
                    "Ищу Мак в локальной сети"
                ),
            );
            return;
        };
        let existing = operations::viewer_for(
            self.viewers
                .iter()
                .filter(|(_, v)| v.stream.host == h.id)
                .map(|(&id, v)| (id, v.stream.target.as_ref(), v.closed() && v.opening == 0)),
            target.as_ref(),
            owner,
        );
        if let Some(handle) = existing {
            let v = self.viewers.get_mut(&handle).unwrap();
            if !v.stream.reason.is_empty() || (handle == owner && !v.stream.ready) {
                v.stream = Surface::new(
                    &v.stage.view,
                    &self.bus,
                    found,
                    &h.peer.key,
                    target,
                    self.prefs.level(&h.id),
                );
                v.sizing = Default::default();
                if self.prefs.fit_window {
                    v.sized(true)
                }
                v.opening = 0;
                v.retry = 0;
                v.retry_at = 0;
                v.closing = 0;
                v.message = None;
                v.stage.dirty();
            }
            if v.stage.win.isMiniaturized() {
                v.stage.win.deminiaturize(None);
            }
            if !exercising() {
                v.stage.win.makeKeyAndOrderFront(None)
            }
            if v.stream.ready {
                v.stream.focus(true)
            }
            return;
        }
        let label = target
            .as_ref()
            .and_then(|row| h.app(&row.app))
            .map(|a| a.name.as_str())
            .unwrap_or(t!("Screen", "Экран"));
        let title = format!("{}  ·  {}", label, h.peer.label);
        let b = NSScreen::mainScreen(marker())
            .map(|s| s.visibleFrame().size)
            .unwrap_or(s(1440., 860.));
        let base = target
            .as_ref()
            .map(|row| s(row.w, row.h))
            .unwrap_or(s(1280., 800.));
        let scale = ((b.width - 65.) / base.width)
            .min((b.height - draw::VIEW_BAR - 70.) / base.height)
            .min(1.0);
        let size = s(
            (base.width * scale).clamp(420., b.width.max(420.)),
            (base.height * scale + draw::VIEW_BAR).clamp(265., b.height.max(265.)),
        );
        self.next += 1;
        let handle = self.next;
        let stage = Stage::new(handle, &title, size);
        let off = (self.viewers.len() % 5) as f64 * 19.;
        let pos = stage.win.frame().origin;
        if off > 0. {
            stage.win.setFrameOrigin(p(pos.x + off, pos.y - off))
        }
        let q = self.prefs.level(&h.id);
        let stream = if target.is_none() {
            if let Some(mut surf) = self.screens.remove(&h.id).filter(|s| s.reason.is_empty()) {
                surf.resume(&self.bus, found, &h.peer.key);
                surf.attach(&stage.view);
                surf.quality(q);
                surf
            } else {
                Surface::new(&stage.view, &self.bus, found, &h.peer.key, None, q)
            }
        } else {
            Surface::new(
                &stage.view,
                &self.bus,
                found,
                &h.peer.key,
                target.clone(),
                q,
            )
        };
        if let Some(w) = &target {
            self.prefs.history(&h.id).record(&w.app);
            self.changed()
        }
        let win = stage.win.clone();
        let view = stage.view.clone();
        let viewer = Viewer {
            stage,
            stream,
            title,
            message: None,
            show_bar: true,
            last_move: now_us(),
            retry_at: 0,
            retry: 0,
            activation: Default::default(),
            opening: 0,
            closing: 0,
            sizing: Default::default(),
        };
        self.viewers.insert(handle, viewer);
        if exercising() {
            win.setAlphaValue(0.);
            win.setIgnoresMouseEvents(true);
            win.setFrameOrigin(p(180., 116.));
            win.orderBack(None)
        } else if background {
            win.orderBack(None)
        } else {
            win.makeKeyAndOrderFront(None)
        }
        win.makeFirstResponder(Some(&view));
        view.setNeedsDisplay(true);
        self.main.dirty();
    }
    pub fn reconnect(&mut self, handle: u64) {
        let Some(v) = self.viewers.get_mut(&handle) else {
            return;
        };
        let Some(host) = self.hosts.iter().find(|h| h.id == v.stream.host) else {
            return;
        };
        let Some(info) = &host.found else {
            v.note(t!(
                "Waiting for the Mac to connect",
                "Ожидаю подключения Мака"
            ));
            return;
        };
        v.retry = v.retry.saturating_add(1);
        v.retry_at = 0;
        v.sizing = Default::default();
        v.stream = Surface::new(
            &v.stage.view,
            &self.bus,
            info,
            &host.peer.key,
            v.stream.target.clone(),
            v.stream.level,
        );
        v.stage.dirty()
    }
    pub fn upload(&mut self, handle: u64, path: PathBuf) {
        let Some(v) = self.viewers.get_mut(&handle) else {
            return;
        };
        if self.transfers.iter().any(|u| u.owner == handle) {
            v.note(t!(
                "A file transfer is already in progress",
                "Предыдущий файл ещё передаётся"
            ));
            return;
        }
        let Some(h) = self.hosts.iter().find(|h| h.id == v.stream.host) else {
            return;
        };
        let Some(found) = &h.found else {
            v.note(t!("Mac unavailable", "Мак пока недоступен"));
            return;
        };
        let Ok(file) = files::Source::open(&path) else {
            v.note(t!(
                "Choose a single file up to 4 GB",
                "Выбери один обычный файл до 4 ГБ"
            ));
            return;
        };
        let link = Link::start(&self.bus, found, &h.peer.key, Job::Upload(file));
        self.transfers.push(Transfer {
            link,
            owner: handle,
        });
        v.note(t!("Sending…", "Отправляю файл…"))
    }
    fn copy(&mut self, handle: u64, code: u16) {
        if let Some(v) = self.viewers.get_mut(&handle) {
            if code == 9 {
                match clipboard::read() {
                    Ok(clipboard::Item::Content(data)) => {
                        v.stream.link.command(Command::Paste { data });
                    }
                    Ok(clipboard::Item::File(path)) => self.upload(handle, path),
                    Err(e) => v.note(&e.to_string()),
                }
            } else {
                v.stream.copy_until = now_us() + 10_000_000;
                v.stream.link.command(Command::Copy { cut: code == 7 });
            }
        }
    }
    pub fn pointer(&mut self, handle: u64, pt: Point, e: &NSEvent, event: u8) -> bool {
        let flags = e.modifierFlags().bits() as u64;
        let Some(stage) = self.stage(handle) else {
            return false;
        };
        let hit = stage.map.borrow().hit(pt);
        if handle == 0 && event == key::SCROLL {
            let d = e.scrollingDeltaY()
                * if e.hasPreciseScrollingDeltas() {
                    1.
                } else {
                    24.
                };
            let map = self.main.map.borrow();
            if self.mode == Mode::Library && pt.x < map.side_width {
                self.side_scroll = (self.side_scroll - d).clamp(0., map.max_side)
            } else {
                self.scroll = (self.scroll - d).clamp(0., map.max_scroll)
            }
            self.highlight = None;
            self.main.motion.scroll_at.set(now_us());
            self.main.motion.hover(None);
            self.main.dirty();
            return false;
        }
        let click = matches!(event, key::DOWN | key::UP);
        let code = if click {
            e.buttonNumber().clamp(0, 4) as u16
        } else {
            0
        };
        if event == key::MOVE || click {
            stage.over(pt)
        }
        if event == key::UP && code == 0 {
            if let Some(action) = stage.motion.release() {
                if hit.as_ref().is_some_and(|h| h.action == action) {
                    enqueue(Task::Action(handle, action, pt))
                }
                stage.dirty();
                return false;
            }
        }
        if event == key::DOWN {
            if let Some(hit) = hit {
                let act = if code == 1 || flags & CONTROL != 0 {
                    match hit.action.target() {
                        Action::Open(i, app) => Action::Choose(i, app),
                        Action::Quit(host, app) if handle == 0 => {
                            let Some(i) = self.hosts.iter().position(|h| h.id == host) else {
                                return false;
                            };
                            Action::Choose(i, app)
                        }
                        Action::Select(i) => Action::Rename(i),
                        _ => return false,
                    }
                } else {
                    hit.action
                };
                if code != 0 || flags & CONTROL != 0 {
                    enqueue(Task::Action(handle, act, pt))
                } else {
                    stage.motion.press(act);
                    stage.dirty()
                }
                return false;
            }
        }
        if handle == 0 {
            return event == key::DOWN && pt.y < draw::BAR;
        }
        let Some(v) = self.viewers.get_mut(&handle) else {
            return false;
        };
        if event == key::MOVE {
            if pt.y < draw::VIEW_BAR + 12. {
                v.last_move = now_us();
            }
            if pt.y < 8. && !v.show_bar && v.stage.full() && v.stream.buttons == 0 {
                v.show_bar = true;
                v.stage.dirty();
                crate::wake();
                return false;
            }
        }
        let stream = &mut v.stream;
        if stream.buttons == 0 && pt.y < v.stage.map.borrow().cover {
            return false;
        }
        if stream.checking && !stream.shelved {
            return false;
        }
        if stream.shelved {
            // A click can reveal the window. It must not be replayed into the
            // app that currently owns the remote desktop.
            if event == key::DOWN {
                v.activation.cancel();
                stream.focus(true);
            }
            return false;
        }
        let Some((x, y)) = normalized(stream.rect, pt, stream.buttons != 0) else {
            return event == key::DOWN && pt.y < draw::VIEW_BAR && v.show_bar;
        };
        if !v.stage.win.isKeyWindow() && event == key::MOVE {
            return false;
        }
        let mut n = 0;
        let mut z = 0;
        if event == key::SCROLL {
            let k = if e.hasPreciseScrollingDeltas() {
                1.
            } else {
                14.
            };
            n = (e.scrollingDeltaY() * k).round() as i32;
            z = (e.scrollingDeltaX() * k).round() as i32;
            if n == 0 && z == 0 {
                return false;
            }
        } else if click {
            n = e.clickCount().clamp(1, 4) as i32;
            if event == key::DOWN {
                stream.buttons |= 1 << code;
            } else {
                if stream.buttons & (1 << code) == 0 {
                    return false;
                }
                stream.buttons &= !(1 << code);
            }
        }
        if !stream.keys && event != key::MOVE {
            stream.focus(true)
        }
        stream.input(Input {
            event,
            flags,
            x,
            y,
            code,
            n,
            z,
            text: String::new(),
        });
        false
    }

    pub fn keyboard(&mut self, handle: u64, e: &NSEvent, event: u8, equivalent: bool) -> bool {
        let flags = e.modifierFlags().bits() as u64;
        let code = e.keyCode();
        let cmd = flags & CMD != 0;
        if equivalent && !cmd && flags & CONTROL == 0 {
            return false;
        }
        let press = event == key::KEYDOWN;
        let invoke = |a| {
            enqueue(Task::Action(handle, a, Point::default()));
            true
        };
        if handle == 0 {
            if !press {
                return false;
            }
            if cmd {
                if code == 40 {
                    return invoke(Action::Search);
                }
                if code == 33 && self.nav.parent().is_some() {
                    return invoke(Action::Back);
                }
                if code == 15 {
                    return invoke(Action::Reload(self.selected));
                }
                if let Some(idx) = [18, 19, 20, 21, 23, 22, 26, 28, 25]
                    .iter()
                    .position(|k| *k == code)
                {
                    if self.mode == Mode::Screens {
                        if let Some(&i) = draw::screen_indices(self).get(idx) {
                            return invoke(Action::Desktop(i));
                        }
                    } else if self.hosts.get(idx).is_some_and(|h| h.trusted()) {
                        return invoke(Action::Select(idx));
                    }
                }
                return false;
            }
            if code == 53 {
                return invoke(if self.nav.parent().is_some() {
                    Action::Back
                } else {
                    Action::Cancel
                });
            }
            if self.mode == Mode::Library && matches!(code, 36 | 76 | 123..=126) {
                let Some(host) = self.hosts.get(self.selected) else {
                    return false;
                };
                let cols = self.main.map.borrow().columns.max(1);
                let items: Vec<_> = sections(
                    host,
                    self.prefs.hosts.get(&host.id),
                    self.filter,
                    &self.query,
                )
                .into_iter()
                .flat_map(|(group, rows)| rows.into_iter().map(move |a| (group, &a.id)))
                .collect();
                if items.is_empty() {
                    return false;
                }
                let pos = self
                    .highlight
                    .as_ref()
                    .and_then(|(group, id)| items.iter().position(|x| *x == (*group, id)));
                if code == 36 || code == 76 {
                    return invoke(Action::Open(
                        self.selected,
                        items[pos.unwrap_or(0)].1.clone(),
                    ));
                }
                let step = match code {
                    123 => -1,
                    124 => 1,
                    125 => cols as isize,
                    _ => -(cols as isize),
                };
                let idx = pos
                    .map(|old| old.saturating_add_signed(step).min(items.len() - 1))
                    .unwrap_or(0);
                self.highlight = Some((items[idx].0, items[idx].1.clone()));
                self.main.dirty();
                return true;
            }
            return false;
        }
        if cmd && (matches!(code, 12 | 13 | 46 | 4 | 43 | 29) || flags & CONTROL != 0 && code == 3)
        {
            return false;
        }
        if self
            .viewers
            .get(&handle)
            .is_some_and(|v| v.stream.shelved || v.stream.checking)
        {
            if press && code == 53 && self.viewers[&handle].stage.full() {
                return invoke(Action::Maximize);
            }
            if press && code == 36 && !e.isARepeat() {
                return invoke(Action::Raise);
            }
            return true;
        }
        if cmd && matches!(code, 7..=9) && flags & (SHIFT | CONTROL | OPTION) == 0 {
            if press && !e.isARepeat() {
                self.copy(handle, code);
            }
            return true;
        }
        let Some(v) = self.viewers.get_mut(&handle) else {
            return false;
        };
        if code == 53 && v.stage.full() && press {
            return invoke(Action::Maximize);
        }
        if !v.stream.ready {
            return false;
        }
        let n = if event == key::FLAGS {
            let flag = match code {
                54 | 55 => CMD,
                56 | 60 => SHIFT,
                58 | 61 => OPTION,
                59 | 62 => CONTROL,
                57 => 1 << 16,
                63 => 1 << 23,
                _ => 0,
            };
            i32::from(flags & flag != 0)
        } else {
            i32::from(press && e.isARepeat())
        };
        let text = if press && !cmd {
            e.characters().map(|x| x.to_string()).unwrap_or_default()
        } else {
            String::new()
        };
        v.stream.input(Input {
            event,
            flags,
            code,
            n,
            x: 0.,
            y: 0.,
            z: 0,
            text,
        });
        true
    }
    pub fn action(&mut self, handle: u64, action: Action, pt: Point) {
        let host_id = self
            .viewers
            .get(&handle)
            .map(|v| v.stream.host.clone())
            .or_else(|| self.hosts.get(self.selected).map(|h| h.id.clone()))
            .unwrap_or_default();
        match action {
            Action::Pinned(inner) => return self.action(handle, *inner, pt),
            Action::Language(locale) => {
                if !exercising() && i18n::change(&store(), locale).is_err() {
                    self.note(
                        0,
                        t!("Couldn’t save settings", "Не удалось сохранить настройки"),
                    );
                    return;
                }
                if exercising() {
                    i18n::apply(locale);
                    #[cfg(feature = "qa")]
                    qa::refresh_menus();
                } else {
                    gui::refresh_menus()
                }
                self.main.over(p(-1., -1.));
                self.message = None;
                for viewer in self.viewers.values_mut() {
                    if viewer.stream.target.is_none() {
                        if let Some(h) = self.hosts.iter().find(|h| h.id == viewer.stream.host) {
                            viewer.title =
                                format!("{}  ·  {}", t!("Screen", "Экран"), h.peer.label);
                            viewer.stage.win.setTitle(&ns(&viewer.title))
                        }
                    }
                    viewer.message = None;
                    viewer.stage.over(p(-1., -1.));
                    viewer.stage.dirty()
                }
                self.main.dirty();
            }
            Action::Brand => {
                self.main.motion.signal();
                self.mode(Mode::Library);
                self.main.dirty()
            }
            Action::Mode(m) => {
                if m == self.mode && matches!(m, Mode::Settings | Mode::Devices) {
                    self.back()
                } else {
                    self.mode(m)
                }
            }
            Action::Back => self.back(),
            Action::HostQuality(i, q) => {
                if let Some(h) = self.hosts.get(i) {
                    let id = h.id.clone();
                    let q = q.min(3);
                    self.prefs.history(&id).quality = q;
                    for viewer in self.viewers.values_mut().filter(|v| v.stream.host == id) {
                        viewer.stream.quality(q);
                    }
                    self.changed();
                }
            }
            Action::Select(i) => self.select(i),
            Action::Pair(i) => {
                if let Some(h) = self.hosts.get_mut(i) {
                    if let Some(found) = &h.found {
                        if !h.trusted() && h.meta.is_none() {
                            h.error.clear();
                            h.meta = Some(Link::start(
                                &self.bus,
                                found,
                                "",
                                Job::Library { pair: true },
                            ))
                        }
                    }
                }
            }
            Action::Rename(i) => {
                if let Some(h) = self.hosts.get_mut(i) {
                    if let Some(name) = gui::rename(&h.peer.label) {
                        if edit(&store(), |list| {
                            if let Some(item) = list.iter_mut().find(|p| p.key == h.peer.key) {
                                item.label = name.clone()
                            }
                        })
                        .is_ok()
                        {
                            h.peer.label = name;
                        }
                    }
                }
            }
            Action::Forget(i) => {
                if let Some(h) = self.hosts.get(i) {
                    if alert(t!("Forget this Mac?","Забыть этот Мак?"),t!("Its windows will close on this device. You’ll need to compare codes to pair again.","Его окна закроются на этом устройстве. Для нового подключения понадобится сверить код."),&[t!("Cancel","Отмена"),t!("Forget","Забыть")])==1&&forget(&store(),&h.peer.key).is_ok(){
                    let id=h.id.clone();self.quitting.retain(|q|q.host!=id);self.nav.remove(&id);self.prefs.hosts.remove(&id);self.screens.remove(&id);
                    for v in self.viewers.values().filter(|v|v.stream.host==id){v.stage.win.close()}
                    let info=self.hosts.remove(i).found;
                    if let Some(info)=info{self.hosts.push(Host::discovered(info))}
                    self.selected=0;self.prefs.selected=self.hosts.first().map(|h|h.id.clone()).unwrap_or_default();
                    self.changed();
                }
                }
            }
            Action::Access(i, control) => {
                if let Some(h) = self.hosts.get(i) {
                    h.command(Command::Permission { control });
                    self.note(
                        0,
                        t!(
                            "Confirm access on the selected Mac",
                            "Подтверди разрешение на выбранном Маке"
                        ),
                    )
                }
            }
            Action::Reload(i) => {
                if let Some(h) = self.hosts.get_mut(i) {
                    if !h.command(Command::Catalog) {
                        h.retry_at = 0;
                        h.error.clear();
                    }
                    h.loading = true;
                }
            }
            Action::Filter(f) => self.layout(f, self.prefs.list),
            Action::Categories => {
                let mut entries: Vec<_> = categories()
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (c.to_string(), Action::Filter(Filter::Group(i as u8))))
                    .collect();
                entries.insert(
                    0,
                    (
                        t!("All Categories", "Все категории").into(),
                        Action::Filter(Filter::All),
                    ),
                );
                gui::menu(&self.main, pt, entries)
            }
            Action::List(flag) => self.layout(self.filter, flag),
            Action::SearchSubmit => {
                let value = self.search.stringValue().to_string();
                if self.mode != Mode::Library || value.trim().is_empty() {
                    return;
                }
                if value != self.query {
                    self.update_query(value)
                }
                if let Some(h) = self.hosts.get(self.selected) {
                    let found = sections(h, self.prefs.hosts.get(&h.id), self.filter, &self.query)
                        .into_iter()
                        .flat_map(|(_, items)| items)
                        .next()
                        .map(|item| item.id.clone());
                    if let Some(id) = found {
                        self.main.win.makeFirstResponder(Some(&self.main.view));
                        self.action(0, Action::Open(self.selected, id), pt)
                    }
                }
            }
            Action::Search => {
                if self.mode != Mode::Library {
                    self.mode(Mode::Library)
                }
                self.search.setHidden(false);
                self.main.win.makeFirstResponder(Some(&self.search));
                unsafe { self.search.selectText(None) };
            }
            Action::Open(i, app) => {
                if let Some(h) = self.hosts.get_mut(i) {
                    if !h.ready() {
                        self.note(
                            0,
                            t!(
                                "Check Screen Recording access in Myness Bridge",
                                "Проверь доступ к экрану в Myness Bridge"
                            ),
                        );
                        return;
                    }
                    if h.pending.contains(&app)
                        || self.quitting.iter().any(|q| q.host == h.id && q.app == app)
                    {
                        return;
                    }
                    // Simulator's device set can change while its process stays alive.
                    // Refresh it on every open before showing the window picker.
                    if app != SIMULATOR
                        && h.windows_for(&app).filter(|w| w.visible).nth(1).is_some()
                    {
                        self.choose_window(i, &app, pt)
                    } else if !h.request(Command::Launch { app }, 0) {
                        self.note(
                            0,
                            t!(
                                "Can’t reach the selected Mac",
                                "Нет связи с выбранным Маком"
                            ),
                        )
                    }
                }
            }
            Action::Choose(i, app) => self.choose_window(i, &app, pt),
            Action::Window(choice) => {
                let Some(i) = self.hosts.iter().position(|h| h.id == choice.host) else {
                    return;
                };
                let h = &self.hosts[i];
                let Some(row) = h.windows.iter().find(|w| choice.matches(&h.id, w)).cloned() else {
                    self.note(
                        0,
                        t!(
                            "The window changed. Select the app again.",
                            "Окно изменилось. Выбери приложение ещё раз."
                        ),
                    );
                    return;
                };
                if !row.visible && h.count(&row.app) == 1 {
                    self.action(0, Action::Open(i, row.app), pt)
                } else {
                    self.open_viewer(i, Some(row))
                }
            }
            Action::Favorite(i, app) => {
                if let Some(h) = self.hosts.get(i) {
                    self.prefs.history(&h.id).toggle(&app);
                    self.changed()
                }
            }
            Action::Desktop(i) => self.open_viewer(i, None),
            Action::Ignore => {}
            Action::ReviewScreen(id) => {
                if self
                    .message
                    .as_ref()
                    .is_some_and(|m| m.screen.as_ref() == Some(&id) && m.until > now_us())
                {
                    self.message = None;
                    if let Some(i) = self.hosts.iter().position(|h| h.id == id && h.trusted()) {
                        self.open_viewer(i, None)
                    }
                    self.main.dirty();
                }
            }
            Action::Next(step) => {
                let pages = self
                    .hosts
                    .iter()
                    .filter(|h| h.trusted())
                    .count()
                    .div_ceil(3)
                    .max(1);
                self.page = (self.page as i32 + step).rem_euclid(pages as i32) as usize;
            }
            Action::Volume => {
                if let Some(v) = self.viewers.get_mut(&handle) {
                    v.stream.audio(!v.stream.sound)
                }
            }
            Action::File => {
                let panel = NSOpenPanel::openPanel(marker());
                panel.setCanChooseDirectories(false);
                panel.setAllowsMultipleSelection(false);
                panel.setPrompt(Some(&ns(t!("Send", "Отправить"))));
                if panel.runModal() == 1 {
                    if let Some(path) = panel.URL().and_then(|u| u.path()) {
                        self.upload(handle, path.to_string().into())
                    }
                }
            }
            Action::Level => {
                let q = self.prefs.level(&host_id);
                let mut options: Vec<_> = levels()
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        (
                            format!("{}  {}", if q as usize == i { "✓" } else { "   " }, name),
                            Action::Quality(i as u8),
                        )
                    })
                    .collect();
                if self
                    .viewers
                    .get(&handle)
                    .is_some_and(|v| v.stream.target.is_some())
                {
                    options.push((String::new(), Action::Cancel));
                    options.push((
                        (if self.prefs.fit_window {
                            t!(
                                "✓  Resize on the other Mac",
                                "✓  Менять размер на другом Маке"
                            )
                        } else {
                            t!("Resize on the other Mac", "Менять размер на другом Маке")
                        })
                        .into(),
                        Action::Fit,
                    ));
                }
                if let Some(stage) = self.stage(handle) {
                    gui::menu(stage, pt, options)
                }
            }
            Action::Quality(q) => {
                self.prefs.history(&host_id).quality = q;
                for viewer in self
                    .viewers
                    .values_mut()
                    .filter(|v| v.stream.host == host_id)
                {
                    viewer.stream.quality(q);
                    viewer.note(levels()[q as usize])
                }
                self.changed();
            }
            Action::Maximize => {
                if let Some(stage) = self.stage(handle) {
                    stage.win.toggleFullScreen(None)
                }
            }
            Action::Reconnect => self.relaunch(handle),
            Action::Fit => {
                self.prefs.fit_window = !self.prefs.fit_window;
                for (&id, v) in &mut self.viewers {
                    v.sizing = Default::default();
                    if self.prefs.fit_window && (id == handle || handle == 0) {
                        v.sized(true)
                    }
                }
                self.changed();
            }
            Action::ShareLocal => {
                if self.preview || exercising() {
                    return;
                }
                self.prefs.orca_local = !self.prefs.orca_local;
                self.update_local(true);
                self.changed();
                self.save();
            }
            Action::LocalAccess => {
                if !self.preview && !exercising() && self.prefs.orca_local {
                    sharing::request();
                }
            }
            Action::Animation => {
                self.prefs.quiet = !self.prefs.quiet;
                self.changed();
            }
            Action::Inbox => {
                let dir = files::inbox();
                if !dir.exists() {
                    let _ = secure_dir(&dir);
                }
                let url = NSURL::fileURLWithPath(&ns(&dir.to_string_lossy()));
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
            Action::Network => {
                if let Some(url) = NSURL::URLWithString(&ns(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork",
                )) {
                    NSWorkspace::sharedWorkspace().openURL(&url);
                }
            }
            Action::Update => {
                if let Some(ver) = update::pending(Role::Client) {
                    if alert(
                        t!("Update ready", "Обновление готово"),
                        &tf!(
                            "Version {ver} will install on quit.",
                            "Версия {ver} установится при выходе."
                        ),
                        &[t!("Later", "Позже"), t!("Restart", "Перезапустить")],
                    ) == 1
                    {
                        self.exit_update = true;
                        dispatch2::DispatchQueue::main()
                            .exec_async(|| application().terminate(None));
                    }
                } else if update::enabled() {
                    let tx = self.bus.clone();
                    self.note(0, t!("Checking for updates…", "Проверяю обновления…"));
                    std::thread::spawn(move || {
                        let text = match update::check(Role::Client, true) {
                            Ok(Some(ver)) => tf!(
                                "Version {ver} will install on quit",
                                "Версия {ver} установится при выходе"
                            ),
                            Ok(None) => {
                                t!("You’re up to date", "Установлена последняя версия").into()
                            }
                            Err(e) => e.to_string(),
                        };
                        let _ = tx.send((0, Event::Update(text)));
                    });
                } else {
                    self.note(
                        0,
                        t!(
                            "Updates are unavailable in this local build",
                            "В этой локальной сборке канал обновлений не подключён"
                        ),
                    )
                }
            }
            Action::Cancel => {
                if self.query.is_empty() && !self.typing {
                    self.mode(Mode::Library);
                }
                self.search.setStringValue(&ns(""));
                self.main.win.makeFirstResponder(Some(&self.main.view));
            }
            Action::CloseHere => {
                if let Some(v) = self.viewers.get(&handle) {
                    v.stage.win.close()
                }
            }
            Action::Raise => {
                if let Some(v) = self.viewers.get_mut(&handle) {
                    v.activation.cancel();
                    v.stream.focus(true)
                }
            }
            Action::More => self.more(handle, pt),
            Action::CloseRemote(choice) => self.close_remote(choice, handle),
            Action::Quit(host, app) => self.request_quit(handle, &host, &app),
            Action::Sessions => {
                let mut entries: Vec<_> = self
                    .viewers
                    .iter()
                    .map(|(&id, v)| (v.title.clone(), Action::Overview(id)))
                    .collect();
                entries.sort_by(|x, y| x.0.cmp(&y.0));
                gui::menu(&self.main, pt, entries)
            }
            Action::Overview(other) => {
                if let Some(v) = self.viewers.get(&other) {
                    if v.stage.win.isMiniaturized() {
                        v.stage.win.deminiaturize(None)
                    }
                    v.stage.win.makeKeyAndOrderFront(None);
                }
            }
        }
        self.main.dirty();
    }
}

impl Client {
    pub fn relaunch(&mut self, handle: u64) {
        let Some(v) = self.viewers.get_mut(&handle) else {
            return;
        };
        if v.opening != 0 {
            return;
        }
        let Some(target) = &v.stream.target else {
            self.reconnect(handle);
            return;
        };
        let Some(h) = self.hosts.iter_mut().find(|h| h.id == v.stream.host) else {
            return;
        };
        if !h.ready() {
            v.note(t!(
                "Waiting for the Mac to connect",
                "Ожидаю подключения Мака"
            ));
            return;
        }
        let app = target.app.clone();
        if h.pending.contains(&app) {
            v.note(t!(
                "This app is already opening",
                "Приложение уже открывается"
            ));
            return;
        }
        if h.request(Command::Launch { app }, handle) {
            v.opening = now_us().max(1);
            v.retry_at = 0;
            v.message = None;
            v.stage.dirty();
        } else {
            v.note(t!(
                "Can’t reach the selected Mac",
                "Нет связи с выбранным Маком"
            ))
        }
    }
    fn more(&self, handle: u64, pt: Point) {
        let Some(v) = self.viewers.get(&handle) else {
            return;
        };
        let Some((i, h)) = self
            .hosts
            .iter()
            .enumerate()
            .find(|(_, h)| h.id == v.stream.host)
        else {
            return;
        };
        let mut rows = vec![];
        if let Some(target) = &v.stream.target {
            if v.stream.ready && v.stream.reason.is_empty() && h.rights.control {
                rows.push((
                    t!("Bring Window Forward", "Поднять окно").into(),
                    Action::Raise,
                ));
                if h.count(&target.app) > 1 {
                    for row in h.windows_for(&target.app).filter(|w| w.id != target.id) {
                        rows.push((
                            tf!("Open  ·  {}", "Открыть  ·  {}", row.title),
                            Action::Window(WindowChoice::new(&h.id, row)),
                        ));
                    }
                }
                rows.push((
                    tf!("Show Screen on {}", "Показать экран {}", h.peer.label),
                    Action::Desktop(i),
                ));
                rows.push((String::new(), Action::Cancel));
                if h.supports_dismiss() {
                    rows.push((
                        tf!("Close Window on {}", "Закрыть окно на {}", h.peer.label),
                        Action::CloseRemote(WindowChoice::new(&h.id, target)),
                    ));
                }
            } else {
                rows.push((t!("Reopen", "Открыть снова").to_owned(), Action::Reconnect))
            }
            if h.can_quit(&target.app)
                && (v.stream.ready || h.app(&target.app).is_some_and(|item| item.active))
            {
                rows.push((
                    tf!("Quit App on {}", "Завершить приложение на {}", h.peer.label),
                    Action::Quit(h.id.clone(), target.app.clone()),
                ));
            }
            rows.push((String::new(), Action::Cancel));
        }
        rows.push((
            t!("Close in Myness Only", "Закрыть только в Myness").into(),
            Action::CloseHere,
        ));
        gui::menu(&v.stage, pt, rows)
    }
    fn close_remote(&mut self, choice: WindowChoice, handle: u64) {
        let Some(i) = self.hosts.iter().position(|h| h.id == choice.host) else {
            return;
        };
        let h = &self.hosts[i];
        let id = choice.id;
        let viewer = self.viewers.get(&handle);
        let Some(row) = viewer
            .and_then(|v| v.stream.target.clone())
            .or_else(|| h.windows.iter().find(|row| row.id == id).cloned())
        else {
            return;
        };
        if !choice.matches(&h.id, &row)
            || viewer.is_some_and(|v| {
                v.stream.host != h.id || !v.stream.ready || !v.stream.reason.is_empty()
            })
            || !h.ready()
            || !h.rights.control
        {
            return;
        }
        if h.supports_dismiss() {
            if self.hosts[i].request(
                Command::Dismiss {
                    app: row.app.clone(),
                    id,
                    pid: row.pid,
                    quit: false,
                },
                handle,
            ) {
                if let Some(v) = self.viewers.get_mut(&handle) {
                    v.closing = now_us();
                    v.note(t!("Closing on the Mac…", "Закрываю на Маке…"))
                }
            }
        } else {
            self.note(
                handle,
                t!(
                    "Update Myness Bridge to close individual windows",
                    "Обнови Myness Bridge для закрытия отдельных окон"
                ),
            );
        }
    }
}
