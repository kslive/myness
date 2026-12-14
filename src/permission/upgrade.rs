//! A new local signature may leave an enabled but ineffective Privacy entry.
//! Only the installed GUI can repair a previously working grant. Never run
//! this from a helper, a network command, a preview, or the updater process.
use crate::{
    apple::{access, location, AXIsProcessTrusted, CGPreflightScreenCaptureAccess},
    main_sync,
    peers::{atomic, bridge_store, store, valid_key},
    update::{self, Role},
    Permissions, BUILD,
};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    thread,
    time::Duration,
};

struct Installation {
    file: PathBuf,
    initial: Record,
    enabled: fn() -> bool,
}
static CURRENT: OnceLock<Installation> = OnceLock::new();
static CHECKING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    role: Role,
    version: String,
    binary: String,
    granted: Permissions,
}
impl Record {
    fn save(&self, file: &Path) -> io::Result<()> {
        atomic(file, &serde_json::to_vec(self)?)
    }

    fn lost(&self, previous: Option<&Self>) -> Permissions {
        let Some(old) = previous else {
            return Permissions::default();
        };
        if self.role != old.role
            || self.binary == old.binary
            || !valid_key(&old.binary)
            || !Version::parse(&old.version).is_ok_and(|v| v <= Version::parse(BUILD).unwrap())
        {
            return Permissions::default();
        }
        Permissions {
            capture: old.granted.capture && !self.granted.capture,
            control: old.granted.control && !self.granted.control,
        }
    }
}

fn standard_copy(app: &Path, role: Role) -> bool {
    let system = Path::new("/Applications").join(role.app());
    let user = location().join("Applications").join(role.app());
    (app == system && user.try_exists().is_ok_and(|v| !v))
        || (app == user && system.try_exists().is_ok_and(|v| !v))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Service {
    Screen,
    Accessibility,
}
impl Service {
    fn name(self) -> &'static str {
        match self {
            Self::Screen => "ScreenCapture",
            Self::Accessibility => "Accessibility",
        }
    }
    fn granted(self) -> bool {
        // A temporary post-event restriction alone is not a lost AX grant.
        unsafe {
            match self {
                Self::Screen => CGPreflightScreenCaptureAccess(),
                Self::Accessibility => AXIsProcessTrusted(),
            }
        }
    }
}

fn reset(role: Role, service: Service) -> bool {
    Command::new("/usr/bin/tccutil")
        .args(["reset", service.name(), role.identifier()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn inspect(role: Role, returning: bool, enabled: fn() -> bool) -> io::Result<()> {
    let app = update::installed(role)?;
    if !standard_copy(&app, role) {
        return Ok(());
    }
    let file = match role {
        Role::Client => store(),
        Role::Bridge => bridge_store(),
    }
    .join("access-v1.json");
    let previous: Option<Record> = fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let binary = app.join("Contents/MacOS").join(role.executable());
    let initial = Record {
        role,
        version: BUILD.to_owned(),
        binary: update::digest(&binary)?,
        granted: access(),
    };
    let lost = initial.lost(previous.as_ref().filter(|_| returning));
    if !main_sync(enabled) {
        return Ok(());
    }
    // Persist the transition before calling macOS. A relaunch during a
    // system prompt must not clear a grant or start another round.
    initial.save(&file)?;
    let _ = CURRENT.set(Installation {
        file,
        initial,
        enabled,
    });
    if !lost.capture && !lost.control {
        return Ok(());
    }
    thread::sleep(Duration::from_millis(950));
    update::verify(&app, role, BUILD)?;
    if !standard_copy(&app, role)
        || Some(&update::digest(&binary)?) != CURRENT.get().map(|s| &s.initial.binary)
    {
        return Ok(());
    }
    let mut prompted = false;
    for (service, missing) in [
        (Service::Screen, lost.capture),
        (Service::Accessibility, lost.control),
    ] {
        if !missing {
            continue;
        }
        if prompted {
            thread::sleep(Duration::from_millis(1650));
        }
        if !main_sync(enabled) || service.granted() {
            continue;
        }
        let renewed = reset(role, service);
        prompted = main_sync(move || {
            if !enabled() || service.granted() {
                return false;
            }
            let control = service == Service::Accessibility;
            if renewed {
                super::ASKED.fetch_and(if control { !2 } else { !1 }, Ordering::AcqRel);
            }
            super::permission(control);
            true
        });
    }
    Ok(())
}

pub fn check_install(role: Role, returning: bool, enabled: fn() -> bool) {
    if CURRENT.get().is_some() || CHECKING.swap(true, Ordering::AcqRel) {
        return;
    }
    thread::spawn(move || {
        let _ = inspect(role, returning, enabled);
        CHECKING.store(false, Ordering::Release);
    });
}

pub fn record_on_quit(role: Role) {
    let Some(s) = CURRENT.get() else { return };
    if s.initial.role != role || !(s.enabled)() {
        return;
    }
    let granted = access();
    if s.initial.granted != granted {
        let _ = Record {
            granted,
            role,
            version: BUILD.to_owned(),
            binary: s.initial.binary.clone(),
        }
        .save(&s.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(role: Role, digit: &str, capture: bool, control: bool) -> Record {
        Record {
            role,
            version: BUILD.to_owned(),
            binary: digit.repeat(64),
            granted: Permissions { capture, control },
        }
    }
    #[test]
    fn update_only_repairs_lost_grants() {
        for role in [Role::Bridge, Role::Client] {
            for old in 0..4 {
                for now in 0..4 {
                    let a = record(role, "a", old & 1 != 0, old & 2 != 0);
                    let b = record(role, "b", now & 1 != 0, now & 2 != 0);
                    assert_eq!(
                        b.lost(Some(&a)),
                        Permissions {
                            capture: old & !now & 1 != 0,
                            control: old & !now & 2 != 0
                        }
                    );
                    assert_eq!(b.lost(Some(&b)), Permissions::default());
                    assert_eq!(b.lost(None), Permissions::default());
                }
            }
        }
    }
    #[test]
    fn unchanged_copy_other_role_and_rollback_are_inert() {
        let current = record(Role::Client, "a", false, false);
        for old in [
            record(Role::Client, "a", true, true),
            record(Role::Bridge, "b", true, true),
            record(Role::Client, "x", true, true),
            Record {
                version: "999.0.0".into(),
                ..record(Role::Client, "b", true, true)
            },
        ] {
            assert_eq!(current.lost(Some(&old)), Permissions::default());
        }
    }
}
