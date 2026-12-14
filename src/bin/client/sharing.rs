//! The main app owns sharing and prompts. Neither a plugin request nor an
//! incoming stream can enable the feature or trigger a permission prompt.
use crate::*;
use dispatch2::{DispatchQueue, DispatchTime};
use std::time::Duration;

pub fn request() {
    // Defer system sheets until the click handler releases its client borrow.
    DispatchQueue::main().exec_async(|| {
        if client(|a| a.local.is_some()) != Some(true) {
            return;
        }
        let rights = access();
        if !rights.capture {
            permission::permission(false);
        }
        if !rights.control {
            let after = DispatchTime::try_from(Duration::from_millis(if rights.capture {
                25
            } else {
                1650
            }))
            .unwrap();
            let _ = DispatchQueue::main().after(after, || {
                if client(|a| a.local.is_some()) == Some(true) && !access().control {
                    permission::permission(true);
                }
            });
        }
    });
}
impl Client {
    pub fn update_local(&mut self, interactive: bool) {
        if !self.prefs.orca_local || self.sleeping || self.preview || exercising() {
            self.local.take();
            return;
        }
        if self.local.is_some() {
            return;
        }
        match local::Sharing::start(feed) {
            Ok(service) => {
                self.local = Some(service);
                let onboarding = store().join("orca-setup-v1");
                permission::check_install(
                    Role::Client,
                    onboarding.exists() && !interactive,
                    || {
                        client(|a| a.local.is_some() && !a.sleeping && a.prefs.orca_local)
                            .unwrap_or(false)
                    },
                );
                if interactive || !onboarding.exists() {
                    let _ = atomic(&onboarding, b"1");
                    request();
                }
            }
            Err(_) => {
                self.prefs.orca_local = false;
                self.note(
                    0,
                    t!(
                        "Couldn’t open local access. Check the Myness installation.",
                        "Не удалось включить доступ. Проверь установку Myness."
                    ),
                );
            }
        }
    }
}

use std::sync::atomic::{AtomicU64, Ordering::*};
static WATCH_UNTIL: AtomicU64 = AtomicU64::new(0);
pub fn watching(now: u64) -> bool {
    WATCH_UNTIL.load(Acquire) > now
}
fn feed() -> Vec<live::Activity> {
    // Reuse the controller's authenticated library sessions and poll only
    // while a user actually has the plugin gallery open.
    WATCH_UNTIL.store(now_us() + 7_000_000, Release);
    let mut rows = main_sync(|| {
        client(|a| {
            a.hosts
                .iter()
                .filter(|h| h.trusted() && h.ready() && !h.loading)
                .take(63)
                .map(|h| {
                    live::activity(
                        format!("h{}", h.id),
                        h.catalog
                            .iter()
                            .filter(|app| app.active)
                            .map(|app| app.id.as_str()),
                        &h.windows,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
    });
    if access().capture {
        let (ids, windows) = host::catalog::snapshot(None);
        rows.push(live::activity(
            local::HOST.into(),
            ids.iter().map(String::as_str),
            &windows,
        ));
    }
    rows
}
