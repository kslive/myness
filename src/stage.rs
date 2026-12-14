//! A Stage Manager thumbnail is still a valid CGWindowID. Its transient
//! geometry must not resize the local NSWindow or replace the last useful
//! video frame. Only a fresh per-window reply can confirm it is hidden.
//! This also works with a Bridge installed before this client update.
use crate::{invalid, now_us, wire::Out, Command, Reply, Window};
use std::io;

pub enum Event {
    Data(Reply),
    Shelved,
}
pub fn same_window(a: &Window, b: &Window) -> bool {
    a.app == b.app && a.id == b.id && a.pid == b.pid
}
pub struct WindowGuard {
    target: Window,
    pending: Option<Reply>,
    requested: bool,
    held: bool,
    needs_key: bool,
    checked: u64,
    stable_after: u64,
}
impl WindowGuard {
    pub fn new(target: &Window) -> Self {
        Self {
            target: target.clone(),
            pending: None,
            requested: false,
            held: false,
            needs_key: false,
            checked: 0,
            stable_after: 0,
        }
    }
    fn check(&mut self, tx: &Out) -> io::Result<()> {
        if !self.requested {
            tx.send(&Command::Windows {
                app: self.target.app.clone(),
            })?;
            self.requested = true;
            self.checked = now_us();
        }
        Ok(())
    }
    pub fn checking(&self) -> bool {
        self.pending.is_some()
    }
    // A visible geometry *during* a transition may be real for only one
    // refresh. Confirm shrinking windows after a quiet interval. Only one
    // check can be pending. Normal frames, mouse events and resizes never wait.
    fn recheck(&mut self, tx: &Out, delay: u64) -> io::Result<()> {
        use dispatch2::{
            DispatchQueue, DispatchQueueGlobalPriority, DispatchTime, GlobalQueueIdentifier,
        };
        use std::time::Duration;
        let work = DispatchQueue::global_queue(GlobalQueueIdentifier::Priority(
            DispatchQueueGlobalPriority::Default,
        ));
        let out = tx.clone();
        let req = Command::Windows {
            app: self.target.app.clone(),
        };
        let when =
            DispatchTime::try_from(Duration::from_micros(delay)).map_err(|_| invalid("timeout"))?;
        work.after(when, move || {
            let _ = out.send(&req);
        })
        .map_err(|_| invalid("timeout"))?;
        self.requested = true;
        self.checked = now_us();
        Ok(())
    }
    fn smaller(&self, w: &Window) -> bool {
        // A size threshold requests validation only. A compact, visible
        // utility or watch simulator is still a legitimate working window.
        !self.target.visible
            || (w.w <= 285. && w.h <= 300.)
            || (w.w < self.target.w * 0.91 && w.h < self.target.h * 0.94)
    }
    pub fn filter(&mut self, msg: Reply, tx: &Out) -> io::Result<Option<Event>> {
        match &msg {
            Reply::Format { window, .. } => {
                if !same_window(&self.target, window) {
                    return Err(invalid("Окно изменилось"));
                }
                if self.pending.is_some() || self.smaller(window) {
                    self.stable_after = if (window.w - self.target.w).abs() < 2.
                        && (window.h - self.target.h).abs() < 2.
                    {
                        0
                    } else {
                        now_us() + 145_000
                    };
                    self.pending = Some(msg);
                    self.check(tx)?;
                    return Ok(None);
                }
                self.target = window.clone();
            }
            Reply::Windows { app, windows } if self.requested && *app == self.target.app => {
                self.requested = false;
                let Some(Reply::Format { window, .. }) = self.pending.as_ref() else {
                    return Ok(None);
                };
                let Some(live) = windows.iter().find(|row| same_window(&self.target, row)) else {
                    // A disappearing window is diagnosed by Bridge. A sibling
                    // with the same title must never take its place.
                    return Ok(None);
                };
                if !live.visible {
                    return Ok((!std::mem::replace(&mut self.held, true)).then_some(Event::Shelved));
                }
                if (window.w - live.w).abs() >= 2. || (window.h - live.h).abs() >= 2. {
                    // The animation is still running. Wait for the next Format
                    // or heartbeat, with the old frame still on the display.
                    return Ok(None);
                }
                let delay = self.stable_after.saturating_sub(now_us());
                if delay > 0 {
                    self.recheck(tx, delay)?;
                    return Ok(None);
                }
                self.held = false;
                self.target = live.clone();
                let mut format = self.pending.take().unwrap();
                if let Reply::Format { window, .. } = &mut format {
                    window.visible = true
                }
                self.needs_key = true;
                tx.send(&Command::Refresh)?;
                return Ok(Some(Event::Data(format)));
            }
            Reply::Pong { .. }
                if self.pending.is_some() && now_us().saturating_sub(self.checked) > 900_000 =>
            {
                self.check(tx)?;
            }
            _ => {}
        }
        Ok(Some(Event::Data(msg)))
    }
    pub fn accept_frame(&mut self, key: bool) -> bool {
        if self.pending.is_some() {
            return false;
        }
        if key {
            self.needs_key = false
        }
        !self.needs_key
    }
}

