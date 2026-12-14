//! Independent, authenticated sessions for catalogs, each stream and uploads.
//! No DNS, TCP, file or decoder work on the AppKit thread. A token belongs to
//! exactly one connection, so late frames cannot be delivered to a new window.
use myness::{
    discovery::Found,
    files::{Receive, Source},
    media::{Decoder, Display},
    peers::*,
    wire::*,
    *,
};
use std::{
    io,
    net::{Shutdown, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::*},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

pub type Token = u64;
pub type Bus = SyncSender<(Token, Event)>;
pub enum Event {
    Ready {
        key: String,
        version: String,
        access: Permissions,
    },
    Data(Reply),
    Checking,
    Shelved,
    Download(PathBuf),
    Progress(u64, u64),
    End(String),
    Update(String),
}
pub enum Job {
    Library {
        pair: bool,
    },
    Stream {
        target: Option<Window>,
        quality: u8,
        display: Arc<Display>,
    },
    Upload(Source),
    Quit(crate::quit::Plan),
}
#[derive(Default)]
struct Cancel {
    closed: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
}
impl Cancel {
    fn close(&self) {
        self.closed.store(true, Release);
        if let Some(s) = self.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}
pub struct Link {
    pub token: Token,
    channel: Out,
    stop: Arc<Cancel>,
    pub started: u64,
    ping_at: u64,
    pub last_in: u64,
    pub lag: u64,
    pub online: bool,
    pub sound: Arc<AtomicBool>,
    expected: Arc<Mutex<Option<(String, u64)>>>,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.stop.close()
    }
}
fn reason(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::InvalidData if e.to_string().chars().any(|c| ('А'..='я').contains(&c)) => {
            e.to_string().chars().take(180).collect()
        }
        io::ErrorKind::ConnectionRefused => "Bridge пока недоступен".into(),
        io::ErrorKind::PermissionDenied => "Проверь доступ к локальной сети".into(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "Мак не ответил вовремя".into(),
        _ => "Связь прервалась".into(),
    }
}
impl Link {
    pub fn start(bus: &Bus, found: &Found, key: &str, job: Job) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let token = NEXT.fetch_add(1, Relaxed);
        let stop = Arc::new(Cancel::default());
        let sound = Arc::new(AtomicBool::new(false));
        let (channel, rx) = Out::new(64);
        let expected = Arc::new(Mutex::new(None));
        let task = Worker {
            token,
            events: bus.clone(),
            found: found.clone(),
            key: key.to_owned(),
            stop: stop.clone(),
            channel: channel.clone(),
            sound: sound.clone(),
            expected: expected.clone(),
        };
        thread::spawn(move || {
            let result = task.run(job, rx);
            task.stop.close();
            let _ = task.events.send((
                token,
                Event::End(result.err().map(reason).unwrap_or_default()),
            ));
            crate::wake();
        });
        Self {
            token,
            channel,
            stop,
            started: now_us(),
            ping_at: 0,
            last_in: now_us(),
            lag: 0,
            online: false,
            sound,
            expected,
        }
    }
    pub fn disconnect(&self) {
        self.stop.close()
    }
    pub fn command(&self, cmd: Command) -> bool {
        if self.stop.closed.load(Acquire) {
            return false;
        }
        let Ok(packet) = Packet::json(&cmd) else {
            return false;
        };
        match self.channel.try_packet(packet) {
            Ok(()) => true,
            Err(mpsc::TrySendError::Full(_))
                if matches!(
                    cmd,
                    Command::Input {
                        input: Input {
                            event: key::MOVE,
                            ..
                        }
                    }
                ) =>
            {
                true
            }
            // Never strand a depressed key/button on a saturated input queue.
            Err(_) => {
                self.stop.close();
                false
            }
        }
    }
    pub fn get(&self, token: String, name: String, size: u64) -> bool {
        let mut slot = self.expected.lock().unwrap();
        if slot.is_some() || size > files::LIMIT {
            return false;
        }
        *slot = Some((name, size));
        self.command(Command::Get { token })
    }
    pub fn heartbeat(&mut self, stream: bool) {
        if !self.online {
            return;
        }
        let t = now_us();
        if t.saturating_sub(self.last_in) > 23_000_000 {
            self.stop.close();
            return;
        }
        if t.saturating_sub(self.ping_at) > if stream { 2_000_000 } else { 6_000_000 } {
            self.command(Command::Ping { t });
            self.ping_at = t;
        }
    }
    pub fn received(&mut self, event: &Event) {
        self.last_in = now_us();
        match event {
            Event::Ready { .. } => self.online = true,
            Event::Data(Reply::Pong { t }) if *t == self.ping_at => {
                let rtt = self.last_in.saturating_sub(*t);
                self.lag = if self.lag == 0 {
                    rtt
                } else {
                    (self.lag * 2 + rtt) / 3
                }
            }
            _ => {}
        }
    }
}
struct Worker {
    token: Token,
    events: Bus,
    found: Found,
    key: String,
    stop: Arc<Cancel>,
    channel: Out,
    sound: Arc<AtomicBool>,
    expected: Arc<Mutex<Option<(String, u64)>>>,
}
impl Worker {
    fn emit(&self, v: Event) -> io::Result<()> {
        self.events
            .send((self.token, v))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        crate::wake();
        Ok(())
    }
    fn connect(&self, id: &Identity, pair: bool) -> io::Result<secure::Channel> {
        if self.stop.closed.load(Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let socket = TcpStream::connect_timeout(&self.found.addr.into(), Duration::from_secs(3))?;
        *self.stop.socket.lock().unwrap() = Some(socket.try_clone()?);
        if self.stop.closed.load(Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if !pair && !valid_key(&self.key) {
            return Err(invalid("Сначала подключи этот Мак"));
        }
        secure::client(socket, id, &self.key, &self.found.id, |code| {
            if !pair {
                return false;
            }
            let code = code.to_owned();
            let stop = self.stop.clone();
            main_sync(move || !stop.closed.load(Acquire) && paint::pair_confirm(&code, false))
        })
    }
    fn run(&self, job: Job, rx: mpsc::Receiver<Packet>) -> io::Result<()> {
        let id = Identity::load(&store())?;
        if let Job::Quit(plan) = &job {
            return crate::quit::run(plan, || self.connect(&id, false));
        }
        let pair = matches!(job, Job::Library { pair: true });
        let secure::Channel {
            mut read,
            mut write,
            key,
            ..
        } = self.connect(&id, pair)?;
        let Reply::Hello { v, version, access } = Packet::read(&mut read)?.parse()? else {
            return Err(invalid("Нужен Myness Bridge"));
        };
        if v != PROTOCOL {
            return Err(invalid("Обнови Myness и Bridge до совместимых версий"));
        }
        if self.stop.closed.load(Acquire) {
            return Ok(());
        }
        if pair {
            add(
                &store(),
                Peer::paired(
                    key.clone(),
                    &label(&self.found.kind, &self.found.id),
                    &self.found.kind,
                ),
            )?;
        }
        self.emit(Event::Ready {
            key,
            version,
            access,
        })?;
        let mut decoder = None;
        let mut guard = None;
        match job {
            Job::Quit(_) => {
                unreachable!("quit only uses dedicated command and verification channels")
            }
            Job::Library { .. } => Packet::json(&Command::Catalog)?.write(&mut write)?,
            Job::Stream {
                target,
                quality,
                display,
            } => {
                let request = if let Some(row) = target {
                    guard = Some(myness::stage::WindowGuard::new(&row));
                    Command::Watch {
                        app: row.app,
                        id: row.id,
                        pid: row.pid,
                        quality,
                    }
                } else {
                    Command::Desktop { quality }
                };
                Packet::json(&request)?.write(&mut write)?;
                decoder = Some(Decoder::new(display));
            }
            Job::Upload(file) => {
                let size = file.size;
                Packet::json(&Command::Put {
                    name: file.name.clone(),
                    size,
                })?
                .write(&mut write)?;
                match Packet::read(&mut read)?.parse()? {
                    Reply::Begin { name, size: n } if n == size && file.name == name => {}
                    Reply::Fail { message } => return Err(invalid(&message)),
                    _ => return Err(invalid("Передача не подтверждена")),
                }
                let mut last = 0;
                file.send(&mut write, |n| {
                    if now_us() - last > 100_000 {
                        let _ = self.emit(Event::Progress(n, size));
                        last = now_us()
                    }
                })?;
                Packet::json(&Command::Done)?.write(&mut write)?;
                let saved: Reply = Packet::read(&mut read)?.parse()?;
                if !matches!(saved, Reply::Saved { .. } | Reply::Fail { .. }) {
                    return Err(invalid("Файл не подтверждён"));
                }
                self.emit(Event::Data(saved))?;
                let _ = Packet::json(&Command::Stop)?.write(&mut write);
                return Ok(());
            }
        }
        let cancel = self.stop.clone();
        thread::spawn(move || {
            let _ = writer(rx, write);
            cancel.close();
        });
        let mut player = None;
        let mut file: Option<(Receive, u64)> = None;
        let mut last = 0;
        let mut retry = 0;
        loop {
            let packet = Packet::read(&mut read)?;
            match packet.0 {
                META => {
                    let msg: Reply = packet.parse()?;
                    match msg {
                        Reply::End => return Ok(()),
                        Reply::Begin { name, size } => {
                            if file.is_some()
                                || self.expected.lock().unwrap().take()
                                    != Some((name.clone(), size))
                            {
                                return Err(invalid("Файл не запрошен"));
                            }
                            file = Some((Receive::new(&name, size)?, size));
                        }
                        Reply::Saved { .. } => {
                            let (d, _) = file.take().ok_or_else(|| invalid("Неизвестный файл"))?;
                            self.emit(Event::Download(d.finish()?))?;
                        }
                        Reply::Audio { on } => {
                            if !on {
                                player = None;
                            }
                            self.emit(Event::Data(Reply::Audio { on }))?;
                        }
                        Reply::Fail { .. } => {
                            self.expected.lock().unwrap().take();
                            file = None;
                            self.emit(Event::Data(msg))?
                        }
                        _ => {
                            if let Some(g) = guard.as_mut() {
                                let checking = g.checking();
                                if let Some(event) = g.filter(msg, &self.channel)? {
                                    self.emit(match event {
                                        myness::stage::Event::Data(msg) => Event::Data(msg),
                                        myness::stage::Event::Shelved => Event::Shelved,
                                    })?
                                } else if !checking && g.checking() {
                                    self.emit(Event::Checking)?
                                }
                            } else {
                                self.emit(Event::Data(msg))?
                            }
                        }
                    }
                }
                KEY | FRAME => {
                    if guard
                        .as_mut()
                        .is_some_and(|g| !g.accept_frame(packet.0 == KEY))
                    {
                        continue;
                    }
                    let d = decoder.as_mut().ok_or_else(|| invalid("Нет потока"))?;
                    if let Err(e) = d.push(&packet.1, packet.0 == KEY) {
                        if retry >= 4 {
                            return Err(e);
                        }
                        if packet.0 == KEY || retry == 0 {
                            self.channel.send(&Command::Refresh)?;
                            retry += 1;
                        }
                    } else if packet.0 == KEY {
                        retry = 0;
                    }
                }
                AUDIO if decoder.is_some() && self.sound.load(Acquire) => {
                    if player.is_none() {
                        player = audio::Player::new()
                    }
                    if let Some(ref mut queue) = player {
                        queue.play(&packet.1)
                    }
                }
                AUDIO => {}
                FILE => {
                    let (d, size) = file.as_mut().ok_or_else(|| invalid("Файл не запрошен"))?;
                    d.chunk(&packet.1)?;
                    if now_us() - last > 100_000 {
                        self.emit(Event::Progress(d.count, *size))?;
                        last = now_us()
                    }
                }
                _ => return Err(invalid("Неизвестный пакет")),
            }
        }
    }
}
