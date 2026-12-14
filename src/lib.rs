pub mod apple;
pub mod audio;
pub mod clipboard;
pub mod connection;
pub mod files;
pub mod host;
pub mod i18n;
pub mod live;
pub mod local;
pub mod media;
pub mod motion;
pub mod paint;
#[cfg(feature = "orca")]
pub mod panel_keys;
pub mod permission;
pub mod update;
pub mod wire;

use serde::{Deserialize, Serialize};
use std::io;

pub const BUILD: &str = env!("CARGO_PKG_VERSION");
pub const PROTOCOL: u16 = 2;
pub const SIMULATOR: &str = "com.apple.iphonesimulator";
/// Finder and session infrastructure aren't user-closable library entries.
/// Apply this policy at both ends of a paired connection.
pub fn may_quit(bundle: &str) -> bool {
    !bundle.is_empty()
        && !bundle.starts_with("local.myness.")
        && !matches!(
            bundle,
            "com.apple.finder"
                | "com.apple.dock"
                | "com.apple.loginwindow"
                | "com.apple.WindowManager"
                | "com.apple.systemuiserver"
                | "com.apple.accessibility.universalAccessAuthWarn"
                | "com.apple.SecurityAgent"
        )
}
pub mod discovery;
pub mod peers;
pub mod secure;
pub mod stage;
pub fn categories() -> [&'static str; 8] {
    [
        t!("Work", "Работа"),
        t!("Communication", "Связь"),
        t!("Browsers", "Браузеры"),
        t!("Development", "Разработка"),
        t!("Design", "Дизайн"),
        t!("Media", "Медиа"),
        t!("Utilities", "Утилиты"),
        t!("Other", "Другое"),
    ]
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub category: u8,
    pub active: bool,
    pub icon_key: String,
}
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct Window {
    pub id: u32,
    pub pid: i32,
    pub app: String,
    pub title: String,
    pub w: f64,
    pub h: f64,
    pub visible: bool,
}
impl Window {
    pub fn panel_visible(&self) -> bool {
        self.visible || (self.app == live::ANDROID && live::android_device(&self.title))
    }
    /// Simulator also publishes off-screen helper windows, including one
    /// when every device is in the Stage Manager strip. They aren't devices.
    /// Keep them in status for process identity, never open them as viewers.
    pub fn selectable(&self) -> bool {
        self.pid > 0 && self.id != 0 && (!live::simulator(&self.app) || self.panel_visible())
    }
}
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Permissions {
    pub capture: bool,
    pub control: bool,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    Catalog,
    Icons {
        keys: Vec<String>,
    },
    Status,
    Permission {
        control: bool,
    },
    Launch {
        app: String,
    },
    /// Resolve a single regular process, even when it owns no window.
    /// Never calls Launch Services. Introduced in 2.1.2.
    QuitApp {
        app: String,
    },
    /// A native close request. Never kill a process. Old clients never send this.
    Dismiss {
        app: String,
        id: u32,
        pid: i32,
        quit: bool,
    },
    Windows {
        app: String,
    },
    Watch {
        app: String,
        id: u32,
        pid: i32,
        quality: u8,
    },
    Desktop {
        quality: u8,
    },
    Quality {
        value: u8,
    },
    Audio {
        on: bool,
    },
    Resize {
        w: u32,
        h: u32,
    },
    Refresh,
    Input {
        input: Input,
    },
    Copy {
        cut: bool,
    },
    Paste {
        data: Clip,
    },
    Put {
        name: String,
        size: u64,
    },
    Get {
        token: String,
    },
    Done,
    Stop,
    Ping {
        t: u64,
    },
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Clip {
    Text { value: String },
    Png { value: String },
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Input {
    pub event: u8,
    pub flags: u64,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub code: u16,
    #[serde(default)]
    pub n: i32,
    #[serde(default)]
    pub z: i32,
    #[serde(default)]
    pub text: String,
}
pub mod key {
    pub const MOVE: u8 = 0;
    pub const DOWN: u8 = 1;
    pub const UP: u8 = 2;
    pub const SCROLL: u8 = 3;
    pub const KEYDOWN: u8 = 4;
    pub const KEYUP: u8 = 5;
    pub const FLAGS: u8 = 6;
    pub const RESET: u8 = 7;
    pub const FOCUS: u8 = 8;
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Reply {
    Hello {
        v: u16,
        version: String,
        access: Permissions,
    },
    Catalog {
        apps: Vec<App>,
        windows: Vec<Window>,
        access: Permissions,
    },
    Icons {
        items: Vec<(String, String)>,
    },
    Status {
        ids: Vec<String>,
        windows: Vec<Window>,
        access: Permissions,
    },
    Windows {
        app: String,
        windows: Vec<Window>,
    },
    Format {
        window: Window,
        w: u32,
        h: u32,
        fps: u32,
        hardware: bool,
        codec: String,
    },
    Clip {
        data: Clip,
    },
    Offer {
        name: String,
        size: u64,
        token: String,
    },
    Begin {
        name: String,
        size: u64,
    },
    Saved {
        name: String,
    },
    Dismissed {
        app: String,
        id: u32,
        pid: i32,
        quit: bool,
    },
    QuitRequested {
        app: String,
        pid: i32,
    },
    Audio {
        on: bool,
    },
    Notice {
        message: String,
    },
    Fail {
        message: String,
    },
    Pong {
        t: u64,
    },
    End,
}

pub fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_owned())
}
pub fn main_sync<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    if objc2::MainThreadMarker::new().is_some() {
        return f();
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    dispatch2::DispatchQueue::main().exec_async(move || {
        let _ = tx.send(objc2::rc::autoreleasepool(|_| f()));
    });
    rx.recv().expect("main queue")
}
pub fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_micros() as _
}
