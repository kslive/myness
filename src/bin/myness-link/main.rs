//! Single-session adapter for the Orca panel. Only connects to a saved peer
//! discovered on a directly attached LAN. No pairing, SSH or file APIs.
mod android;
mod api;
mod input;
mod jpeg;
mod video;

use input::Controller;
use myness::{
    connection::{Connection as Channel, Writer},
    discovery::{browse, Event},
    key, now_us,
    peers::{load_peers, pin_id, store, valid_key, Identity, Peer},
    secure::client,
    wire::{Out, Packet, META},
    Command, Reply, PROTOCOL,
};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read},
    net::{Shutdown, TcpStream},
    sync::{
        atomic::Ordering::*,
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use video::Pipeline;

type Result<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Avc,
    Jpeg,
}
impl Mode {
    fn parse(profile: &str, codec: &str) -> Result<Self> {
        match (profile, codec) {
            ("avc", "avc") => Ok(Self::Avc),
            ("mobile", "jpeg") => Ok(Self::Jpeg),
            _ => Err("video"),
        }
    }
    fn quality(self, level: usize) -> u8 {
        match (self, level) {
            (Self::Jpeg, 0 | 1) | (Self::Avc, 0) => 4,
            (Self::Avc, 1) => 1,
            _ => 2,
        }
    }
}
fn select(peers: &[Peer], slot: &str) -> Result<Peer> {
    if slot.is_empty()
        || slot.len() > 64
        || !slot
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("pairing");
    }
    let mut matching = peers.iter().filter(|p| {
        valid_key(&p.key)
            && if api::host_ok(slot) {
                api::host_id(&p.key) == slot
            } else {
                p.id == slot
                    || p.extra
                        .get("legacy")
                        .and_then(Value::as_str)
                        .unwrap_or(&p.label)
                        == slot
            }
    });
    let peer = matching.next().ok_or("pairing")?;
    if matching.next().is_some() {
        return Err("pairing");
    }
    Ok(peer.clone())
}
fn connect(slot: &str) -> Result<(Channel, bool)> {
    if slot == myness::local::HOST {
        return hello(myness::local::connect().map_err(|_| "offline")?);
    }
    let dir = store();
    let peer = select(&load_peers(&dir).map_err(|_| "pairing")?, slot)?;
    if !dir.join("identity.key").is_file() {
        return Err("pairing");
    }
    let identity = Identity::load(&dir).map_err(|_| "pairing")?;
    let pin = pin_id(&peer.key);
    let (tx, rx) = mpsc::channel();
    browse(tx);
    let until = Instant::now() + Duration::from_secs(6);
    while let Ok(event) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        if let Event::Found(f) = event {
            if f.id != pin {
                continue;
            }
            let Ok(socket) = TcpStream::connect_timeout(&f.addr.into(), Duration::from_secs(2))
            else {
                continue;
            };
            let channel =
                client(socket, &identity, &peer.key, &pin, |_| false).map_err(|_| "pairing")?;
            return hello(channel.into());
        }
    }
    Err("offline")
}

