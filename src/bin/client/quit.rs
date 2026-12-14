//! A quit is an explicit, one-shot operation scoped to an authenticated Mac.
//! No desktop shortcuts, system-wide events, process signals or automatic retries.
use myness::{
    invalid, key,
    secure::Channel,
    wire::{Packet, FRAME, KEY, META},
    Command, Input, Reply, Window, PROTOCOL,
};
use std::{
    io, thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Plan {
    pub app: String,
    /// The PID and window ID seen when the action was chosen, if any.
    pub anchor: Option<(i32, u32)>,
}

pub use myness::may_quit as allowed;

const CHANGED: &str = "Окно изменилось. Выбери приложение ещё раз.";
pub const NO_WINDOW: &str = "Для выхода без видимого окна нужен Bridge 2.1.2.";
pub const NOT_QUIT: &str =
    "Приложение ещё работает. Проверь, нужно ли сохранить документ или подтвердить выход.";
const UNVERIFIED: &str = "Не удалось проверить выход. Проверь состояние приложения на Маке.";

impl Plan {
    fn select<'a>(&self, windows: &'a [Window]) -> io::Result<Option<&'a Window>> {
        let mut rows = windows
            .iter()
            .filter(|w| w.app == self.app && w.pid > 0 && w.id != 0);
        let first = rows.next();
        if let Some((pid, id)) = self.anchor {
            let selected = windows
                .iter()
                .find(|w| w.app == self.app && w.pid == pid && w.id == id && pid > 0 && id != 0);
            return selected.map(Some).ok_or_else(|| invalid(CHANGED));
        }
        if let Some(row) = first {
            if rows.any(|w| w.pid != row.pid) {
                return Err(invalid(
                    "Открыто несколько копий. Выбери окно нужного приложения.",
                ));
            }
        }
        Ok(windows
            .iter()
            .find(|w| w.app == self.app && w.pid > 0 && w.id != 0 && w.visible)
            .or(first))
    }
}

fn send(c: &mut Channel, cmd: Command) -> io::Result<()> {
    Packet::json(&cmd)?.write(&mut c.write)
}
fn response(c: &mut Channel) -> io::Result<Reply> {
    let at = Instant::now();
    loop {
        if at.elapsed() > Duration::from_secs(8) {
            return Err(invalid("Мак не ответил вовремя"));
        }
        let packet = Packet::read(&mut c.read)?;
        match packet.0 {
            KEY | FRAME => continue, // A short-lived Watch needs no renderer or decoder.
            META => match packet.parse()? {
                Reply::Fail { message } | Reply::Notice { message } => {
                    return Err(invalid(&message))
                }
                other => return Ok(other),
            },
            _ => return Err(invalid(CHANGED)),
        }
    }
}
fn hello(c: &mut Channel) -> io::Result<String> {
    c.close.set_read_timeout(Some(Duration::from_secs(8)))?;
    match response(c)? {
        Reply::Hello {
            v: PROTOCOL,
            version,
            access,
        } if access.control && access.capture => Ok(version),
        Reply::Hello { v: PROTOCOL, .. } => Err(invalid("Управление недоступно")),
        _ => Err(invalid("Обнови Myness и Bridge до совместимых версий")),
    }
}
fn status(c: &mut Channel, app: &str) -> io::Result<Option<Vec<Window>>> {
    send(c, Command::Status)?;
    let Reply::Status {
        ids,
        windows,
        access,
    } = response(c)?
    else {
        return Err(invalid(CHANGED));
    };
    if !access.control || !access.capture {
        return Err(invalid("Управление недоступно"));
    }
    if ids.iter().any(|id| id == app) {
        Ok(Some(windows))
    } else {
        Ok(None)
    }
}
fn input(event: u8) -> Command {
    let keyboard = event == key::KEYDOWN || event == key::KEYUP;
    Command::Input {
        input: Input {
            event,
            flags: if keyboard { 1 << 20 } else { 0 },
            x: 0.,
            y: 0.,
            code: if keyboard { 12 } else { 0 },
            n: 0,
            z: 0,
            text: String::new(),
        },
    }
}

fn matches_target(expected: &Window, actual: &Window) -> bool {
    expected.pid > 0
        && expected.id != 0
        && expected.app == actual.app
        && expected.pid == actual.pid
        && expected.id == actual.id
}