/// A short, one-shot recovery only belongs to the viewer the user just
/// selected. Do not repeatedly fight a deliberate switch on the remote Mac.
#[derive(Default)]
pub struct Activation {
    until: Option<u64>,
}
impl Activation {
    pub fn select(&mut self, now: u64) {
        self.until = Some(now.saturating_add(3_000_000))
    }
    pub fn cancel(&mut self) {
        self.until = None
    }
    pub fn restore(&mut self, now: u64, key: bool, switching: bool) -> bool {
        self.until
            .take()
            .is_some_and(|t| key && !switching && now <= t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(w: f64, h: f64) -> Window {
        Window {
            pid: 45,
            id: 26,
            app: "org.example.editor".into(),
            w,
            h,
            visible: true,
            ..Default::default()
        }
    }
    fn format(window: Window) -> Reply {
        Reply::Format {
            w: (window.w * 2.) as u32,
            h: (window.h * 2.) as u32,
            window,
            hardware: true,
            codec: "HEVC".into(),
            fps: 60,
        }
    }
    fn status(window: Window) -> Reply {
        Reply::Windows {
            app: window.app.clone(),
            windows: vec![window],
        }
    }
    #[test]
    fn shelf_never_drives_resize_or_replaces_the_last_frame() {
        let (tx, rx) = Out::new(8);
        let full = row(850., 720.);
        let small = row(97., 115.);
        let mut guard = WindowGuard::new(&full);
        assert!(matches!(
            guard.filter(format(full.clone()), &tx).unwrap(),
            Some(Event::Data(Reply::Format { .. }))
        ));
        assert!(rx.try_recv().is_err());
        assert!(guard.accept_frame(true));
        assert!(guard.filter(format(small.clone()), &tx).unwrap().is_none());
        assert!(!guard.accept_frame(true));
        assert!(matches!(
            rx.try_recv().unwrap().parse::<Command>().unwrap(),
            Command::Windows { .. }
        ));
        let hidden = Window {
            visible: false,
            ..small.clone()
        };
        assert!(matches!(
            guard.filter(status(hidden.clone()), &tx).unwrap(),
            Some(Event::Shelved)
        ));
        assert!(!guard.accept_frame(false));
        assert!(guard.filter(format(small), &tx).unwrap().is_none());
        assert!(guard.filter(status(hidden), &tx).unwrap().is_none());
        assert!(guard.filter(format(full.clone()), &tx).unwrap().is_none());
        assert!(
            matches!(guard.filter(status(full.clone()),&tx).unwrap(),Some(Event::Data(Reply::Format{window,..})) if window==full)
        );
        assert!(!guard.accept_frame(false));
        assert!(guard.accept_frame(true));
        assert!(guard.accept_frame(false));
        assert!(matches!(
            rx.try_iter().last().unwrap().parse::<Command>().unwrap(),
            Command::Refresh
        ));
    }
    #[test]
    fn small_visible_windows_work_and_late_replies_cannot_select_a_sibling() {
        let (tx, _rx) = Out::new(8);
        let mut guard = WindowGuard::new(&row(900., 800.));
        let compact = row(179., 181.);
        let other = Window {
            id: 53,
            ..compact.clone()
        };
        assert!(guard.filter(format(other.clone()), &tx).is_err());
        assert!(guard
            .filter(format(compact.clone()), &tx)
            .unwrap()
            .is_none());
        assert!(guard.filter(status(other), &tx).unwrap().is_none());
        assert!(!guard.accept_frame(true));
        assert!(guard
            .filter(format(compact.clone()), &tx)
            .unwrap()
            .is_none());
        assert!(guard
            .filter(status(compact.clone()), &tx)
            .unwrap()
            .is_none());
        assert!(!guard.accept_frame(true));
        guard.stable_after = 0;
        assert!(matches!(
            guard.filter(status(compact), &tx).unwrap(),
            Some(Event::Data(Reply::Format { .. }))
        ));
        assert!(guard.accept_frame(true));
    }
    #[test]
    fn intermediate_visible_sizes_do_not_move_the_viewer() {
        let (tx, _rx) = Out::new(32);
        let full = row(850., 710.);
        let mut guard = WindowGuard::new(&full);
        for small in [
            row(690., 620.),
            row(360., 370.),
            row(190., 220.),
            row(121., 169.),
        ] {
            assert!(guard.filter(format(small.clone()), &tx).unwrap().is_none());
            assert!(guard.filter(status(small), &tx).unwrap().is_none());
            assert!(!guard.accept_frame(true));
            assert_eq!(guard.target, full);
        }
        let hidden = Window {
            visible: false,
            ..row(101., 141.)
        };
        assert!(guard.filter(format(hidden.clone()), &tx).unwrap().is_none());
        assert!(matches!(
            guard.filter(status(hidden), &tx).unwrap(),
            Some(Event::Shelved)
        ));
        assert!(guard.filter(format(full.clone()), &tx).unwrap().is_none());
        assert!(matches!(
            guard.filter(status(full), &tx).unwrap(),
            Some(Event::Data(Reply::Format { .. }))
        ));
    }
    #[test]
    fn single_claim_only_during_intentional_activation() {
        let mut a = Activation::default();
        for (now, key, other) in [(3000010, true, false), (3, false, false), (7, true, true)] {
            a.select(1);
            assert!(!a.restore(now, key, other));
            assert!(!a.restore(now, true, false));
        }
        a.select(30);
        assert!(a.restore(301, true, false));
        assert!(!a.restore(450, true, false));
        a.select(700);
        a.cancel();
        assert!(!a.restore(750, true, false));
    }
}
