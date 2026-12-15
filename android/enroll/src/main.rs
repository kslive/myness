//! Single-use invitation for an owner-managed Android installation. Separate
//! short-lived endpoint. Has no Bridge key, input, video or command channel.
//! The operator transfers only the verified Android public key to the selected
//! Bridges over their existing administration channel. No changes to Bridge.
use myness::{
    discovery::{networks, Lan},
    invalid,
    peers::{
        atomic, clean_name, hex, load_peers, pin_id, random, secure_dir, store, valid_key, Identity,
    },
    secure, wire,
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read},
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;
const OP: &str = "myness-invite-v1";
const LIFE: Duration = Duration::from_secs(30 * 60);
const MAX_BAD: u8 = 8;
fn unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Mac {
    key: String,
    model: String,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    ticket: String,
}
#[derive(Serialize)]
struct Profile<'a> {
    version: u8,
    host: String,
    port: u16,
    server: &'a str,
    ticket: &'a str,
    expires: u64,
    count: usize,
}

#[derive(Default)]
struct Gate {
    attempts: u8,
    claimed: Option<String>,
    confirmed: bool,
}
impl Gate {
    fn check(&mut self, secret: &str, request: &Request, peer: &str) -> bool {
        if self.attempts >= MAX_BAD || self.confirmed || !valid_key(peer) || request.op != OP {
            return false;
        }
        if !bool::from(secret.as_bytes().ct_eq(request.ticket.as_bytes())) {
            if self.claimed.is_none() {
                self.attempts += 1;
            }
            return false;
        }
        let first = self.claimed.get_or_insert_with(|| peer.to_owned());
        first == peer
    }
}
struct OneDevice {
    session: PathBuf,
    id: Identity,
    ticket: Zeroizing<String>,
    macs: Vec<Mac>,
    deadline: Instant,
    expiry: u64,
    gate: Mutex<Gate>,
    connections: AtomicUsize,
}
fn incoming(ch: &mut secure::Channel) -> io::Result<Request> {
    // Limit message size before allocating anything from network input.
    let mut buffer = [0; 160];
    let mut header = [0; 5];
    ch.read.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header[1..].try_into().unwrap()) as usize;
    if header[0] != wire::META || !(1..=buffer.len()).contains(&len) {
        return Err(invalid("Invalid invitation"));
    }
    ch.read.read_exact(&mut buffer[..len])?;
    Ok(serde_json::from_slice(&buffer[..len])?)
}
fn respond(ch: &mut secure::Channel, data: serde_json::Value) -> io::Result<()> {
    wire::Packet::json(&data)?.write(&mut ch.write)
}
impl OneDevice {
    fn expired(&self) -> bool {
        Instant::now() >= self.deadline || unix() >= self.expiry
    }
    fn serve(&self, socket: TcpStream) -> io::Result<()> {
        socket.set_nonblocking(false)?;
        // This accepts an encrypted transport to the one-shot invitation only.
        // Never allow pairing, or call host::process on this channel.
        let mut ch = secure::server(
            socket,
            &self.id,
            |_| true,
            || false,
            |_, _| false,
            |_| Err(invalid("No pairing")),
        )?;
        ch.close.set_read_timeout(Some(Duration::from_secs(5)))?;
        let req = incoming(&mut ch)?;
        let owner = ch.key.clone();
        {
            let mut gate = self.gate.lock().unwrap();
            if self.expired() || !gate.check(&self.ticket, &req, &owner) {
                return Err(invalid("Invitation unavailable"));
            }
            let file = self.session.join("request.json");
            if !file.exists() {
                atomic(
                    &file,
                    &serde_json::to_vec(&serde_json::json!({
                        "device":owner, "session":self.id.public, "macs":self.macs
                    }))?,
                )?;
                println!("Authenticated device. Waiting for the owner's trusted host list.");
            }
        }
        let ready = self.session.join("approved");
        if !ready.exists() {
            return respond(&mut ch, serde_json::json!({"op":"pending"}));
        }
        let accepted = fs::read_to_string(ready)?;
        if accepted.trim() != pin_id(&owner) || self.expired() {
            return Err(invalid("Wrong approval"));
        }
        respond(
            &mut ch,
            serde_json::json!({"op":"installed","version":1,"macs":self.macs}),
        )?;
        let ack = incoming(&mut ch)?;
        if ack.op == "saved" && ack.ticket == pin_id(&owner) {
            self.gate.lock().unwrap().confirmed = true;
        }
        Ok(())
    }
}

