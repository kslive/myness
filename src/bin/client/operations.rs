//! A library connection is shared by the grid and the local viewer windows.
//! Route each launch to its initiating window even if the app has other windows.
use crate::{control::same_window, *};
use std::collections::VecDeque;

struct Request {
    command: Command,
    owner: u64,
    sent: u64,
}
#[derive(Default)]
pub struct Pending(VecDeque<Request>);

impl Pending {
    pub fn contains(&self, id: &str) -> bool {
        self.0
            .iter()
            .any(|r| matches!(&r.command, Command::Launch { app } if app == id))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn clear(&mut self) {
        self.0.clear()
    }
    pub fn expired(&self, now: u64) -> bool {
        self.0
            .front()
            .is_some_and(|r| now.saturating_sub(r.sent) > 39_000_000)
    }
    fn push(&mut self, command: Command, owner: u64) {
        self.0.push_back(Request {
            command,
            owner,
            sent: now_us(),
        });
    }

    /// Protocol 2 executes requests in order. A failure carries no request ID.
    /// Success replies carry an app or a complete window identity.
    pub fn complete(&mut self, reply: &Reply) -> Option<u64> {
        let index = self.0.iter().position(|r| match (&r.command, reply) {
            (Command::Launch { app }, Reply::Windows { app: got, .. }) => app == got,
            (
                Command::Dismiss { app, id, pid, quit },
                Reply::Dismissed {
                    app: a,
                    id: i,
                    pid: p,
                    quit: q,
                },
            ) => (app, id, pid, quit) == (a, i, p, q),
            (_, Reply::Fail { .. }) => true,
            _ => false,
        })?;
        Some(self.0.remove(index)?.owner)
    }
}
impl Viewer {
    pub fn finish_open(&mut self, host: &str, app: &str) -> bool {
        if self.opening == 0
            || self.stream.host != host
            || !self.stream.target.as_ref().is_some_and(|w| w.app == app)
        {
            return false;
        }
        self.opening = 0;
        self.stage.dirty();
        true
    }
}
impl Host {
    pub fn request(&mut self, command: Command, owner: u64) -> bool {
        if matches!(&command,Command::Launch{app} if self.pending.contains(app))
            || !self.command(command.clone())
        {
            return false;
        }
        self.pending.push(command, owner);
        true
    }
}

/// Prefer an existing stream of the exact target. Next prefer the window
/// whose Reopen button was pressed. An ordinary library open may reuse a
/// closed placeholder, but must never take over a different live window.
pub fn viewer_for<'a>(
    candidates: impl Iterator<Item = (u64, Option<&'a Window>, bool)>,
    target: Option<&Window>,
    owner: u64,
) -> Option<u64> {
    candidates
        .filter_map(|(id, old, closed)| {
            let rank = match (old, target) {
                (None, None) => 0,
                (Some(a), Some(b)) if same_window(a, b) => 0,
                (Some(a), Some(b)) if a.app == b.app && id == owner => 1,
                (Some(a), Some(b)) if a.app == b.app && closed && owner == 0 => 2,
                _ => return None,
            };
            Some((rank, id))
        })
        .min()
        .map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(pid: i32, id: u32) -> Window {
        Window {
            pid,
            id,
            app: "org.example.editor".into(),
            ..Window::default()
        }
    }

    #[test]
    fn exact_match_beats_a_closed_sibling_in_either_order() {
        let open = row(90, 14);
        let closed = row(90, 11);
        let views = [(1, Some(&closed), true), (8, Some(&open), false)];
        for owner in [0, 1] {
            assert_eq!(viewer_for(views.into_iter(), Some(&open), owner), Some(8));
            assert_eq!(
                viewer_for(views.into_iter().rev(), Some(&open), owner),
                Some(8)
            );
        }
    }

    #[test]
    fn reopen_targets_the_requester_and_never_steals_a_live_sibling() {
        let a = row(77, 1);
        let b = row(77, 2);
        let next = row(91, 1);
        let views = [(4, Some(&a), true), (12, Some(&b), true), (9, None, false)];
        assert_eq!(viewer_for(views.into_iter(), Some(&next), 12), Some(12));
        assert_eq!(viewer_for(views.into_iter(), Some(&next), 88), None);
        assert_eq!(viewer_for(views.into_iter(), None, 0), Some(9));
        assert_eq!(
            viewer_for([(4, Some(&a), false)].into_iter(), Some(&next), 0),
            None
        );
        let wrong_app = Window {
            app: "org.example.other".into(),
            ..a.clone()
        };
        assert_eq!(viewer_for(views.into_iter(), Some(&wrong_app), 4), None);
    }

    #[test]
    fn failure_or_duplicate_reply_does_not_consume_the_next_launch() {
        let mut pending = Pending::default();
        for (app, owner) in [("a", 9), ("b", 19)] {
            pending.push(
                Command::Launch {
                    app: app.to_owned(),
                },
                owner,
            );
        }
        let empty = |app: &str| Reply::Windows {
            app: app.to_owned(),
            windows: vec![],
        };
        assert_eq!(
            pending.complete(&Reply::Fail { message: "".into() }),
            Some(9)
        );
        assert_eq!(pending.complete(&empty("a")), None);
        assert!(pending.contains("b"));
        assert_eq!(pending.complete(&empty("b")), Some(19));
        assert_eq!(pending.complete(&empty("b")), None);
        assert!(pending.is_empty());
    }

    #[test]
    fn pending_close_requires_exact_process_window_and_action() {
        let mut p = Pending::default();
        p.push(
            Command::Dismiss {
                app: "editor".into(),
                id: 4,
                pid: 13,
                quit: false,
            },
            17,
        );
        let reply = |id, pid, quit| Reply::Dismissed {
            app: "editor".into(),
            id,
            pid,
            quit,
        };
        for r in [reply(4, 11, false), reply(2, 13, false), reply(4, 13, true)] {
            assert_eq!(p.complete(&r), None);
        }
        let at = p.0[0].sent;
        assert!(!p.expired(at + 35_000_000));
        assert!(p.expired(at + 40_000_000));
        assert_eq!(p.complete(&reply(4, 13, false)), Some(17));
        p.push(
            Command::Launch {
                app: "editor".into(),
            },
            17,
        );
        p.clear();
        assert_eq!(
            p.complete(&Reply::Windows {
                app: "editor".into(),
                windows: vec![]
            }),
            None
        );
    }
}
