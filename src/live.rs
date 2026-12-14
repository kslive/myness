//! Window inventory used by the Orca panel. Never enumerate virtual devices.
//! Ordinary app titles, numeric process and window IDs stay on the Mac.
use crate::{peers::hex, Window};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const ANDROID: &str = "org.android.emulator.window";
/// A Qt emulator has a separate tool strip, settings window and several
/// hidden surfaces. Only a named device can be restored from Stage Manager.
pub fn android_device(title: &str) -> bool {
    title
        .strip_prefix("Android Emulator - ")
        .is_some_and(|s| !s.trim().is_empty())
}
pub fn simulator(app: &str) -> bool {
    matches!(app, crate::SIMULATOR | ANDROID)
}
pub fn token(host: &str, w: &Window) -> String {
    let mut h = Sha256::new();
    h.update(host.as_bytes());
    h.update([0]);
    h.update(w.app.as_bytes());
    h.update(w.pid.to_le_bytes());
    h.update(w.id.to_le_bytes());
    format!("w{}", hex(&h.finalize()[..16]))
}
pub fn title(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(160)
        .collect()
}
#[derive(Serialize, Deserialize)]
pub struct Device {
    pub app: String,
    pub id: String,
    pub title: String,
    pub visible: bool,
    pub width: u32,
    pub height: u32,
}
#[derive(Serialize, Deserialize)]
pub struct Activity {
    pub host: String,
    pub active: Vec<(String, usize)>,
    pub devices: Vec<Device>,
}
pub fn activity<'a>(
    host: String,
    ids: impl IntoIterator<Item = &'a str>,
    windows: &[Window],
) -> Activity {
    let mut map: BTreeMap<&str, usize> = BTreeMap::new();
    for app in ids.into_iter().take(1800) {
        map.insert(app, 0);
    }
    let mut devices = vec![];
    for w in windows.iter().filter(|w| w.selectable()) {
        *map.entry(&w.app).or_default() += 1;
        if simulator(&w.app) && devices.len() < 64 {
            devices.push(Device {
                app: w.app.clone(),
                id: token(&host, w),
                title: title(&w.title),
                // Panel visibility means the user can select the device.
                // The original Window still carries its real on-screen state.
                visible: w.panel_visible(),
                width: w.w.round() as u32,
                height: w.h.round() as u32,
            });
        }
    }
    let active = map
        .into_iter()
        .filter(|(k, n)| {
            (!simulator(k) || *n > 0)
                && !k.is_empty()
                && k.len() <= 255
                && k.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        })
        .take(1800)
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    Activity {
        host,
        active,
        devices,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staged_emulator_keeps_the_same_tile_but_not_its_tool_strip() {
        let w = Window {
            app: ANDROID.into(),
            title: "Android Emulator - Demo:5554".into(),
            w: 42.,
            h: 135.,
            pid: 27,
            id: 3,
            visible: false,
        };
        let aux = Window {
            id: 4,
            title: "Extended controls".into(),
            ..w.clone()
        };
        let feed = activity("local".into(), [ANDROID], &[w.clone(), aux]);
        assert_eq!(feed.devices.len(), 1);
        assert!(feed.devices[0].visible);
        let visible = Window {
            visible: true,
            w: 410.,
            h: 905.,
            ..w
        };
        assert_eq!(feed.devices[0].id, token("local", &visible));
        assert_ne!(feed.devices[0].id, token("other", &visible));
    }
    #[test]
    fn only_open_windows_with_per_host_identity() {
        let w = Window {
            app: crate::SIMULATOR.into(),
            pid: 8,
            id: 4,
            title: "Phone".into(),
            visible: true,
            ..Default::default()
        };
        let mut other = w.clone();
        other.id = 5;
        let hidden = Window {
            visible: false,
            id: 6,
            ..w.clone()
        };
        let app = Window {
            app: "app.viewer".into(),
            id: 8,
            title: "private file".into(),
            ..w.clone()
        };
        let feed = activity("one".into(), [ANDROID], &[w.clone(), other, hidden, app]);
        assert_eq!(feed.devices.len(), 2);
        assert_ne!(feed.devices[0].id, feed.devices[1].id);
        assert_ne!(feed.devices[0].id, token("two", &w));
        let out = serde_json::to_string(&feed).unwrap();
        assert!(!out.contains("private") && !out.contains(ANDROID) && !out.contains("pid"));
        assert!(activity("one".into(), [crate::SIMULATOR], &[])
            .active
            .is_empty());
    }
}
