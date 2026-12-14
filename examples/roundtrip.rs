//! Launch and exercise only the local test fixture on already paired machines.
//! The client refuses any other app, PID or title. No image or key content is logged.
use myness::{
    discovery::*, key::*, media::*, peers::*, secure::client, wire::*, Command, Input, Reply,
};
use std::{
    collections::HashSet,
    io,
    net::TcpStream,
    sync::{atomic::Ordering::*, mpsc, Arc},
    thread,
    time::{Duration, Instant},
};
const TEST: &str = "org.myness.examples.scene";
fn run(found: Found, peer: Peer, index: usize, launch: bool) -> io::Result<()> {
    let id = Identity::load(&store())?;
    let socket = TcpStream::connect_timeout(&found.addr.into(), Duration::from_secs(3))?;
    let mut conn = client(socket, &id, &peer.key, &found.id, |_| false)?;
    let Reply::Hello {
        access, version, ..
    } = Packet::read(&mut conn.read)?.parse()?
    else {
        return Err(io::Error::other("no greeting"));
    };
    if !access.capture {
        return Err(io::Error::other("screen permission"));
    }
    let mut tx = |command: Command| Packet::json(&command)?.write(&mut conn.write);
    let command = if launch {
        Command::Launch { app: TEST.into() }
    } else {
        Command::Windows { app: TEST.into() }
    };
    tx(command)?;
    let reply: Reply = Packet::read(&mut conn.read)?.parse()?;
    let Reply::Windows { windows, app } = reply else {
        return Err(io::Error::other("no test window"));
    };
    if app != TEST || windows.len() != 1 || !windows[0].title.starts_with("Myness Test ") {
        return Err(io::Error::other("fixture absent"));
    }
    let row = &windows[0];
    let base: Vec<_> = row
        .title
        .strip_prefix("Myness Test ")
        .unwrap_or_default()
        .split('-')
        .filter_map(|s| s.parse::<u32>().ok())
        .collect();
    if base.len() != 3 {
        return Err(io::Error::other("unexpected fixture"));
    }
    let expected = format!(
        "Myness Test {}-{}-{}",
        base[0] + 1,
        base[1] + 1,
        base[2] + 1
    );
    let target = if row.w.round() == 754. { 714 } else { 754 };
    let begin = Instant::now();
    tx(Command::Watch {
        app: TEST.into(),
        id: row.id,
        pid: row.pid,
        quality: 2,
    })?;
    let display = Arc::new(Display::default());
    let mut video = Decoder::new(display.clone());
    let mut first = None;
    let mut format = String::new();
    let mut bytes = 0u64;
    let mut response = false;
    let mut clicked = false;
    let mut ok = false;
    let mut size = false;
    let mut did_resize = false;
    let sound = std::env::args().any(|a| a == "--audio");
    let mut sound_start = false;
    let mut sound_stop = false;
    let mut audio_on = false;
    let mut audio_off = false;
    let mut audio_packets = 0usize;
    let mut announced = 0;
    while begin.elapsed().as_secs() < 15 {
        let packet = Packet::read(&mut conn.read)?;
        bytes += packet.1.len() as u64;
        match packet.0 {
            META => match packet.parse::<Reply>()? {
                Reply::Format {
                    window,
                    w,
                    h,
                    codec,
                    hardware,
                    ..
                } => {
                    if window.id != row.id
                        || window.app != TEST
                        || window.pid != row.pid
                        || !hardware
                    {
                        return Err(io::Error::other("wrong target"));
                    }
                    announced += 1;
                    if announced > 1 && window.w.round() == target as f64 {
                        size = true
                    }
                    format = format!("{codec} {w}x{h}");
                }
                Reply::Fail { message } => {
                    eprintln!("#{} {message}", index + 1);
                }
                Reply::Windows { app, windows } => {
                    for w in &windows {
                        if let Some(cnt) = w.title.strip_prefix("Myness Test ") {
                            if cnt.chars().all(|c| c.is_ascii_digit() || c == '-') {
                                println!("QA events (mouse-key-scroll) {cnt}")
                            }
                        }
                    }
                    ok = app == TEST
                        && windows
                            .iter()
                            .any(|w| w.id == row.id && w.title == expected);
                    response = true;
                }
                Reply::Audio { on: true } => audio_on = true,
                Reply::Audio { on: false } => audio_off = true,
                Reply::End => break,
                _ => {}
            },
            AUDIO if sound => {
                if packet.1.is_empty()
                    || packet.1.len() > 32768
                    || !packet.1.len().is_multiple_of(4)
                {
                    return Err(io::Error::other("bad PCM block"));
                }
                audio_packets += 1;
            }
            KEY | FRAME => {
                video.push(&packet.1, packet.0 == KEY)?;
                first.get_or_insert(begin.elapsed());
            }
            _ => {}
        }
        let elapsed = begin.elapsed().saturating_sub(first.unwrap_or_default());
        if first.is_some() && access.control && elapsed.as_millis() > 500 && !clicked {
            clicked = true;
            for (event, n, code) in [
                (FOCUS, 0, 0),
                (MOVE, 0, 0),
                (DOWN, 1, 0),
                (UP, 1, 0),
                (KEYDOWN, 0, 0),
                (KEYUP, 0, 0),
                (SCROLL, 50, 0),
            ] {
                tx(Command::Input {
                    input: Input {
                        event,
                        flags: 0,
                        x: 0.105,
                        y: 0.224,
                        code,
                        n,
                        z: 0,
                        text: String::new(),
                    },
                })?;
                thread::sleep(Duration::from_millis(if event == FOCUS { 145 } else { 12 }));
            }
        }
        if sound && elapsed.as_millis() > 890 && !sound_start {
            tx(Command::Audio { on: true })?;
            sound_start = true;
        }
        if sound && elapsed.as_millis() > 3260 && !sound_stop {
            tx(Command::Audio { on: false })?;
            sound_stop = true;
        }
        if elapsed.as_millis() > 2400 && !did_resize {
            tx(Command::Windows { app: TEST.into() })?;
            if access.control {
                tx(Command::Resize { w: target, h: 475 })?
            }
            did_resize = true;
        }
        if elapsed.as_millis() > 4200 {
            break;
        }
    }
    tx(Command::Stop)?;
    video.drain();
    let time = first.ok_or_else(|| io::Error::other("no image"))?;
    let total = display.frames.load(Acquire);
    let fps = total as f64 / begin.elapsed().saturating_sub(time).as_secs_f64();
    let hw = display.hardware.load(Acquire);
    println!("#{} {} hw={} frames={} {:.1}fps first={}ms compressed={}KiB response={} mouse+key+scroll={} resized={}",index+1,format,hw,total,fps,time.as_millis(),bytes/1024,response,ok,size);
    if sound {
        println!(
            "#{} audio on={audio_on} off={audio_off} PCM blocks={audio_packets}",
            index + 1
        );
        if !audio_on || !audio_off {
            return Err(io::Error::other("sound control failed"));
        }
    }
    if !hw || total == 0 || !response || access.control && (!ok || !size) {
        return Err(io::Error::other("fixture check failed"));
    }
    if std::env::args().any(|s| s == "--lifecycle") {
        if !access.control
            || semver::Version::parse(&version).map_or(true, |v| v < semver::Version::new(2, 1, 0))
        {
            return Err(io::Error::other(
                "lifecycle needs a paired 2.1 Bridge with Accessibility",
            ));
        }
        let socket = TcpStream::connect_timeout(&found.addr.into(), Duration::from_secs(3))?;
        let mut link = client(socket, &id, &peer.key, &found.id, |_| false)?;
        if !matches!(Packet::read(&mut link.read)?.parse()?, Reply::Hello { .. }) {
            return Err(io::Error::other("no greeting"));
        }
        let mut ask = |cmd: Command| -> io::Result<Reply> {
            Packet::json(&cmd)?.write(&mut link.write)?;
            Packet::read(&mut link.read)?.parse()
        };
        let (mut target, mut process) = (row.id, row.pid);
        for quit in [false, true] {
            if target == 0 || process <= 0 {
                return Err(io::Error::other("invalid fixture identity"));
            }
            let reply = ask(Command::Dismiss {
                app: TEST.into(),
                id: target,
                pid: process,
                quit,
            })?;
            match reply {
                Reply::Dismissed {
                    app,
                    id,
                    pid,
                    quit: q,
                } if app == TEST && id == target && pid == process && q == quit => {}
                Reply::Fail { message } => return Err(io::Error::other(message)),
                _ => return Err(io::Error::other("dismiss refused")),
            }
            thread::sleep(Duration::from_millis(330));
            if !matches!(ask(Command::Windows{app:TEST.into()})?,Reply::Windows{app,windows} if app==TEST&&windows.is_empty())
            {
                return Err(io::Error::other("fixture remained open"));
            }
            if !quit {
                let Reply::Windows { app, windows } = ask(Command::Launch { app: TEST.into() })?
                else {
                    return Err(io::Error::other("reopening failed"));
                };
                if app != TEST
                    || windows.len() != 1
                    || windows[0].app != TEST
                    || windows[0].title != "Myness Test 0-0-0"
                    || (windows[0].id, windows[0].pid) == (target, process)
                {
                    return Err(io::Error::other("invalid replacement window"));
                }
                let old = Command::Dismiss {
                    app: TEST.into(),
                    id: target,
                    pid: process,
                    quit: false,
                };
                if !matches!(ask(old)?, Reply::Fail { .. }) {
                    return Err(io::Error::other("stale target accepted"));
                }
                (target, process) = (windows[0].id, windows[0].pid);
            }
        }
        Packet::json(&Command::Stop)?.write(&mut link.write)?;
        println!(
            "#{} closed, relaunched, rejected outdated ID, quit fixture",
            index + 1
        );
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let filter = std::env::args().nth(1).unwrap_or_default();
    let launch = std::env::args().any(|s| s == "--launch");
    let peers = load_peers(&store())?;
    let selected: HashSet<usize> = if filter.is_empty() {
        (0..peers.len()).collect()
    } else {
        let indices: HashSet<_> = filter
            .bytes()
            .filter(u8::is_ascii_digit)
            .filter_map(|v| v.checked_sub(b'1'))
            .map(usize::from)
            .collect();
        if indices.len() != filter.len() || indices.iter().any(|i| *i >= peers.len()) {
            return Err(io::Error::other(
                "Use distinct paired device numbers, 1 through 9",
            ));
        }
        indices
    };
    let mut done = HashSet::new();
    let (tx, rx) = mpsc::channel();
    browse(tx);
    let end = Instant::now() + Duration::from_secs(5);
    let mut workers = Vec::new();
    while let Ok(event) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Event::Found(f) = event {
            if let Some((i, p)) = peers
                .iter()
                .enumerate()
                .find(|(_, p)| valid_key(&p.key) && pin_id(&p.key) == f.id)
            {
                if selected.contains(&i) && done.insert(i) {
                    let peer = p.clone();
                    workers.push(thread::spawn(move || run(f, peer, i, launch)));
                    if done.len() == selected.len() {
                        break;
                    }
                }
            }
        }
    }
    if done.is_empty() {
        return Err(io::Error::other("no matching paired devices"));
    }
    let mut errors = 0;
    for t in workers {
        if let Err(e) = t.join().unwrap() {
            eprintln!("{e}");
            errors += 1
        }
    }
    if done != selected {
        return Err(io::Error::other("Some requested test hosts did not reply"));
    }
    if errors > 0 {
        return Err(io::Error::other("roundtrip failed"));
    }
    Ok(())
}
