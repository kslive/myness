//! Optional local diagnostics. No screenshots, bundle names, window titles, clipboard,
//! credentials, paths or addresses in output. Only connects to previously trusted peers.
use myness::{discovery::*, peers::*, secure::client, wire::Packet, Command, Reply, PROTOCOL};
use std::{
    collections::HashSet,
    io,
    net::TcpStream,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
fn inspect(found: Found, peer: Peer, index: usize) -> io::Result<()> {
    let id = Identity::load(&store())?;
    let t = Instant::now();
    let socket = TcpStream::connect_timeout(&found.addr.into(), Duration::from_secs(3))?;
    let mut conn = client(socket, &id, &peer.key, &found.id, |_| false)?;
    let Reply::Hello { v, version, access } = Packet::read(&mut conn.read)?.parse()? else {
        return Err(io::Error::other("no greeting"));
    };
    assert_eq!(v, PROTOCOL);
    if std::env::args().any(|a| a == "--request-permissions") {
        for (control, granted) in [(false, access.capture), (true, access.control)] {
            if granted {
                continue;
            }
            Packet::json(&Command::Permission { control })?.write(&mut conn.write)?;
            let _: Reply = Packet::read(&mut conn.read)?.parse()?;
        }
    }
    let elapsed = t.elapsed().as_millis();
    Packet::json(&Command::Catalog)?.write(&mut conn.write)?;
    let Reply::Catalog { apps, windows, .. } = Packet::read(&mut conn.read)?.parse()? else {
        return Err(io::Error::other("no catalog"));
    };
    let now = Instant::now();
    Packet::json(&Command::Ping { t: 0 })?.write(&mut conn.write)?;
    assert!(matches!(
        Packet::read(&mut conn.read)?.parse::<Reply>()?,
        Reply::Pong { .. }
    ));
    let rtt = now.elapsed().as_micros();
    Packet::json(&Command::Stop)?.write(&mut conn.write)?;
    println!(
        "#{}: v{} capture={} input={} apps={} windows={} handshake={}ms ping={}µs",
        index + 1,
        version,
        access.capture,
        access.control,
        apps.len(),
        windows.len(),
        elapsed,
        rtt
    );
    Ok(())
}
fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--public") {
        println!("{}", Identity::load(&store())?.public);
        return Ok(());
    }
    let peers = load_peers(&store())?;
    let mut done = HashSet::new();
    let (tx, rx) = mpsc::channel();
    browse(tx);
    let mut tasks = Vec::new();
    let end = Instant::now() + Duration::from_secs(8);
    while let Ok(event) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Event::Found(f) = event {
            if let Some((i, p)) = peers
                .iter()
                .enumerate()
                .find(|(_, p)| valid_key(&p.key) && pin_id(&p.key) == f.id)
            {
                if done.insert(i) {
                    let peer = p.clone();
                    tasks.push(thread::spawn(move || inspect(f, peer, i)));
                    if done.len() == peers.len() {
                        break;
                    }
                }
            }
        }
    }
    println!("Bonjour: {}/{} trusted", done.len(), peers.len());
    let mut bad = 0;
    for task in tasks {
        if let Err(e) = task.join().unwrap() {
            eprintln!("connection: {e}");
            bad += 1
        }
    }
    if bad > 0 || done.is_empty() || done.len() != peers.len() {
        return Err(io::Error::other("missing connections"));
    }
    Ok(())
}
