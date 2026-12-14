use super::{
    capture::{self, Capture},
    catalog,
    input::{self, Control},
};
use crate::peers::{hex, random};
use crate::{
    apple::*,
    connection::Connection,
    files::{Receive, Source},
    wire::*,
    *,
};
use std::{
    io,
    net::Shutdown,
    sync::{atomic::Ordering::*, mpsc},
    thread,
    time::{Duration, Instant},
};
fn allowed_locally(cmd: &Command) -> bool {
    match cmd {
        Command::Catalog
        | Command::Icons { .. }
        | Command::Status
        | Command::Windows { .. }
        | Command::Watch { .. }
        | Command::Desktop { .. }
        | Command::Ping { .. }
        | Command::Refresh
        | Command::Stop
        | Command::Quality { .. }
        | Command::Input { .. } => true,
        Command::Launch { app } => !app.starts_with("local.myness."),
        Command::Dismiss { app, .. } | Command::QuitApp { app } => local::closable(app),
        _ => false,
    }
}
#[derive(Copy, Clone)]
pub enum Origin<'a> {
    Bridge(fn(bool)),
    Local(&'a std::sync::atomic::AtomicBool),
}
pub fn process(link: Connection, origin: Origin<'_>) -> io::Result<()> {
    let Connection {
        mut read,
        write,
        close,
        ..
    } = link;
    let (out, rx) = Out::new(7);
    let cancel = close.try_clone()?;
    let sender = thread::spawn(move || {
        let _ = writer(rx, write);
        let _ = cancel.shutdown(Shutdown::Both);
    });
    out.send(&Reply::Hello {
        v: PROTOCOL,
        version: BUILD.into(),
        access: access(),
    })?;
    let (cmd, incoming) = mpsc::sync_channel(12);
    thread::spawn(move || {
        while let Ok(p) = Packet::read(&mut read) {
            if cmd.send(p).is_err() {
                break;
            }
        }
    });
    let mut session = Session {
        origin,
        out,
        capture: None,
        control: None,
        incoming: None,
        offer: None,
        last_error: None,
        started: Instant::now(),
        resized: None,
    };
    let mut updated = Instant::now();
    let mut missing = None;
    loop {
        let pause = if session.resized.is_some() {
            Duration::from_millis(30)
        } else if session.capture.is_some() {
            Duration::from_millis(240)
        } else {
            Duration::from_secs(2)
        };
        let result = match incoming.recv_timeout(pause) {
            Ok(p) => match objc2::rc::autoreleasepool(|_| session.handle(p)) {
                Ok(true) => break,
                Ok(false) => Ok(()),
                Err(e) => Err(e),
            },
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
        };
        if let Err(e) = result {
            if e.kind() == io::ErrorKind::BrokenPipe {
                break;
            }
            if session.incoming.take().is_some() {
                let _ = session.out.send(&Reply::Fail {
                    message: "Файл не получен".into(),
                });
                break;
            }
            if session
                .last_error
                .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
            {
                session.last_error = Some(Instant::now());
                let _ = session.out.send(&Reply::Fail {
                    message: public_error(&e),
                });
            }
        }
        // AX size updates are live. Recreate VideoToolbox only once the
        // gesture settles instead of churning two hardware sessions per frame.
        let due = session
            .resized
            .map(|t| t.elapsed() > Duration::from_millis(115))
            .unwrap_or_else(|| updated.elapsed() > Duration::from_millis(435));
        if due {
            session.resized = None;
            updated = Instant::now();
            if let Some(cap) = &mut session.capture {
                if let Err(e) = objc2::rc::autoreleasepool(|_| cap.resize(false)) {
                    if e.to_string() == "Окно закрыто"
                        && missing.get_or_insert_with(Instant::now).elapsed()
                            < Duration::from_millis(930)
                    {
                        continue;
                    }
                    let _ = session.out.send(&Reply::Notice {
                        message: public_error(&e),
                    });
                    break;
                }
                missing = None;
                if session.started.elapsed() > Duration::from_secs(8)
                    && cap.stats.encoded.load(Acquire) == 0
                {
                    let _ = session.out.send(&Reply::Fail {
                        message: "Окно не отдаёт кадры. Проверь, что оно открыто.".into(),
                    });
                    break;
                }
                if cap.stats.backlog.load(Acquire) {
                    cap.refresh()
                }
            }
        }
    }
    session.control.take();
    session.capture.take();
    let _ = session.out.send(&Reply::End);
    drop(session);
    let _ = sender.join();
    let _ = close.shutdown(Shutdown::Both);
    Ok(())
}
fn public_error(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::InvalidData => e.to_string(),
        io::ErrorKind::PermissionDenied => "Не хватает прав macOS".into(),
        io::ErrorKind::StorageFull => "Не хватает места на Маке".into(),
        _ => "Не удалось выполнить действие".into(),
    }
}
struct Session<'a> {
    origin: Origin<'a>,
    out: Out,
    capture: Option<Capture>,
    control: Option<Control>,
    incoming: Option<Receive>,
    offer: Option<(String, Source, Instant)>,
    last_error: Option<Instant>,
    started: Instant,
    resized: Option<Instant>,
}
impl Session<'_> {
    fn ctl(&mut self) -> io::Result<&mut Control> {
        self.control.as_mut().ok_or_else(|| invalid("Выбери окно"))
    }
    fn video(&mut self) -> io::Result<&mut Capture> {
        self.capture.as_mut().ok_or_else(|| invalid("Выбери окно"))
    }
    fn watch(&mut self, mut w: Window, q: u8) -> io::Result<()> {
        if self.capture.is_some() {
            return Err(invalid("Для другого окна открой отдельный сеанс"));
        }
        if !access().capture {
            return Err(invalid("Разреши запись экрана для Myness Bridge"));
        }
        if w.app == live::ANDROID && !w.visible {
            if !access().control {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            input::raise(&w);
            w = catalog::restored_device(&w).ok_or_else(|| invalid("Окно эмулятора скрыто"))?;
        } else if w.id > 0 && !w.visible && access().control {
            input::raise(&w);
            thread::sleep(Duration::from_millis(180));
        }
        let ctl = Control::new(w.clone())?;
        let cap = Capture::new(w, q, self.out.clone(), false, false)?;
        self.started = Instant::now();
        self.control = Some(ctl);
        self.capture = Some(cap);
        Ok(())
    }
    fn handle(&mut self, p: Packet) -> io::Result<bool> {
        if let Origin::Local(closed) = self.origin {
            if closed.load(Acquire) || p.0 != META {
                return Ok(true);
            }
        }
        if p.0 == FILE {
            self.incoming
                .as_mut()
                .ok_or_else(|| invalid("Незаявленная передача"))?
                .chunk(&p.1)?;
            return Ok(false);
        }
        let cmd: Command = p.parse()?;
        // A bundled panel helper has a narrower protocol than a paired Mac.
        // Never allow file, clipboard, audio or permission requests locally.
        if matches!(self.origin, Origin::Local(_)) && !allowed_locally(&cmd) {
            return Err(invalid("Unsupported local operation"));
        }
        if self.incoming.is_some()
            && !matches!(cmd, Command::Done | Command::Stop | Command::Ping { .. })
        {
            return Err(invalid("Передача прервана"));
        }
        match cmd {
            Command::Catalog => {
                let (apps, windows) = catalog::list();
                self.out.send(&Reply::Catalog {
                    apps,
                    windows,
                    access: access(),
                })?
            }
            Command::Icons { keys } => catalog::icons(keys, &self.out)?,
            Command::Status => {
                let (ids, windows) = catalog::snapshot(None);
                self.out.send(&Reply::Status {
                    ids,
                    windows,
                    access: access(),
                })?
            }
            Command::Permission { control } => {
                let Origin::Bridge(permission) = self.origin else {
                    return Err(invalid("Unsupported request"));
                };
                main_sync(move || permission(control));
                self.out.send(&Reply::Hello {
                    v: PROTOCOL,
                    version: BUILD.into(),
                    access: access(),
                })?
            }
            Command::Launch { app } => {
                let windows = catalog::launch(&app).map_err(|s| invalid(&s))?;
                self.out.send(&Reply::Windows { app, windows })?
            }
            Command::QuitApp { app } => {
                let pid = catalog::quit_running(&app, None)?;
                self.out.send(&Reply::QuitRequested { app, pid })?
            }
            Command::Dismiss { app, id, pid, quit } => {
                catalog::dismiss(&app, id, pid, quit)?;
                self.out.send(&Reply::Dismissed { app, id, pid, quit })?
            }
            Command::Windows { app } => self.out.send(&Reply::Windows {
                windows: catalog::snapshot(Some(&app)).1,
                app,
            })?,
            Command::Watch {
                app,
                id,
                pid,
                quality,
            } => {
                if app.is_empty() || id == 0 || pid <= 0 {
                    return Err(invalid("Нужен идентификатор окна"));
                }
                let w = catalog::snapshot(Some(&app))
                    .1
                    .into_iter()
                    .find(|row| row.id == id && row.pid == pid)
                    .ok_or_else(|| invalid("Окно закрыто. Обнови список."))?;
                self.watch(w, quality)?
            }
            Command::Desktop { quality } => self.watch(capture::desktop(), quality)?,
            Command::Quality { value } => self.video()?.set_quality(value)?,
            Command::Audio { on } => {
                self.video()?.audio(on)?;
                self.out.send(&Reply::Audio { on })?
            }
            Command::Refresh => self.video()?.refresh(),
            Command::Resize { w, h } => {
                if !input::resize(&self.video()?.window, w, h) {
                    return Err(invalid("Приложение ограничивает размер этого окна"));
                }
                self.resized = Some(Instant::now());
            }
            Command::Input { input } => self.ctl()?.input(input)?,
            Command::Copy { cut } => {
                let before = clipboard::generation();
                self.ctl()?.shortcut(if cut { 7 } else { 8 })?;
                for _ in 0..35 {
                    if clipboard::generation() != before {
                        break;
                    }
                    thread::sleep(Duration::from_millis(18));
                }
                if clipboard::generation() == before {
                    return Err(invalid("Ничего не скопировано"));
                }
                match clipboard::read()? {
                    clipboard::Item::Content(data) => self.out.send(&Reply::Clip { data })?,
                    clipboard::Item::File(path) => {
                        let file = Source::open(&path)?;
                        let token = hex(&random::<16>()?);
                        self.out.send(&Reply::Offer {
                            name: file.name.clone(),
                            size: file.size,
                            token: token.clone(),
                        })?;
                        self.offer = Some((token, file, Instant::now()));
                    }
                }
            }
            Command::Paste { data } => {
                self.ctl()?.focus()?;
                if !clipboard::write(data) {
                    return Err(invalid("Не удалось передать буфер"));
                }
                self.ctl()?.shortcut(9)?
            }
            Command::Put { name, size } => {
                self.incoming = Some(Receive::new(&name, size)?);
                self.out.send(&Reply::Begin { name, size })?
            }
            Command::Get { token } => {
                let (expected, mut file, then) = self
                    .offer
                    .take()
                    .ok_or_else(|| invalid("Сначала скопируй файл"))?;
                if token != expected || then.elapsed() > Duration::from_secs(80) {
                    return Err(invalid("Скопируй файл ещё раз"));
                }
                let name = file.name.clone();
                self.out.send(&Reply::Begin {
                    name: name.clone(),
                    size: file.size,
                })?;
                file.send_to(&self.out)?;
                self.out.send(&Reply::Saved { name })?
            }
            Command::Done => {
                let dest = self
                    .incoming
                    .take()
                    .ok_or_else(|| invalid("Нет передачи"))?
                    .finish()?;
                let name = dest.file_name().unwrap().to_string_lossy().to_string();
                if self.control.is_some() {
                    clipboard::file(dest);
                }
                self.out.send(&Reply::Saved { name })?;
            }
            Command::Ping { t } => self.out.send(&Reply::Pong { t })?,
            Command::Stop => return Ok(true),
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_scope_is_narrow() {
        assert!(allowed_locally(&Command::Desktop { quality: 1 }));
        assert!(!allowed_locally(&Command::Permission { control: true }));
        assert!(!allowed_locally(&Command::Audio { on: true }));
        assert!(!allowed_locally(&Command::Copy { cut: false }));
        assert!(!allowed_locally(&Command::QuitApp {
            app: "com.stablyai.orca".into()
        }));
    }
}