// Format can be sent again when a window is first shown, resized or moved to
// another display. Advance only after the focus command has been processed.
fn await_pong(c: &mut Channel, row: &Window, seq: u64) -> io::Result<()> {
    let at = Instant::now();
    loop {
        match response(c)? {
            Reply::Pong { t } if t == seq => return Ok(()),
            Reply::Format { window, .. }
                if matches_target(row, &window) && at.elapsed() < Duration::from_secs(8) => {}
            _ => return Err(invalid(CHANGED)),
        }
    }
}

/// Watch validates all three target identifiers in Bridge 2.0.1. Keyboard
/// events on this channel are delivered to that PID. Never use Desktop here.
fn shortcut(c: &mut Channel, row: &Window) -> io::Result<()> {
    send(
        c,
        Command::Watch {
            app: row.app.clone(),
            id: row.id,
            pid: row.pid,
            quality: 1,
        },
    )?;
    let Reply::Format { window, .. } = response(c)? else {
        return Err(invalid(CHANGED));
    };
    if !matches_target(row, &window) {
        return Err(invalid(CHANGED));
    }
    send(c, input(key::FOCUS))?;
    send(c, Command::Ping { t: 1 })?;
    await_pong(c, row, 1)?;
    send(c, input(key::KEYDOWN))?;
    send(c, input(key::KEYUP))?;
    // The target may have disappeared by the time the key-up arrives.
    // Whether the app actually exited is verified on a fresh status connection.
    if send(c, Command::Ping { t: 2 }).is_ok() {
        let _ = await_pong(c, row, 2);
    }
    Ok(())
}

pub fn run(plan: &Plan, connect: impl Fn() -> io::Result<Channel>) -> io::Result<()> {
    if !allowed(&plan.app) {
        return Err(invalid("Это системное приложение"));
    }
    let mut c = connect()?;
    let version = hello(&mut c)?;
    let Some(windows) = status(&mut c, &plan.app)? else {
        return Ok(());
    };
    let parsed = semver::Version::parse(&version).ok();
    let supports = |patch| {
        parsed
            .as_ref()
            .is_some_and(|v| v >= &semver::Version::new(2, 1, patch))
    };
    if !supports(0) && version != "2.0.1" {
        return Err(invalid("Обнови Myness и Bridge до совместимых версий"));
    }
    // Never launch an application as a side effect of quitting. A chosen
    // window must still match, even on a peer supporting windowless quit.
    match plan.select(&windows)? {
        Some(row) if supports(0) => {
            send(
                &mut c,
                Command::Dismiss {
                    app: plan.app.clone(),
                    pid: row.pid,
                    id: row.id,
                    quit: true,
                },
            )?;
            if !matches!(response(&mut c)?, Reply::Dismissed{app,id,pid,quit:true} if app==row.app && id==row.id && pid==row.pid)
            {
                return Err(invalid(UNVERIFIED));
            }
        }
        None if supports(2) => {
            send(
                &mut c,
                Command::QuitApp {
                    app: plan.app.clone(),
                },
            )?;
            if !matches!(response(&mut c)?, Reply::QuitRequested{app,pid} if app==plan.app && pid>0)
            {
                return Err(invalid(UNVERIFIED));
            }
        }
        Some(row) if row.visible => shortcut(&mut c, row)?,
        _ => return Err(invalid(NO_WINDOW)),
    }
    let _ = send(&mut c, Command::Stop);
    drop(c);
    // Never replay Quit, even if a save panel remains or the peer disconnects.
    let mut probe = connect().map_err(|_| invalid(UNVERIFIED))?;
    hello(&mut probe).map_err(|_| invalid(UNVERIFIED))?;
    for delay in [0, 90, 160, 250, 450, 700, 1100, 1500] {
        thread::sleep(Duration::from_millis(delay));
        if status(&mut probe, &plan.app)
            .map_err(|_| invalid(UNVERIFIED))?
            .is_none()
        {
            let _ = send(&mut probe, Command::Stop);
            return Ok(());
        }
    }
    Err(invalid(NOT_QUIT))
}

#[cfg(test)]
#[path = "quit_tests.rs"]
mod tests;
