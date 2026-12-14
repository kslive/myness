//! Controller-side quit UI. The request and results belong to a paired
//! identity and bundle, even if the user switches Macs during the request.
use crate::{network::Job, quit, *};

pub struct Request {
    pub host: String,
    pub app: String,
    owner: u64,
    pid: Option<i32>,
    name: String,
    link: Link,
}

impl Client {
    pub fn is_quitting(&self, host: &str, app: &str) -> bool {
        self.quitting.iter().any(|q| q.host == host && q.app == app)
    }

    pub fn request_quit(&mut self, owner: u64, host: &str, app: &str) {
        if self.sleeping || self.is_quitting(host, app) {
            return;
        }
        let Some(h) = self.hosts.iter().find(|h| h.id == host) else {
            return;
        };
        if !h.can_quit(app) || !h.trusted() || h.found.is_none() {
            self.note(owner, t!("Control unavailable", "Управление недоступно"));
            return;
        }
        let target = if owner == 0 {
            let mut rows = h.windows.iter().filter(|w| w.app == app);
            let first = rows.next();
            if first.is_some_and(|one| rows.any(|w| w.pid != one.pid)) {
                self.note(
                    0,
                    t!(
                        "Open the window of the copy you want to quit",
                        "Открой окно нужной копии приложения"
                    ),
                );
                return;
            }
            h.windows
                .iter()
                .find(|w| w.app == app && w.visible)
                .or(first)
        } else {
            let Some(v) = self.viewers.get(&owner).filter(|v| v.stream.host == host) else {
                return;
            };
            let Some(row) = v.stream.target.as_ref().filter(|w| w.app == app) else {
                return;
            };
            if v.closed() {
                let Some(current) = h.windows.iter().find(|w| w.app == app && w.pid == row.pid)
                else {
                    self.note(
                        owner,
                        t!(
                            "Select the current app in the library",
                            "Выбери приложение в библиотеке"
                        ),
                    );
                    return;
                };
                Some(current)
            } else {
                Some(row)
            }
        };
        let Some(item) = h.app(app) else { return };
        if target.is_none() && !item.active {
            self.note(
                owner,
                t!("App is no longer running", "Приложение уже завершено"),
            );
            return;
        }
        let plan = quit::Plan {
            app: app.into(),
            anchor: target.map(|w| (w.pid, w.id)),
        };
        self.start_quit(owner, host, plan)
    }

    // The worker revalidates the target against
    // a live status snapshot before sending anything that can close an app.
    fn start_quit(&mut self, owner: u64, host: &str, plan: quit::Plan) {
        if self.sleeping || self.is_quitting(host, &plan.app) {
            return;
        }
        let Some(h) = self
            .hosts
            .iter()
            .find(|h| h.id == host && h.trusted() && h.can_quit(&plan.app))
        else {
            return;
        };
        let Some(found) = &h.found else { return };
        let Some(item) = h.app(&plan.app) else { return };
        let app = plan.app.clone();
        let name = item.name.clone();
        let note = tf!(
            "Quitting {name} on {}…",
            "Завершаю {name} на {}…",
            h.peer.label
        );
        let pid = plan.anchor.map(|(pid, _)| pid);
        let link = Link::start(&self.bus, found, &h.peer.key, Job::Quit(plan));
        self.quitting.push(Request {
            host: host.to_owned(),
            app,
            owner,
            pid,
            name,
            link,
        });
        self.note(owner, &note);
        self.main.dirty();
    }

    pub fn quit_done(&mut self, token: Token, error: &str) -> bool {
        let Some(idx) = self.quitting.iter().position(|q| q.link.token == token) else {
            return false;
        };
        let Request {
            host,
            app,
            owner,
            pid,
            name,
            ..
        } = self.quitting.remove(idx);
        let Some(h) = self.hosts.iter_mut().find(|h| h.id == host) else {
            return true;
        };
        h.command(Command::Status);
        let label = h.peer.label.clone();
        if error.is_empty() {
            let matches = |w: &Window| w.app == app && pid.is_none_or(|pid| w.pid == pid);
            h.windows.retain(|w| !matches(w));
            if let Some(item) = h.catalog.iter_mut().find(|a| a.id == app) {
                item.active = h.windows.iter().any(|w| w.app == app);
            }
            for v in self
                .viewers
                .values()
                .filter(|v| v.stream.host == host && v.stream.target.as_ref().is_some_and(matches))
            {
                v.stage.win.close();
            }
            self.note(
                0,
                &tf!(
                    "{name} quit on {label}",
                    "Приложение {name} закрыто на {label}"
                ),
            );
        } else {
            let review = match error {
                quit::NOT_QUIT => Some(tf!(
                    "{name} is still open. Check for a save prompt on {label}.",
                    "{name} открыт. Проверь запросы на {label}."
                )),
                _ => None,
            };
            for v in self.viewers.values().filter(|v| {
                v.stream.host == host && v.stream.target.as_ref().is_some_and(|w| w.app == app)
            }) {
                v.stage.dirty();
            }
            if owner != 0 && self.viewers.contains_key(&owner) {
                let brief = match error {
                    quit::NOT_QUIT => t!("Check for a save prompt", "Проверь запрос сохранения"),
                    _ => error,
                };
                self.note(owner, brief);
            }
            if let Some(text) = review {
                self.message = Some(LibraryNotice {
                    text,
                    until: now_us() + 8_000_000,
                    screen: Some(host),
                });
            } else {
                self.note(0, error);
            }
        }
        self.main.dirty();
        true
    }
}