fn hello(mut channel: Channel) -> Result<(Channel, bool)> {
    channel
        .close
        .set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|_| "offline")?;
    channel
        .close
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|_| "offline")?;
    let reply = Packet::read(&mut channel.read)
        .and_then(|p| p.parse::<Reply>())
        .map_err(|_| "offline")?;
    match reply {
        Reply::Hello {
            v: PROTOCOL,
            access,
            ..
        } if access.capture => Ok((channel, access.control)),
        Reply::Hello { .. } => Err("denied"),
        _ => Err("video"),
    }
}
enum Request {
    Panel(Value),
    Guard(Packet),
    Finish(Result<()>),
}
fn read_panel(tx: &SyncSender<Request>, mut input: impl BufRead) -> Result<()> {
    const LIMIT: u64 = 32_768;
    loop {
        let mut bytes = Vec::new();
        let size = (&mut input)
            .take(LIMIT + 1)
            .read_until(b'\n', &mut bytes)
            .map_err(|_| "video")?;
        if size == 0 {
            return Ok(());
        }
        if size as u64 > LIMIT || !bytes.ends_with(b"\n") {
            return Err("video");
        }
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| "video")?;
        if v == json!(["stop"]) {
            return Ok(());
        }
        tx.send(Request::Panel(v)).map_err(|_| "video")?;
    }
}
fn send(w: &mut Writer, c: Command) -> Result<()> {
    Packet::json(&c)
        .and_then(|p| p.write(w))
        .map_err(|_| "offline")
}
fn profile(v: &Value) -> Option<usize> {
    jpeg::PRESETS
        .iter()
        .position(|&(w, q, hz)| *v == json!(["quality", w, q, hz]))
}
fn gesture_delay(v: &Value, remaining: &mut u64) -> Duration {
    if v[0] != "p" || v.as_array().is_none_or(|a| a.len() != 4) {
        return Duration::ZERO;
    }
    let ms = v[3].as_u64().unwrap_or_default().min(20).min(*remaining);
    *remaining -= ms;
    Duration::from_millis(ms)
}
// A touch pair starts with a positioning move and Option, then a short
// sequence of paced moves before pressing. Exclude ordinary keyboard input.
fn pinch_setup(events: &[Value]) -> bool {
    events.first().is_some_and(|e| e[0] == "m")
        && events
            .get(1)
            .is_some_and(|e| e[0] == "k" && e[1] == 18 && e[2] == 1 && e[3] == 4)
        && events.get(2).is_some_and(|e| e[0] == "p")
        && events
            .iter()
            .take(12)
            .any(|e| e[0] == "b" && e[1] == 1 && e[2] == 1)
}
// A Pong travels behind preceding input on the same connection. It means
// Bridge posted the events, not that AppKit has finished its next frame.
// Leave a display interval for the two contact edges. All barriers in the
// batch share a deadline. Plain taps and single-finger swipes bypass them.
fn sync_modifiers(
    w: &mut Writer,
    pipeline: &Pipeline,
    start: Instant,
    minimum_ms: u64,
) -> Result<bool> {
    let now = Instant::now();
    let limit = Duration::from_millis(430);
    if start.elapsed() >= limit {
        return Ok(false);
    }
    let t = now_us();
    send(w, Command::Ping { t })?;
    if !pipeline.wait_input(t, limit.saturating_sub(start.elapsed())) {
        return Ok(false);
    }
    let rest = Duration::from_millis(minimum_ms).saturating_sub(now.elapsed());
    if rest >= limit.saturating_sub(start.elapsed()) {
        return Ok(false);
    }
    if !rest.is_zero() {
        thread::sleep(rest);
    }
    Ok(start.elapsed() < limit)
}
struct Session {
    local: bool,
    mode: Mode,
    control: bool,
    input: Controller,
    target: Option<myness::Window>,
}
impl Session {
    // Drop the rest of a stale gesture and release modifiers on both ends.
    // A delayed video frame or Pong alone must not tear down the stream.
    fn cancel_gesture(&mut self, w: &mut Writer) -> Result<()> {
        self.input = Controller::default();
        send(
            w,
            Command::Input {
                input: self.input.event(key::RESET),
            },
        )
    }
    fn commands(&mut self, w: &mut Writer, pipeline: &Pipeline, v: Value) -> Result<()> {
        match v[0].as_str() {
            Some("focus")
                if self.control && self.target.is_some() && pipeline.held.load(Acquire) =>
            {
                if let Some(window) = self
                    .target
                    .as_ref()
                    .filter(|w| android::eligible(self.local, self.control, w))
                {
                    android::restore(window);
                }
                send(
                    w,
                    Command::Input {
                        input: self.input.event(key::FOCUS),
                    },
                )?;
            }
            Some("refresh") if self.mode == Mode::Avc => {
                pipeline.counters.refresh.store(true, Release);
                send(w, Command::Refresh)?;
            }
            Some("quality") => {
                if let Some(level) = profile(&v) {
                    let old = pipeline.level.swap(level, AcqRel);
                    if old != level {
                        let value = self.mode.quality(level);
                        if value != self.mode.quality(old) {
                            send(w, Command::Quality { value })?
                        }
                        send(w, Command::Refresh)?;
                    }
                }
            }
            _ => {
                let events = if v[0] == "batch" {
                    let Some(items) = v[1].as_array().filter(|a| a.len() <= 96) else {
                        return Ok(());
                    };
                    items.as_slice()
                } else {
                    std::slice::from_ref(&v)
                };
                // Keep a short gesture's velocity across a batched panel read.
                // Bound total delay so stop/reset and new input cannot starve.
                let mut pacing = 82;
                let simulator = self.control
                    && self
                        .target
                        .as_ref()
                        .is_some_and(|t| t.app == myness::SIMULATOR);
                let mut setup = simulator
                    && !pipeline.held.load(Acquire)
                    && !pipeline.checking.load(Acquire)
                    && pinch_setup(events);
                let start = Instant::now();
                if setup {
                    send(
                        w,
                        Command::Input {
                            input: self.input.event(key::FOCUS),
                        },
                    )?;
                }
                let mut waits = 0;
                for (idx, event) in events.iter().enumerate() {
                    let change_center = setup
                        && event[0] == "p"
                        && events
                            .get(idx + 1)
                            .is_some_and(|e| e[0] == "k" && e[1] == 16);
                    let release = simulator
                        && event[0] == "b"
                        && event[1] == 1
                        && event[2] == 0
                        && self.input.pinching();
                    let press = setup && event[0] == "b" && event[1] == 1 && event[2] == 1;
                    if (change_center || release) && waits < 4 {
                        waits += 1;
                        if !sync_modifiers(w, pipeline, start, if release { 18 } else { 0 })? {
                            return self.cancel_gesture(w);
                        }
                    }
                    if event[0] == "b" {
                        setup = false;
                    }
                    if self.control {
                        let wait = gesture_delay(event, &mut pacing);
                        if !wait.is_zero() {
                            thread::sleep(wait);
                        }
                    }
                    if (pipeline.held.load(Acquire) || pipeline.checking.load(Acquire))
                        && event[0] != "reset"
                    {
                        continue;
                    }
                    for input in self.input.parse(event) {
                        if !self.control {
                            if !matches!(input.event, key::MOVE | key::RESET) {
                                return Err("denied");
                            }
                            continue;
                        }
                        let reset = input.event == key::RESET;
                        send(w, Command::Input { input })?;
                        // Desktop focus arms pointer motion only. This never
                        // raises a remote app when the presenter takes over.
                        if reset && self.target.is_none() {
                            send(
                                w,
                                Command::Input {
                                    input: self.input.event(key::FOCUS),
                                },
                            )?;
                        }
                    }
                    if press && self.input.pinching() && waits < 4 {
                        waits += 1;
                        if !sync_modifiers(w, pipeline, start, 16)? {
                            return self.cancel_gesture(w);
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn run(&mut self, mut channel: Channel) -> Result<()> {
        let mode = self.mode;
        let pipeline = Pipeline::new();
        let (out, output) = Out::new(6);
        let (tx, events) = mpsc::sync_channel(64);
        let w = &mut channel.write;
        // Measure the path separately from encoder setup.
        send(w, Command::Ping { t: now_us() })?;
        let quality = mode.quality(1);
        let mut guard = None;
        let command = if let Some(row) = &self.target {
            let (feedback, rx) = Out::new(8);
            let sink = tx.clone();
            thread::spawn(move || {
                for packet in rx {
                    if sink.send(Request::Guard(packet)).is_err() {
                        break;
                    }
                }
            });
            guard = Some((myness::stage::WindowGuard::new(row), feedback));
            Command::Watch {
                app: row.app.clone(),
                pid: row.pid,
                id: row.id,
                quality,
            }
        } else {
            Command::Desktop { quality }
        };
        send(w, command)?;
        if self.control {
            send(
                w,
                Command::Input {
                    input: self.input.event(key::FOCUS),
                },
            )?;
        }
        out.send(&json!({"event":"access","control":self.control}))
            .map_err(|_| "video")?;
        let reader = channel.read;
        let video = pipeline.clone();
        let q = out.clone();
        let end = tx.clone();
        thread::spawn(move || {
            let _ = end.send(Request::Finish(video.receive(reader, q, guard).map_err(
                |e| match e.kind() {
                    io::ErrorKind::NotFound => "gone",
                    io::ErrorKind::PermissionDenied => "denied",
                    io::ErrorKind::InvalidData => "video",
                    _ => "offline",
                },
            )));
        });
        let video = pipeline.clone();
        let q = out.clone();
        let end = tx.clone();
        thread::spawn(move || {
            let _ = end.send(Request::Finish(video.encode(mode, q).map_err(|_| "video")));
        });
        let video = pipeline.clone();
        let end = tx.clone();
        thread::spawn(move || {
            let _ = end.send(Request::Finish(video.present(output).map_err(|_| "video")));
        });
        thread::spawn(move || {
            let result = read_panel(&tx, io::stdin().lock());
            let _ = tx.send(Request::Finish(result));
        });
        let mut last_frames = 0;
        let mut last = Instant::now();
        let cycle = Duration::from_secs(1);
        let result = loop {
            match events.recv_timeout(cycle.saturating_sub(last.elapsed())) {
                Ok(Request::Finish(result)) => break result,
                Ok(Request::Guard(packet)) => {
                    if packet.write(w).is_err() {
                        break Err("offline");
                    }
                }
                Ok(Request::Panel(v)) => {
                    if let Err(reason) = self.commands(w, &pipeline, v) {
                        break Err(reason);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break Err("offline"),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if last.elapsed() >= cycle {
                let frames = pipeline.frames.load(Relaxed);
                let fps =
                    ((frames - last_frames) as f64 / last.elapsed().as_secs_f64()).round() as u32;
                last = Instant::now();
                last_frames = frames;
                let stats = json!({"event":"stats","rtt":pipeline.rtt.load(Relaxed),"fps":fps});
                let _ = out.try_packet(Packet::json(&stats).expect("fixed fields"));
                let t = now_us();
                if let Err(e) = send(w, Command::Ping { t }) {
                    break Err(e);
                }
                if pipeline.held.load(Acquire) {
                    continue;
                }
                let quiet = t.saturating_sub(pipeline.last_us.load(Relaxed));
                if quiet > 9_000_000 {
                    break Err("video");
                }
                if quiet > 1_800_000 || pipeline.counters.refresh.load(Acquire) {
                    if let Err(e) = send(w, Command::Refresh) {
                        break Err(e);
                    }
                }
            }
        };
        if self.control {
            let _ = send(
                w,
                Command::Input {
                    input: Controller::default().event(key::RESET),
                },
            );
        }
        let _ = send(w, Command::Stop);
        let _ = channel.close.shutdown(Shutdown::Both);
        result
    }
}
fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (slot, profile, codec, selector) = match args.as_slice() {
        [arg] if arg == "api" => {
            api::run();
            return Ok(());
        }
        [arg] if arg == "--version" => {
            println!("Myness Link {}", myness::BUILD);
            return Ok(());
        }
        [slot, profile, codec] => (slot, profile, codec, None),
        [slot, profile, codec, sel] if api::host_ok(slot) && api::window_ok(sel) => {
            (slot, profile, codec, Some(sel))
        }
        _ => return Err("invalid"),
    };
    let mode = Mode::parse(profile, codec)?;
    let (mut channel, control) = connect(slot)?;
    let target = selector
        .map(|t| api::resolve(&mut channel, slot, t))
        .transpose()?;
    let local = slot == myness::local::HOST;
    if let Some(w) = target
        .as_ref()
        .filter(|w| !w.visible && android::eligible(local, control, w))
    {
        android::restore(w);
    }
    Session {
        local,
        mode,
        control,
        target,
        input: Controller::default(),
    }
    .run(channel)
}
fn main() {
    if let Err(reason) = run() {
        let body = json!({"event":"error","reason":reason}).to_string();
        let _ = video::write(&mut io::stdout().lock(), META, body.as_bytes(), now_us());
        std::process::exit(1)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_single_registered_slot() {
        let p = Peer::paired("a".repeat(64), "Desk", "desktop");
        assert!(select(&[], "Desk").is_err());
        assert!(select(std::slice::from_ref(&p), "../Desk").is_err());
        assert!(select(std::slice::from_ref(&p), "Desk").is_ok());
        let mut paired = p.clone();
        paired.extra.insert("legacy".into(), json!("oldSlot"));
        assert!(select(std::slice::from_ref(&paired), "oldSlot").is_ok());
        assert!(select(std::slice::from_ref(&paired), "Desk").is_err());
        assert!(select(&[p.clone(), p], "Desk").is_err());
    }
    #[test]
    fn pinch_setup_excludes_plain_input() {
        let pair = json!([
            ["m", 1, 2],
            ["k", 18, 1, 4],
            ["p", 1, 2, 16],
            ["p", 2, 3, 16],
            ["b", 1, 1]
        ]);
        assert!(pinch_setup(pair.as_array().unwrap()));
        for ordinary in [
            json!([["m", 1, 2], ["b", 1, 1]]),
            json!([["m", 1, 2], ["k", 18, 1, 4], ["b", 1, 1]]),
            json!([["m", 1, 2], ["k", 18, 1, 4], ["p", 1, 2, 16], ["reset"]]),
            json!([
                ["k", 16, 1, 1],
                ["k", 18, 1, 5],
                ["p", 1, 2, 16],
                ["b", 1, 1]
            ]),
        ] {
            assert!(!pinch_setup(ordinary.as_array().unwrap()));
        }
    }
    #[test]
    fn expired_gesture_releases_input_without_losing_video() {
        let mut writer: Writer = Box::new(io::sink());
        let mut session = Session {
            local: false,
            mode: Mode::Avc,
            control: true,
            input: Controller::default(),
            target: None,
        };
        let pipe = Pipeline::new();
        let old = Instant::now() - Duration::from_secs(1);
        session.input.parse(&json!(["k", 18, 1, 4]));
        session.input.parse(&json!(["b", 1, 1]));
        assert!(session.input.pinching());
        assert!(!sync_modifiers(&mut writer, &pipe, old, 16).unwrap());
        session.cancel_gesture(&mut writer).unwrap();
        assert!(!session.input.pinching());
        assert!(session.input.parse(&json!(["b", 1, 0])).is_empty());
        let tap = session.input.parse(&json!(["b", 1, 1]));
        assert_eq!(tap[0].flags, 0);
        assert_eq!(tap[0].n, 1);
    }
    #[test]
    fn pacing_is_bounded_per_batch() {
        let mut budget = 26;
        assert_eq!(
            gesture_delay(&json!(["m", 1, 2]), &mut budget).as_millis(),
            0
        );
        assert_eq!(
            gesture_delay(&json!(["p", 1, 2, 60]), &mut budget).as_millis(),
            20
        );
        assert_eq!(
            gesture_delay(&json!(["p", 1, 2, 10]), &mut budget).as_millis(),
            6
        );
        assert_eq!(
            gesture_delay(&json!(["p", 1, 2, 10]), &mut budget).as_millis(),
            0
        );
    }
    #[test]
    fn command_bounds() {
        let (tx, rx) = mpsc::sync_channel(4);
        assert!(read_panel(&tx, &b"[\"batch\",[[\"m\",0,1]]]\n[\"stop\"]\n"[..]).is_ok());
        assert!(matches!(rx.try_recv(), Ok(Request::Panel(_))));
        assert!(rx.try_recv().is_err());
        assert!(read_panel(&tx, &vec![0; 32769][..]).is_err());
        assert!(read_panel(&tx, &b"[\"t\",\"x\"]"[..]).is_err());
        assert!(Mode::parse("native", "avc").is_err());
        assert_eq!(profile(&json!(["quality", 1600, 81, 11])), Some(2));
        assert_eq!(profile(&json!(["quality", 1600, 100, 60])), None);
    }
}