fn selected(labels: &[String]) -> io::Result<Vec<Mac>> {
    let list = load_peers(&store())?;
    if labels.is_empty() || labels.len() > 12 {
        return Err(invalid("Select the paired Mac labels explicitly"));
    }
    let mut result = Vec::<Mac>::new();
    for label in labels {
        let matches: Vec<_> = list.iter().filter(|p| &p.label == label).collect();
        if matches.len() != 1
            || !valid_key(&matches[0].key)
            || clean_name(label) != *label
            || !matches!(
                matches[0].kind.as_str(),
                "book" | "mini" | "imac" | "mac" | "studio"
            )
            || result.iter().any(|m| m.key == matches[0].key)
        {
            return Err(invalid(
                "Select distinct, known Macs by their current unique names",
            ));
        }
        result.push(Mac {
            key: matches[0].key.clone(),
            model: matches[0].kind.clone(),
            label: label.clone(),
            hint: None,
        });
    }
    Ok(result)
}
fn config(session: &Path, args: &[String]) -> io::Result<(Ipv4Addr, Option<Lan>, Vec<Mac>)> {
    #[cfg(feature = "qa")]
    if args == ["--loopback"] {
        let macs: Vec<Mac> =
            serde_json::from_slice(&fs::read(session.with_extension("fixtures"))?)?;
        return Ok((Ipv4Addr::LOCALHOST, None, macs));
    }
    let _ = session;
    let ip = args
        .first()
        .ok_or_else(|| invalid("Missing interface"))?
        .parse::<Ipv4Addr>()
        .map_err(|_| invalid("Bad interface"))?;
    let lan = networks()
        .into_iter()
        .find(|x| x.ip == ip && x.mask.count_ones() >= 16 && ip.is_private())
        .ok_or_else(|| invalid("Use a directly attached private network"))?;
    let mut list = selected(&args[1..])?;
    // A verified peer's current Bonjour address is only a same-subnet hint.
    let (tx, rx) = std::sync::mpsc::channel();
    myness::discovery::browse(tx);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) && list.iter().any(|m| m.hint.is_none()) {
        if let Ok(myness::discovery::Event::Found(found)) =
            rx.recv_timeout(Duration::from_millis(150))
        {
            if found.index != lan.index || !lan.contains(*found.addr.ip()) {
                continue;
            }
            if let Some(target) = list
                .iter_mut()
                .find(|m| pin_id(&m.key) == found.id && m.model == found.kind)
            {
                target.hint = Some(format!("{}-{}@{}", found.id, found.kind, found.addr));
            }
        }
    }
    Ok((ip, Some(lan), list))
}
fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let session = PathBuf::from(
        args.next()
            .ok_or_else(|| invalid("New session directory required"))?,
    );
    fs::create_dir(&session)?;
    secure_dir(&session)?;
    let (ip, network, macs) = config(&session, &args.collect::<Vec<_>>())?;
    let listener = TcpListener::bind((ip, 0))?;
    listener.set_nonblocking(true)?;
    let service = Arc::new(OneDevice {
        session: session.clone(),
        id: Identity::generate()?,
        ticket: Zeroizing::new(hex(&random::<32>()?)),
        macs,
        deadline: Instant::now() + LIFE,
        expiry: unix() + LIFE.as_secs(),
        gate: Mutex::new(Gate::default()),
        connections: AtomicUsize::new(0),
    });
    let assets = session.join("assets");
    let file = assets.join("myness-join-v1.json");
    atomic(
        &file,
        &serde_json::to_vec(&Profile {
            version: 1,
            host: ip.to_string(),
            port: listener.local_addr()?.port(),
            server: &service.id.public,
            ticket: &service.ticket,
            expires: service.expiry,
            count: service.macs.len(),
        })?,
    )?;
    println!("One local invitation ready. Valid for 30 minutes or one device.");
    let mut next_network = Instant::now();
    loop {
        {
            let gate = service.gate.lock().unwrap();
            if gate.confirmed {
                println!("Android confirmed saving the Mac list.");
                break;
            }
            if service.expired() || gate.attempts >= MAX_BAD {
                println!("Invitation closed.");
                break;
            }
        }
        if next_network <= Instant::now() {
            if let Some(lan) = network {
                if !networks().contains(&lan) {
                    println!("Network changed.");
                    break;
                }
            }
            next_network = Instant::now() + Duration::from_secs(2);
        }
        match listener.accept() {
            Ok((socket, addr)) => {
                let IpAddr::V4(peer) = addr.ip() else {
                    continue;
                };
                let local = network.map_or_else(
                    || peer.is_loopback(),
                    |lan| lan.contains(peer) && ip != peer,
                );
                if !local || service.connections.load(Ordering::Acquire) >= 5 {
                    continue;
                }
                let s = service.clone();
                s.connections.fetch_add(1, Ordering::AcqRel);
                thread::spawn(move || {
                    if let Err(_err) = s.serve(socket) {
                        #[cfg(feature = "qa")]
                        eprintln!("QA invitation not completed ({:?})", _err.kind());
                    }
                    s.connections.fetch_sub(1, Ordering::AcqRel);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(100))
            }
            Err(e) => return Err(e),
        }
    }
    if file.exists() {
        fs::remove_file(file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(value: &str) -> Request {
        Request {
            op: OP.into(),
            ticket: value.into(),
        }
    }
    #[test]
    fn only_receipt_owner_can_resume() {
        let mut gate = Gate::default();
        let correct = "a".repeat(64);
        let wrong = "b".repeat(64);
        let ticket = "1".repeat(64);
        assert!(!gate.check(&ticket, &request("wrong"), &wrong));
        assert!(gate.check(&ticket, &request(&ticket), &correct));
        assert!(!gate.check(&ticket, &request(&ticket), &wrong));
        assert!(gate.check(&ticket, &request(&ticket), &correct));
        gate.confirmed = true;
        assert!(!gate.check(&ticket, &request(&ticket), &correct));
    }
    #[test]
    fn bounded_attempts() {
        let mut gate = Gate::default();
        let key = "a".repeat(64);
        for _ in 0..MAX_BAD {
            assert!(!gate.check("true", &request("x"), &key));
        }
        assert!(!gate.check("true", &request("true"), &key));
    }
}
