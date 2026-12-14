use crate::interface;
use myness::{peers::*, secure, *};
use std::{
    collections::HashMap,
    io,
    net::{Shutdown, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*},
        Arc, Mutex,
    },
    thread,
};
pub struct Hub {
    pub id: Identity,
    pub kind: String,
    pub accepting: AtomicBool,
    pub pair_until: AtomicU64,
    pub clients: Mutex<HashMap<u64, TcpStream>>,
    pub busy: AtomicUsize,
    prompt: AtomicBool,
    pub updating: AtomicBool,
}
impl Hub {
    pub fn new(id: Identity) -> Arc<Self> {
        Arc::new(Self {
            id,
            kind: model().into(),
            accepting: AtomicBool::new(true),
            pair_until: AtomicU64::new(0),
            clients: Mutex::new(HashMap::new()),
            busy: AtomicUsize::new(0),
            prompt: AtomicBool::new(false),
            updating: AtomicBool::new(false),
        })
    }
    pub fn arm(&self) {
        self.pair_until.store(now_us() + 180_000_000, Release)
    }
    pub fn open(&self) -> bool {
        self.accepting.load(Acquire) && self.pair_until.load(Acquire) > now_us()
    }
    pub fn disconnect(&self) {
        self.pair_until.store(0, Release);
        for s in self.clients.lock().unwrap().values() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    pub fn run(self: Arc<Self>) {
        let tag = pin_id(&self.id.public);
        // Share only the same non-secret identifier advertised by Bonjour.
        // The controller never reads the Bridge's Noise identity file.
        let _ = atomic(&bridge_store().join("bonjour-id"), tag.as_bytes());
        discovery::serve(
            &tag,
            &self.kind,
            || self.accepting.load(Acquire),
            |socket| {
                if self.busy.fetch_add(1, AcqRel) >= 32 {
                    self.busy.fetch_sub(1, AcqRel);
                    return;
                }
                let hub = self.clone();
                thread::spawn(move || {
                    let _ = objc2::rc::autoreleasepool(|_| hub.connection(socket));
                    hub.busy.fetch_sub(1, AcqRel);
                });
            },
        )
    }
    fn connection(&self, socket: TcpStream) -> io::Result<()> {
        let dir = bridge_store();
        let link = secure::server(
            socket,
            &self.id,
            |key| has(&dir, key),
            || self.open(),
            |code, _| {
                if self.prompt.swap(true, AcqRel) {
                    return false;
                }
                let c = code.to_owned();
                let accepted = main_sync(move || interface::approve(&c));
                self.prompt.store(false, Release);
                accepted && self.open()
            },
            |key| {
                if !self.open() {
                    return Err(invalid("Срок подтверждения истёк"));
                }
                let label = label("mac", &pin_id(key));
                add(&dir, Peer::paired(key.to_owned(), &label, "mac"))?;
                self.pair_until.store(0, Release);
                Ok(())
            },
        )?;
        let token = u64::from_ne_bytes(random()?);
        {
            let mut active = self.clients.lock().unwrap();
            if !self.accepting.load(Acquire) || !has(&dir, &link.key) || active.len() >= 24 {
                return Err(invalid("Сеанс недоступен"));
            }
            active.insert(token, link.close.try_clone()?);
        }
        let result = host::process(link.into(), host::Origin::Bridge(interface::permission));
        if let Some(conn) = self.clients.lock().unwrap().remove(&token) {
            let _ = conn.shutdown(Shutdown::Both);
        }
        result
    }
}
#[cfg(test)]
#[path = "file_session.rs"]
mod file_session;
