//! Myness, native client. UI state and AppKit objects only live on the main queue.
mod control;
mod demo;
mod draw;
mod events;
mod gui;
mod model;
mod motion;
mod navigation;
mod network;
mod operations;
#[cfg(feature = "qa")]
mod qa;
mod quit;
mod quitting;
mod recovery;
mod sharing;
mod sizing;
mod surface;
mod widgets;
fn exercising() -> bool {
    #[cfg(feature = "qa")]
    {
        qa::active()
    }
    #[cfg(not(feature = "qa"))]
    {
        false
    }
}
use gui::{Stage, Task};
use model::*;
use myness::{apple::*, discovery::Event as FoundEvent, paint::*, peers::*, update::Role, *};
use network::{Bus, Event, Link, Token};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSTextField};
use std::{
    cell::RefCell,
    collections::HashMap,
    io,
    path::Path,
    sync::mpsc::{self, Receiver},
};
use surface::Surface;

struct Viewer {
    stage: Stage,
    stream: Surface,
    title: String,
    message: Option<(String, u64)>,
    show_bar: bool,
    last_move: u64,
    retry_at: u64,
    retry: u8,
    activation: stage::Activation,
    opening: u64,
    closing: u64,
    sizing: sizing::Sizing,
}
impl Viewer {
    fn foreground(&self) -> bool {
        self.stage.win.isKeyWindow() && self.stage.visible() && application().isActive()
    }
    fn can_reconnect(&self) -> bool {
        self.stream.target.is_none() || exercising() || self.foreground()
    }
    fn closed(&self) -> bool {
        self.stream.target.is_some() && crate::control::gone(&self.stream.reason)
    }
    fn note(&mut self, text: &str) {
        self.message = Some((i18n::message(text).into_owned(), now_us() + 4_000_000));
        self.show_bar = true;
        self.last_move = now_us();
        self.stage.dirty();
    }
}
struct Transfer {
    link: Link,
    owner: u64,
}
struct LibraryNotice {
    text: String,
    until: u64,
    screen: Option<String>,
}
struct Client {
    main: Stage,
    search: Retained<NSTextField>,
    hosts: Vec<Host>,
    selected: usize,
    prefs: Settings,
    icons: HashMap<String, R>,
    screens: HashMap<String, Surface>,
    viewers: HashMap<u64, Viewer>,
    scroll: f64,
    side_scroll: f64,
    mode: Mode,
    filter: Filter,
    query: String,
    highlight: Option<(Filter, String)>,
    typing: bool,
    unavailable: bool,
    preview: bool,
    message: Option<LibraryNotice>,
    page: usize,
    bus: Bus,
    inbox: Receiver<(Token, Event)>,
    discovered: Receiver<FoundEvent>,
    transfers: Vec<Transfer>,
    quitting: Vec<quitting::Request>,
    next: u64,
    save_at: u64,
    check_at: u64,
    last_draw: u64,
    last_quit_draw: u64,
    exit_update: bool,
    system_motion: bool,
    missing_icons: Vec<(String, Vec<u8>)>,
    self_id: String,
    app_visible: bool,
    resume_until: u64,
    sleeping: bool,
    local: Option<local::Sharing>,
    nav: navigation::Navigation,
}
thread_local! {
    static CLIENT:RefCell<Option<Client>>=const{RefCell::new(None)};
    static TASKS:RefCell<Vec<Task>>=const{RefCell::new(Vec::new())};
}
static DRIVER: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();
fn wake() {
    if let Some(t) = DRIVER.get() {
        t.unpark()
    }
}
fn enqueue(t: Task) {
    TASKS.with(|q| q.borrow_mut().push(t));
    wake()
}
fn client<T>(f: impl FnOnce(&mut Client) -> T) -> Option<T> {
    CLIENT.with(|c| c.try_borrow_mut().ok().and_then(|mut v| v.as_mut().map(f)))
}
fn marker() -> MainThreadMarker {
    MainThreadMarker::new().expect("AppKit main queue")
}
fn application() -> Retained<NSApplication> {
    NSApplication::sharedApplication(marker())
}
impl Client {
    fn setup(size: Size, preview: bool) -> io::Result<Self> {
        let prefs = if preview {
            Settings::default()
        } else {
            Settings::read()?
        };
        let devices = if preview {
            vec![]
        } else {
            load_peers(&store())?
                .into_iter()
                .filter(|h| valid_key(&h.key))
                .map(Host::new)
                .collect::<Vec<_>>()
        };
        let selected = devices
            .iter()
            .position(|t| t.id == prefs.selected)
            .unwrap_or_default();
        let main = Stage::new(0, "Myness", size);
        let search = gui::search_field(&main.view);
        let (bus, inbox) = mpsc::sync_channel(192);
        let (tx, discovered) = mpsc::channel();
        let mut self_id = String::new();
        if !preview {
            self_id =
                std::fs::read_to_string(bridge_store().join("bonjour-id")).unwrap_or_default();
            discovery::browse(tx);
            if !exercising() {
                main.win.setFrameAutosaveName(&ns("Myness library"));
            }
        }
        let system_motion = unsafe {
            {
                let reduced: bool = objc2::msg_send![
                    &*objc2_app_kit::NSWorkspace::sharedWorkspace(),
                    accessibilityDisplayShouldReduceMotion
                ];
                !reduced
            }
        };
        Ok(Self {
            main,
            search,
            hosts: devices,
            selected,
            prefs,
            icons: HashMap::new(),
            screens: HashMap::new(),
            viewers: HashMap::new(),
            scroll: 0.,
            side_scroll: 0.,
            mode: Mode::Library,
            filter: Filter::All,
            query: String::new(),
            highlight: None,
            typing: false,
            unavailable: false,
            preview,
            message: None,
            page: 0,
            bus,
            inbox,
            discovered,
            transfers: vec![],
            quitting: vec![],
            next: 0,
            save_at: 0,
            check_at: 0,
            last_draw: 0,
            last_quit_draw: 0,
            exit_update: false,
            system_motion,
            missing_icons: vec![],
            self_id,
            app_visible: true,
            resume_until: 0,
            sleeping: false,
            local: None,
            nav: Default::default(),
        })
    }
    fn full(&self) -> bool {
        self.main.full()
    }
    fn stage(&self, handle: u64) -> Option<&Stage> {
        if handle == 0 {
            Some(&self.main)
        } else {
            self.viewers.get(&handle).map(|p| &p.stage)
        }
    }
    fn changed(&mut self) {
        self.save_at = now_us() + 300_000;
        self.main.dirty();
    }
    fn note(&mut self, handle: u64, text: &str) {
        if let Some(viewer) = self.viewers.get_mut(&handle) {
            viewer.note(text)
        } else {
            self.message = Some(LibraryNotice {
                text: i18n::message(text).into_owned(),
                until: now_us() + 4_000_000,
                screen: None,
            });
            self.main.dirty()
        }
    }
    fn show(&self) {
        self.main.win.makeKeyAndOrderFront(None);
        self.main.win.makeFirstResponder(Some(&self.main.view));
        self.main.dirty();
    }
    fn save(&mut self) {
        if self.save_at != 0 {
            self.save_at = 0;
            if self.preview || exercising() {
                return;
            }
            if self.prefs.save().is_err() {
                self.note(
                    0,
                    t!("Couldn’t save settings", "Не удалось сохранить настройки"),
                )
            }
        }
    }
}
fn run() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--preview" | "--exercise-ui") => i18n::apply(i18n::Language::Russian),
        Some("--preview-en") => i18n::apply(i18n::Language::English),
        _ => i18n::load(&store()),
    }
    match args.first().map(String::as_str) {
        #[cfg(feature = "qa")]
        Some("--exercise-ui") => qa::start(None)?,
        #[cfg(feature = "qa")]
        Some("--exercise-fixtures") => {
            qa::start(Some(args.get(1).map(|s| s.as_str()).unwrap_or("1")))?
        }
        Some("--release-config") => println!(
            "{}",
            update::release_config().as_deref().unwrap_or("disabled")
        ),
        Some("--version") => println!("Myness {BUILD}"),
        Some("--preview" | "--preview-en") => demo::preview(Path::new(
            args.get(1).ok_or_else(|| invalid("preview path"))?,
        ))?,
        Some("--finish-update") => update::install(
            Role::Client,
            args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0),
            args.get(2).is_some_and(|s| s == "1"),
        )?,
        Some("--resume-current" | "--background") => gui::run(),
        Some(arg) if arg.starts_with("--") => return Err(invalid("Unknown flag")),
        _ => gui::run(),
    }
    Ok(())
}
fn main() {
    unsafe {
        libc::umask(0o077);
    }
    if let Err(e) = objc2::rc::autoreleasepool(|_| run()) {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
