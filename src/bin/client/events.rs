use crate::{network::Job, *};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::sync::atomic::Ordering::*;
impl Client {
    pub fn pump(&mut self) -> u64 {
        let now = now_us();
        let todo = TASKS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        let mut closed_viewers = false;
        for task in todo {
            match task {
                Task::Reopen => self.show(),
                Task::Power(on) => {
                    self.sleeping = !on;
                    self.update_local(false);
                    if !on {
                        self.screens.clear();
                        self.quitting.clear();
                        for v in self.viewers.values_mut() {
                            v.opening = 0;
                            v.closing = 0;
                            if !v.closed() {
                                v.stream.focus(false);
                                v.ended("");
                            }
                        }
                        for h in &mut self.hosts {
                            h.meta = None;
                            h.pending.clear();
                            h.retry_at = 0;
                        }
                    } else {
                        for h in &mut self.hosts {
                            h.retry_at = 0;
                            h.status_at = 0;
                        }
                        for v in self.viewers.values_mut().filter(|v| v.retry_at != 0) {
                            v.retry_at = now.max(1);
                            v.retry = 0;
                        }
                    }
                    self.main.dirty();
                }
                Task::Action(handle, act, at) => self.action(handle, act, at),
                Task::Dropped(handle, path) => self.upload(handle, path),
                Task::Focus(handle, on) => {
                    if !on {
                        if let Some(stage) = self.stage(handle) {
                            stage.motion.release();
                        }
                    }
                    if let Some(v) = self.viewers.get_mut(&handle) {
                        if on {
                            if !v.foreground() {
                                continue;
                            }
                            v.activation.select(now);
                            if v.retry_at != 0 {
                                v.retry_at = now.max(1)
                            }
                        } else {
                            v.activation.cancel();
                        }
                        if v.stream.ready || v.stream.shelved {
                            v.stream.focus(on)
                        }
                        if !on {
                            v.stage.over(p(-1., -1.))
                        }
                    } else if handle == 0 && !on {
                        self.main.over(p(-1., -1.))
                    }
                }
                Task::Visibility(on) => {
                    self.app_visible = on;
                    self.main.dirty();
                }
                Task::Presented(handle) => {
                    if self.prefs.fit_window {
                        if let Some(v) = self.viewers.get_mut(&handle) {
                            v.revealed();
                        }
                    }
                }
                Task::Resize(handle, finish) => {
                    if self.prefs.fit_window && !self.sleeping {
                        if let Some(v) = self.viewers.get_mut(&handle) {
                            v.sized(finish)
                        }
                    }
                }
                Task::Transition(handle, running) => {
                    if let Some(v) = self.viewers.get_mut(&handle) {
                        v.sizing = Default::default();
                        v.sizing.transition = running;
                        v.show_bar = true;
                        v.last_move = now;
                        if !running && self.prefs.fit_window {
                            v.sized(true)
                        }
                        v.stage.dirty();
                    }
                }
                Task::Closed(handle) => {
                    if handle == 0 {
                        self.screens.clear();
                        self.save();
                    } else if let Some(mut v) = self.viewers.remove(&handle) {
                        if self.mode == Mode::Screens
                            && self.main.visible()
                            && v.stream.target.is_none()
                            && v.stream.ready
                            && v.stream.reason.is_empty()
                            && self
                                .hosts
                                .iter()
                                .any(|h| h.ready() && h.id == v.stream.host)
                        {
                            v.stream.focus(false);
                            if v.stream.sound {
                                v.stream.audio(false)
                            }
                            v.stream.attach(&self.main.view);
                            v.stream.quality(4);
                            self.screens.insert(v.stream.host.clone(), v.stream);
                        }
                        // A viewer is never reused. Detach its view tree even if
                        // AppKit still owns a reference to the closed window.
                        v.stage.win.setDelegate(None);
                        if v.stage.win.animationBehavior()
                            == objc2_app_kit::NSWindowAnimationBehavior::None
                        {
                            v.stage.win.setContentView(None);
                        }
                        closed_viewers = true;
                        self.main.dirty();
                    }
                }
            }
        }
        if closed_viewers {
            gui::finish_window_closes();
        }
        if self.sleeping {
            return 1200;
        }
        let visible = self.main.visible() && self.app_visible;
        let editing = visible && !self.search.isHidden() && self.search.currentEditor().is_some();
        let query = self.search.stringValue().to_string();
        if self.typing != editing || query != self.query {
            if query != self.query && self.mode == Mode::Library {
                self.update_query(query)
            }
            self.typing = editing;
            self.main.dirty();
        }
        if self.save_at != 0 && self.save_at <= now {
            self.save()
        }
        if self.message.as_ref().is_some_and(|m| m.until < now) {
            self.message = None;
            self.main.dirty()
        }
        for _ in 0..96 {
            let Ok(event) = self.discovered.try_recv() else {
                break;
            };
            self.lan(event)
        }
        for _ in 0..64 {
            let Ok((token, event)) = self.inbox.try_recv() else {
                break;
            };
            self.handle_event(token, event)
        }
        if !self.missing_icons.is_empty() {
            for _ in 0..10 {
                let Some((id, data)) = self.missing_icons.pop() else {
                    break;
                };
                if let std::collections::hash_map::Entry::Vacant(e) = self.icons.entry(id) {
                    if let Some(img) = image_from_data(data) {
                        e.insert(img);
                    }
                }
            }
            self.main.dirty();
        }
        let panel = self.local.is_some() && crate::sharing::watching(now);
        let mut busy = !self.quitting.is_empty();
        let mut viewer_motion = false;
        let mut waiting = false;
        for host in &mut self.hosts {
            if let Some(l) = host.meta.as_mut() {
                // An app can spend up to 35 s in Launch Services and window
                // discovery. The library cannot reply to pings in the meantime.
                if host.pending.expired(now) {
                    l.disconnect();
                } else if l.online && host.pending.is_empty() {
                    l.heartbeat(false)
                }
                if (visible || panel)
                    && l.online
                    && !host.loading
                    && now.saturating_sub(host.status_at)
                        > if panel { 1_800_000 } else { 6_000_000 }
                {
                    l.command(Command::Status);
                    host.status_at = now;
                }
            } else if host.trusted() && host.retry_at <= now {
                if let Some(info) = &host.found {
                    host.meta = Some(Link::start(
                        &self.bus,
                        info,
                        &host.peer.key,
                        Job::Library { pair: false },
                    ));
                    self.main.dirty();
                }
            }
            busy |= host.loading && host.meta.is_some() || !host.pending.is_empty();
        }
        if !visible {
            for s in self.screens.values_mut() {
                s.park(now)
            }
            self.screens
                .retain(|_, s| now.saturating_sub(s.parked) < 60_000_000);
        } else if self.mode != Mode::Screens {
            self.screens.retain(|id, s| {
                s.park(now);
                (s.poster || s.reason.is_empty())
                    && now.saturating_sub(s.parked) < 60_000_000
                    && self.hosts.iter().any(|h| h.id == *id && h.ready())
            });
        } else {
            self.sync_screens();
            for screen in self.screens.values_mut() {
                if screen.tick() {
                    self.main.dirty()
                }
                busy |= !screen.ready && screen.reason.is_empty();
            }
        }
        let playing = visible && self.system_motion && !self.prefs.quiet;
        let logo = playing && self.main.motion.pulse.get() != 0;
        if logo {
            self.main
                .view
                .setNeedsDisplayInRect(draw::logo_bounds(self.full()))
        }
        let in_motion = playing
            && (self.main.motion.animating(now)
                || self.mode == Mode::Quality
                    && self.hosts.iter().any(|h| h.level_slide.busy(now)))
            || visible && self.system_motion && self.main.motion.moves.switching(now);
        if visible
            && (in_motion
                || (busy || self.mode == Mode::Devices || self.hosts.is_empty())
                    && now.saturating_sub(self.last_draw) > 64_000)
        {
            self.main.dirty();
            self.last_draw = now
        }
        let mut reconnect = vec![];
        let quit_tick =
            !self.quitting.is_empty() && now.saturating_sub(self.last_quit_draw) > 64_000;
        if quit_tick {
            self.last_quit_draw = now;
        }
        for (&handle, v) in &mut self.viewers {
            let quitting = !self.quitting.is_empty()
                && v.stream.target.as_ref().is_some_and(|row| {
                    self.quitting
                        .iter()
                        .any(|q| q.host == v.stream.host && q.app == row.app)
                });
            if quit_tick && quitting {
                v.stage.dirty();
            }
            if v.opening != 0 {
                if now.saturating_sub(v.opening) > 39_000_000 {
                    v.opening = 0;
                    v.note(t!("No response yet", "Мак пока не ответил"))
                } else {
                    v.stage.dirty();
                    busy = true;
                }
            }
            if v.closing != 0 && now.saturating_sub(v.closing) > 4_000_000 {
                v.closing = 0;
                v.note(t!(
                    "Check for a save prompt",
                    "Проверь, нужно ли сохранить документ"
                ));
            }
            if self.prefs.fit_window {
                let was_reflowing = v.reflow();
                v.sync_size(now);
                if was_reflowing != v.reflow() {
                    v.stage.dirty()
                }
            }
            let was = v.stream.ready;
            if v.stream.tick() {
                if !was && v.stream.ready {
                    v.retry = 0;
                    v.retry_at = 0;
                    if v.foreground() && !v.stream.shelved {
                        v.stream.focus(true)
                    }
                    self.main.dirty()
                }
                v.stage.dirty();
            }
            if v.message.as_ref().is_some_and(|(_, t)| *t <= now) {
                v.message = None;
                v.stage.dirty()
            }
            if v.stage.full()
                && v.show_bar
                && !v.stream.shelved
                && now.saturating_sub(v.last_move) > 2_000_000
                && v.message.is_none()
            {
                v.show_bar = false;
                v.stage.dirty()
            }
            if !quitting
                && v.retry_at != 0
                && v.retry_at <= now
                && self.app_visible
                && v.stage.visible()
                && v.can_reconnect()
                && self
                    .hosts
                    .iter()
                    .any(|h| h.id == v.stream.host && h.ready() && h.found.is_some())
            {
                v.retry_at = 0;
                reconnect.push(handle)
            }
            if !v.stream.ready && !v.stream.shelved && v.stream.reason.is_empty() {
                busy = true;
                v.stage.dirty()
            }
            if v.retry_at != 0 && v.can_reconnect() {
                waiting = true;
                if now.saturating_sub(self.last_draw) > 70_000 {
                    v.stage.dirty()
                }
            }
            if v.stage.motion.animating(now) && self.system_motion && !self.prefs.quiet {
                viewer_motion = true;
                v.stage.dirty()
            }
            if v.sizing.pending() && !v.stream.shelved && v.can_reconnect() {
                busy = true
            }
        }
        for handle in reconnect {
            self.reconnect(handle)
        }
        if !exercising() && update::enabled() && (self.check_at == 0 || self.check_at <= now) {
            self.check_at = now + 6 * 3600 * 1_000_000;
            std::thread::spawn(|| {
                let _ = update::check(Role::Client, false);
            });
        }
        if in_motion || viewer_motion {
            8
        } else if logo || busy || !self.missing_icons.is_empty() {
            16
        } else if waiting || self.save_at > 0 {
            85
        } else if !visible && self.viewers.is_empty() {
            850
        } else {
            260
        }
    }
    fn lan(&mut self, event: FoundEvent) {
        match event {
            FoundEvent::Found(info) => {
                self.unavailable = false;
                if self.self_id == info.id {
                    return;
                }
                if let Some(h) = self.hosts.iter_mut().find(|h| h.id == info.id) {
                    if h.found.as_ref().is_none_or(|old| old.addr != info.addr) {
                        h.retry_at = 0;
                    }
                    h.found = Some(info);
                } else {
                    self.hosts.push(Host::discovered(info));
                }
            }
            FoundEvent::Lost(id, index) => {
                if let Some(h) = self
                    .hosts
                    .iter_mut()
                    .find(|h| h.id == id && h.found.as_ref().is_some_and(|f| f.index == index))
                {
                    h.found = None;
                }
                self.hosts
                    .retain(|h| h.trusted() || h.found.is_some() || h.meta.is_some());
            }
            FoundEvent::NetworkUnavailable => {
                self.unavailable = true;
                for h in &mut self.hosts {
                    h.found = None
                }
                self.hosts.retain(|h| h.trusted() || h.meta.is_some());
            }
        }
        self.selected = self.selected.min(self.hosts.len().saturating_sub(1));
        self.main.dirty()
    }
    fn sync_screens(&mut self) {
        let indices = draw::screen_indices(self);
        self.screens.retain(|key, _| {
            indices
                .iter()
                .any(|&i| &self.hosts[i].id == key && self.hosts[i].ready())
        });
        for i in indices {
            let h = &self.hosts[i];
            if !h.ready()
                || self
                    .viewers
                    .values()
                    .any(|v| v.stream.host == h.id && v.stream.target.is_none())
            {
                continue;
            }
            if let Some(info) = &h.found {
                if let Some(s) = self.screens.get_mut(&h.id) {
                    if s.parked == 0
                        && !s.reason.is_empty()
                        && !recovery::permanent(&s.reason)
                        && now_us().saturating_sub(s.link.last_in)
                            >= recovery::retry_delay(s.failures)
                    {
                        s.failures = s.failures.saturating_add(1);
                        s.park(now_us());
                    }
                    if s.parked != 0 {
                        s.resume(&self.bus, info, &h.peer.key);
                        self.main.dirty()
                    }
                    continue;
                }
                let screen = Surface::new(&self.main.view, &self.bus, info, &h.peer.key, None, 4);
                self.screens.insert(h.id.clone(), screen);
                self.main.dirty();
            }
        }
    }
    fn handle_event(&mut self, token: Token, event: Event) {
        if let Event::End(error) = &event {
            if self.quit_done(token, error) {
                return;
            }
        }
        if let Event::Update(text) = event {
            self.note(0, &text);
            return;
        }
        if let Some(i) = self
            .hosts
            .iter()
            .position(|h| h.meta.as_ref().is_some_and(|l| l.token == token))
        {
            self.metadata(i, event);
            return;
        }
        if let Some(i) = self.transfers.iter().position(|x| x.link.token == token) {
            let owner = self.transfers[i].owner;
            match event {
                Event::Progress(n, total) => {
                    if let Some(v) = self.viewers.get_mut(&owner) {
                        v.stream.transfer = Some((n, total));
                        v.stage.dirty()
                    }
                }
                Event::Data(Reply::Saved { name }) => self.note(
                    owner,
                    &tf!(
                        "Sent to Myness Files · {name}",
                        "Отправлено в Myness Files · {name}"
                    ),
                ),
                Event::Data(Reply::Fail { message }) => self.note(owner, &message),
                Event::End(msg) => {
                    self.transfers.remove(i);
                    if let Some(v) = self.viewers.get_mut(&owner) {
                        v.stream.transfer = None;
                        v.stage.dirty()
                    }
                    if !msg.is_empty() {
                        self.note(owner, &msg)
                    }
                }
                _ => {}
            }
            return;
        }
        if let Some(s) = self.screens.values_mut().find(|s| s.link.token == token) {
            apply(s, event);
            self.main.dirty();
            return;
        }
        let Some((_, v)) = self
            .viewers
            .iter_mut()
            .find(|(_, v)| v.stream.link.token == token)
        else {
            return;
        };
        let now = now_us();
        match event {
            Event::Data(Reply::Clip { data }) if v.stream.copy_until > now => {
                v.stream.copy_until = 0;
                if !clipboard::write(data) {
                    v.note(t!(
                        "Couldn’t update the clipboard",
                        "Не удалось обновить буфер обмена"
                    ))
                }
            }
            Event::Data(Reply::Offer { name, size, token }) if v.stream.copy_until > now => {
                v.stream.copy_until = 0;
                if alert(
                    t!("Receive file?", "Получить файл?"),
                    &tf!(
                        "{} · {:.1} MB\nThe file will appear in Myness Files.",
                        "{} · {:.1} МБ\nФайл появится в папке Myness Files.",
                        name,
                        size as f64 / 1048576.
                    ),
                    &[t!("Cancel", "Отмена"), t!("Receive", "Получить")],
                ) == 1
                    && v.stream.link.get(token, name, size)
                {
                    v.note(t!("Receiving…", "Получаю файл…"))
                }
            }
            Event::Download(path) => {
                v.stream.transfer = None;
                if clipboard::file(path) {
                    v.note(t!(
                        "File saved to Myness Files and copied to the clipboard",
                        "Файл в Myness Files и в буфере обмена"
                    ))
                } else {
                    v.note(t!(
                        "File saved to Myness Files",
                        "Файл сохранён в Myness Files"
                    ))
                }
            }
            Event::Progress(n, total) => {
                v.stream.transfer = Some((n, total));
                v.stage.dirty()
            }
            Event::Data(Reply::Fail { message }) if v.stream.ready => {
                v.stream.copy_until = 0;
                v.stream.transfer = None;
                v.note(&message)
            }
            Event::End(text) => v.ended(&text),
            Event::Checking => {
                v.stream.checking = true;
                if v.stream.buttons != 0 {
                    v.stream.focus(false)
                }
            }
            Event::Shelved => {
                v.stream.focus(false);
                v.stream.shelved = true;
                v.stream.copy_until = 0;
                v.show_bar = true;
                v.last_move = now;
                let active = v.foreground();
                let switching = self
                    .hosts
                    .iter()
                    .any(|h| h.id == v.stream.host && !h.pending.is_empty());
                if v.activation.restore(now, active, switching) {
                    v.stream.focus(true)
                }
                v.stage.dirty();
            }
            Event::Data(Reply::Notice { message }) => {
                if v.closing != 0 && message.starts_with("Окно закрыто") {
                    v.stage.win.close();
                    return;
                }
                v.ended(&message);
            }
            Event::Data(Reply::Fail { message }) if v.stream.format.is_none() => v.ended(&message),
            Event::Data(Reply::Fail { message }) => v.note(&message),
            other => {
                if let Event::Data(Reply::Format { window, .. }) = &other {
                    v.stream.shelved = false;
                    v.stream.checking = false;
                    v.retry_at = 0;
                    if self.prefs.fit_window {
                        v.new_format(window)
                    }
                }
                apply(&mut v.stream, other);
                v.stage.dirty()
            }
        }
    }
    fn metadata(&mut self, i: usize, event: Event) {
        let h = &mut self.hosts[i];
        if let Some(l) = &mut h.meta {
            l.received(&event)
        }
        let origin = match &event {
            Event::Data(reply) => h.pending.complete(reply),
            _ => None,
        };
        match event {
            Event::Ready {
                key,
                version,
                access,
            } => {
                let fresh = !h.trusted();
                h.peer.key = key;
                h.version = version;
                h.rights = access;
                h.error.clear();
                h.loading = true;
                h.status_at = now_us();
                if fresh {
                    self.main.motion.signal();
                    self.select(i)
                }
            }
            Event::Data(Reply::Catalog {
                apps,
                windows,
                access,
            }) => {
                let mut keys: Vec<_> = apps
                    .iter()
                    .filter(|a| !self.icons.contains_key(&a.icon_key))
                    .map(|a| a.icon_key.clone())
                    .collect();
                h.catalog = apps;
                h.windows = windows;
                h.rights = access;
                h.loading = false;
                h.error.clear();
                keys.truncate(2000);
                for group in keys.chunks(180) {
                    h.command(Command::Icons {
                        keys: group.to_vec(),
                    });
                }
                // Explicit background upgrade only. Never launch, reveal a
                // hidden window, or guess between multiple open documents.
                if self.resume_until != 0 && i == self.selected {
                    let until = std::mem::take(&mut self.resume_until);
                    if h.ready()
                        && h.id == self.prefs.selected
                        && now_us() < until
                        && self.viewers.is_empty()
                        && !application().isActive()
                    {
                        if let Some(app) = self
                            .prefs
                            .hosts
                            .get(&h.id)
                            .and_then(|history| history.recent.first())
                        {
                            let mut rows =
                                h.windows.iter().filter(|w| w.app == *app && w.selectable());
                            let target = rows.next().filter(|w| w.visible).cloned();
                            if let Some(row) = target.filter(|_| rows.next().is_none()) {
                                self.attach_viewer(i, Some(row), 0, true);
                            }
                        }
                    }
                }
            }
            Event::Data(Reply::Icons { items }) => {
                for (id, s) in items.into_iter().take(6) {
                    if self.icons.contains_key(&id)
                        || !h.catalog.iter().any(|a| a.icon_key == id)
                        || s.len() > 280000
                    {
                        continue;
                    }
                    if let Ok(data) = STANDARD.decode(s) {
                        if data.starts_with(b"\x89PNG\r\n\x1a\n")
                            && data.get(16..24) == Some(&[0, 0, 0, 104, 0, 0, 0, 104])
                        {
                            self.missing_icons.push((id, data));
                        }
                    }
                }
                return;
            }
            Event::Data(Reply::Status {
                ids,
                windows,
                access,
            }) => {
                let mut changed = false;
                for app in &mut h.catalog {
                    let active = ids.contains(&app.id);
                    changed |= app.active != active;
                    app.active = active;
                }
                // A transiently empty window list during lock or a Space change
                // is not a close. Recover only the exact window, never a sibling.
                if access.capture {
                    for v in self.viewers.values_mut().filter(|v| {
                        v.stream.host == h.id
                            && v.closed()
                            && v.retry_at == 0
                            && v.retry < 3
                            && v.opening == 0
                    }) {
                        if v.stream.target.as_ref().is_some_and(|target| {
                            windows
                                .iter()
                                .any(|w| w.visible && control::same_window(target, w))
                        }) {
                            v.retry_at = now_us().max(1);
                            v.stage.dirty()
                        }
                    }
                }
                if !changed && h.windows == windows && h.rights == access {
                    return;
                }
                h.windows = windows;
                h.rights = access;
            }
            Event::Data(Reply::Windows { app, mut windows }) => {
                let Some(owner) = origin else { return };
                windows.retain(|w| w.app == app && w.pid > 0 && w.id != 0);
                h.windows.retain(|w| w.app != app);
                h.windows.extend(windows.iter().cloned());
                if let Some(item) = h.catalog.iter_mut().find(|a| a.id == app) {
                    item.active = true
                }
                self.main.dirty();
                if owner != 0 {
                    // A late reply must not resurrect a locally closed viewer.
                    let Some(v) = self.viewers.get_mut(&owner) else {
                        return;
                    };
                    if !v.finish_open(&h.id, &app) {
                        return;
                    }
                }
                windows.retain(Window::selectable);
                if app == SIMULATOR && windows.is_empty() {
                    let host = h.id.clone();
                    let text = t!(
                        "No visible Simulator devices. Check the Mac screen.",
                        "Нет видимых устройств Simulator. Проверь экран Мака."
                    );
                    if owner != 0 {
                        self.note(owner, text);
                    }
                    self.message = Some(LibraryNotice {
                        text: text.into(),
                        until: now_us() + 8_000_000,
                        screen: Some(host),
                    });
                    return;
                }
                let mut visible = windows.iter().filter(|w| w.visible);
                let only = if windows.len() == 1 {
                    windows.first()
                } else {
                    visible.next().filter(|_| visible.next().is_none())
                };
                if let Some(row) = only {
                    self.present_viewer(i, Some(row.clone()), owner)
                } else if windows.is_empty() {
                    self.note(owner, t!("No windows available", "Нет доступных окон"))
                } else {
                    self.show();
                    self.choose_window(i, &app, self.main.motion.point.get())
                }
            }
            Event::Data(Reply::Hello { access, .. }) => h.rights = access,
            Event::Data(Reply::Dismissed { app, id, pid, quit }) if origin.is_some() => {
                let matches = |w: &Window| w.app == app && w.pid == pid && (quit || w.id == id);
                h.windows.retain(|w| !matches(w));
                for v in self.viewers.values().filter(|v| {
                    v.stream.host == h.id && v.stream.target.as_ref().is_some_and(matches)
                }) {
                    v.stage.win.close();
                }
                h.command(Command::Status);
            }
            Event::Data(Reply::Fail { message }) => {
                if origin.is_none() {
                    h.loading = false;
                }
                let owner = origin.unwrap_or(0);
                if let Some(v) = self.viewers.get_mut(&owner) {
                    v.closing = 0;
                    v.opening = 0;
                    v.note(&message);
                } else if owner == 0 {
                    self.note(0, &message)
                }
            }
            Event::End(e) => {
                h.meta = None;
                h.windows.clear();
                h.pending.clear();
                for v in self
                    .viewers
                    .values_mut()
                    .filter(|v| v.stream.host == h.id && (v.opening != 0 || v.closing != 0))
                {
                    v.opening = 0;
                    v.closing = 0;
                    v.note(t!(
                        "Connection interrupted. Check the Mac.",
                        "Связь прервалась. Проверь состояние окна на Маке."
                    ));
                }
                h.loading = false;
                h.error = e.clone();
                h.retry_at = now_us() + 4_000_000;
                if !h.trusted() && !e.is_empty() {
                    self.note(0, &e)
                }
            }
            _ => return,
        }
        self.main.dirty()
    }
}
fn apply(s: &mut Surface, event: Event) {
    s.link.received(&event);
    match event {
        Event::Data(Reply::Format {
            window,
            w,
            h,
            fps,
            codec,
            ..
        }) => {
            s.format = Some(window);
            s.pixels = (w, h);
            s.max_fps = fps;
            s.codec = codec;
        }
        Event::Data(Reply::Audio { on }) => {
            s.sound = on;
            s.link.sound.store(on, Release);
        }
        Event::Data(Reply::Notice { message } | Reply::Fail { message }) => {
            s.reason = message;
        }
        Event::End(text) if s.reason.is_empty() => {
            s.reason = if text.is_empty() {
                "Сеанс завершён".into()
            } else {
                text
            }
        }
        _ => {}
    }
}
