//! Mac-only loopback fixture for a separate Android emulator. It never uses the
//! real trust store, screen capture, clipboard, or accessibility services.
use base64::{engine::general_purpose::STANDARD, Engine};
use myness::{
    apple::*, live::ANDROID, media::*, peers::*, secure, wire::*, App, Command, Permissions, Reply,
    Window, SIMULATOR,
};
use objc2_app_kit::NSWorkspace;
use std::{
    io,
    net::{Shutdown, TcpListener, TcpStream},
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering::*},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
mod pixels;
use pixels::draw;

fn access() -> Permissions {
    Permissions {
        capture: true,
        control: true,
    }
}
fn inventory() -> (Vec<App>, Vec<(String, String)>, Vec<Window>) {
    let source = [
        (
            "com.apple.finder",
            "Finder",
            "/System/Library/CoreServices/Finder.app",
            0,
        ),
        ("com.apple.Safari", "Safari", "/Applications/Safari.app", 2),
        (
            "com.apple.Notes",
            "Заметки",
            "/System/Applications/Notes.app",
            0,
        ),
        (
            "com.apple.Terminal",
            "Терминал",
            "/System/Applications/Utilities/Terminal.app",
            3,
        ),
        (
            SIMULATOR,
            "Simulator",
            "/Applications/Xcode.app/Contents/Developer/Applications/Simulator.app",
            3,
        ),
        (
            ANDROID,
            "Android Emulator",
            "/System/Applications/Utilities/Screen Sharing.app",
            3,
        ),
        (
            "com.apple.cal",
            "Календарь",
            "/System/Applications/Calendar.app",
            0,
        ),
        (
            "com.apple.TextEdit",
            "TextEdit",
            "/System/Applications/TextEdit.app",
            0,
        ),
        (
            "com.apple.mail",
            "Почта",
            "/System/Applications/Mail.app",
            1,
        ),
        (
            "com.apple.MobileSMS",
            "Сообщения",
            "/System/Applications/Messages.app",
            1,
        ),
        (
            "com.apple.FaceTime",
            "FaceTime",
            "/System/Applications/FaceTime.app",
            1,
        ),
        (
            "com.apple.Maps",
            "Карты",
            "/System/Applications/Maps.app",
            6,
        ),
        (
            "com.apple.Photos",
            "Фото",
            "/System/Applications/Photos.app",
            4,
        ),
        (
            "com.apple.Music",
            "Музыка",
            "/System/Applications/Music.app",
            5,
        ),
        (
            "com.apple.Preview",
            "Просмотр",
            "/System/Applications/Preview.app",
            4,
        ),
        (
            "com.apple.Calculator",
            "Калькулятор",
            "/System/Applications/Calculator.app",
            6,
        ),
    ];
    let mut apps = Vec::new();
    let mut icons = Vec::new();
    for (i, (id, name, path, cat)) in source.into_iter().enumerate() {
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&ns(path));
        if let Some(data) = png(&icon, 104, 104) {
            icons.push((id.into(), STANDARD.encode(data)));
        }
        apps.push(App {
            id: id.into(),
            name: name.into(),
            category: cat,
            active: i < 6,
            icon_key: id.into(),
        });
    }
    let windows = [
        ("com.apple.Safari", "Myness", 1040., 740.),
        (SIMULATOR, "iPhone 17 Pro", 402., 874.),
        (ANDROID, "Android Emulator - Pixel 9:5554", 412., 896.),
        (SIMULATOR, "iPad Air 11″", 928., 640.),
        ("com.apple.Safari", "Стартовая страница", 1024., 678.),
        ("com.apple.finder", "Документы", 832., 560.),
        ("com.apple.Notes", "Список покупок", 764., 508.),
        ("com.apple.Terminal", "Terminal", 860., 630.),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (app, title, w, h))| Window {
        id: i as u32 + 10,
        pid: i as i32 + 123,
        app: app.into(),
        title: title.into(),
        visible: true,
        w,
        h,
    })
    .collect();
    (apps, icons, windows)
}
type Inventory = (Vec<App>, Vec<(String, String)>, Vec<Window>);
struct Host {
    id: Identity,
    allowed: Mutex<Vec<String>>,
    data: Inventory,
}
fn serve(s: TcpStream, host: Arc<Host>) -> io::Result<()> {
    let mut ch = secure::server(
        s,
        &host.id,
        |k| match std::env::var_os("QA_TRUST") {
            Some(path) => std::fs::read_to_string(path).is_ok_and(|s| s.trim() == k),
            None => host.allowed.lock().unwrap().iter().any(|a| a == k),
        },
        || std::env::var_os("QA_TRUST").is_none(),
        |_, _| true,
        |k| {
            host.allowed.lock().unwrap().push(k.to_string());
            Ok(())
        },
    )?;
    let (out, rx) = Out::new(32);
    let cancel = Arc::new(AtomicBool::new(false));
    let exit = cancel.clone();
    let shut = ch.close.try_clone()?;
    thread::spawn(move || {
        let _ = writer(rx, ch.write);
        exit.store(true, Release);
        let _ = shut.shutdown(Shutdown::Both);
    });
    out.send(&Reply::Hello {
        v: myness::PROTOCOL,
        version: "2.2.4 (QA)".into(),
        access: access(),
    })?;
    let (apps, icons, inventory) = &host.data;
    let mut windows = inventory.clone();
    let stats = Arc::new(Counters::default());
    let sound = Arc::new(AtomicBool::new(false));
    let feedback = std::env::var_os("QA_FEEDBACK").map(|_| Arc::new(AtomicBool::new(false)));
    let mut streaming = false;
    let mut transfer = None;
    while let Ok(p) = Packet::read(&mut ch.read) {
        if p.0 == FILE {
            if let Some((_, size)) = &mut transfer {
                *size -= p.1.len() as u64;
            }
            continue;
        }
        let cmd: Command = p.parse()?;
        match cmd {
            Command::Catalog => out.send(&Reply::Catalog {
                apps: apps.clone(),
                windows: windows.clone(),
                access: access(),
            })?,
            Command::Status => out.send(&Reply::Status {
                ids: apps
                    .iter()
                    .filter(|a| a.active)
                    .map(|a| a.id.clone())
                    .collect(),
                windows: windows.clone(),
                access: access(),
            })?,
            Command::Icons { keys } => out.send(&Reply::Icons {
                items: icons
                    .iter()
                    .filter(|(k, _)| keys.contains(k))
                    .cloned()
                    .collect(),
            })?,
            Command::Windows { app } | Command::Launch { app } => {
                let mut rows: Vec<_> = windows.iter().filter(|w| w.app == app).cloned().collect();
                if rows.is_empty() {
                    let w = Window {
                        app: app.clone(),
                        title: "Окно приложения".into(),
                        id: 92,
                        pid: 932,
                        w: 800.,
                        h: 520.,
                        visible: true,
                    };
                    rows.push(w.clone());
                    windows.push(w);
                }
                out.send(&Reply::Windows { app, windows: rows })?
            }
            Command::Watch { .. } | Command::Desktop { .. } if !streaming => {
                let window = match cmd {
                    Command::Watch { app, id, pid, .. } => windows
                        .iter()
                        .find(|w| w.app == app && w.pid == pid && w.id == id)
                        .cloned()
                        .ok_or_else(|| myness::invalid("Окно закрыто"))?,
                    _ => Window {
                        w: 1440.,
                        h: 900.,
                        visible: true,
                        ..Window::default()
                    },
                };
                streaming = true;
                let tx = out.clone();
                let exit = cancel.clone();
                let counters = stats.clone();
                let audio = sound.clone();
                let marker = feedback.clone();
                thread::spawn(move || {
                    let _ = video(tx, counters, exit, window, audio, marker);
                });
            }
            Command::Input { input: i } => {
                if i.event == 1 {
                    if let Some(marker) = &feedback {
                        marker.fetch_xor(true, AcqRel);
                    }
                }
                println!(
                    "input {} {:.4} {:.4} {} {} {} dx={} len={}",
                    i.event,
                    i.x,
                    i.y,
                    i.code,
                    i.n,
                    i.flags,
                    i.z,
                    i.text.len()
                );
            }
            Command::Refresh | Command::Quality { .. } => stats.refresh.store(true, Release),
            Command::Ping { t } => out.send(&Reply::Pong { t })?,
            Command::Copy { .. } => out.send(&Reply::Clip {
                data: myness::Clip::Text {
                    value: "Пример текста из Myness".into(),
                },
            })?,
            Command::Paste { .. } => out.send(&Reply::Notice {
                message: "Вставлено".into(),
            })?,
            Command::Put { name, size } => {
                transfer = Some((name.clone(), size));
                out.send(&Reply::Begin { name, size })?;
            }
            Command::Done => {
                if let Some((name, 0)) = transfer.take() {
                    out.send(&Reply::Saved { name })?;
                }
            }
            Command::Audio { on } => {
                sound.store(on, Release);
                out.send(&Reply::Audio { on })?
            }
            Command::Dismiss { app, id, pid, quit } => {
                windows.retain(|w| w.id != id);
                out.send(&Reply::Dismissed { app, id, pid, quit })?
            }
            Command::Stop => break,
            _ => {}
        }
    }
    cancel.store(true, Release);
    let _ = out.send(&Reply::End);
    Ok(())
}
fn video(
    out: Out,
    stats: Arc<Counters>,
    cancel: Arc<AtomicBool>,
    window: Window,
    sound: Arc<AtomicBool>,
    feedback: Option<Arc<AtomicBool>>,
) -> io::Result<()> {
    let vary = std::env::var_os("QA_VARY").is_some();
    let flash = std::env::var_os("QA_FLASH").is_some();
    let fps = if std::env::var_os("QA_RATE").is_some() {
        60
    } else {
        30
    };
    let big = std::env::var_os("QA_LARGE").is_some();
    let epoch = Instant::now();
    for pass in 0..if vary { 300 } else { 1 } {
        let div = if vary && pass % 2 != 0 { 2 } else { 1 };
        let (w, h) = if big {
            (2048 / div, 1280 / div)
        } else {
            ((window.w as u32 / div) & !1, (window.h as u32 / div) & !1)
        };
        let enc = if window.app == ANDROID || (vary && pass % 3 == 2) {
            Encoder::h264(
                w,
                h,
                fps,
                if big { 9_000_000 } else { 2_000_000 },
                out.clone(),
                stats.clone(),
            )?
        } else {
            Encoder::new(
                w,
                h,
                fps,
                if big { 9_000_000 } else { 2_000_000 },
                out.clone(),
                stats.clone(),
            )?
        };
        out.send(&Reply::Format {
            window: window.clone(),
            w,
            h,
            fps,
            hardware: enc.hardware,
            codec: enc.codec().into(),
        })?;
        // A real resize can leave a gap between the format announcement and its IDR.
        if pass > 0 {
            thread::sleep(Duration::from_millis(90));
        }
        let frames = if vary { 60 } else { 18000 };
        for frame in pass * frames..(pass + 1) * frames {
            if cancel.load(Acquire) {
                break;
            }
            let black = flash && (frame % 23 == 12 || (420..480).contains(&frame));
            let marker = feedback.as_ref().map(|value| value.load(Acquire));
            let pb = draw(w, h, frame, black, marker);
            unsafe { enc.encode(pb.0)? };
            if fps == 60 && frame % 120 == 0 {
                println!(
                    "rate t={:.3} encoded={} dropped={}",
                    epoch.elapsed().as_secs_f32(),
                    stats.encoded.load(Acquire),
                    stats.dropped.load(Acquire)
                );
            }
            if sound.load(Acquire) {
                let _ = out.try_packet(Packet(AUDIO, vec![0; 6400]));
            }
            thread::sleep(
                (epoch + Duration::from_secs_f64((frame + 1) as f64 / fps as f64))
                    .saturating_duration_since(Instant::now()),
            );
        }
        enc.complete();
        if cancel.load(Acquire) {
            break;
        }
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let host = Arc::new(Host {
        id: Identity::generate()?,
        allowed: Mutex::new(vec![]),
        data: objc2::rc::autoreleasepool(|_| inventory()),
    });
    let listener = TcpListener::bind("127.0.0.1:0")?;
    println!(
        "{} {}",
        listener.local_addr()?.port(),
        pin_id(&host.id.public)
    );
    if let Some(path) = std::env::var_os("QA_PIN") {
        std::fs::write(
            path,
            format!("{} {}", listener.local_addr()?.port(), host.id.public),
        )?;
    }
    for sock in listener.incoming() {
        let host = host.clone();
        let s = sock?;
        thread::spawn(move || {
            let _ = serve(s, host);
        });
    }
    Ok(())
}
