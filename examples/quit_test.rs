//! Run on idle, paired test hosts. This exercise never targets any user app.
#[path = "../src/bin/client/quit.rs"]
mod quit;
use myness::{discovery::*, peers::*, secure::client, wire::Packet, Command, Reply, PROTOCOL};
use std::{
    io,
    net::TcpStream,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
const TEST: &str = "org.myness.examples.scene";

fn inspect(found: Found, peer: Peer, n: usize) -> io::Result<()> {
    let identity = Identity::load(&store())?;
    let connect = || {
        let socket = TcpStream::connect_timeout(&found.addr.into(), Duration::from_secs(3))?;
        client(socket, &identity, &peer.key, &found.id, |_| false)
    };
    let mut meta = connect()?;
    let Reply::Hello {
        v: PROTOCOL,
        version,
        ..
    } = Packet::read(&mut meta.read)?.parse()?
    else {
        return Err(io::Error::other("no greeting"));
    };
    let mode = std::env::args().nth(2);
    if mode.as_deref() == Some("--state") {
        Packet::json(&Command::Status)?.write(&mut meta.write)?;
        if let Reply::Status { ids, windows, .. } = Packet::read(&mut meta.read)?.parse()? {
            eprintln!(
                "#{n} running={} rows={:?}",
                ids.iter().any(|a| a == TEST),
                windows
                    .iter()
                    .filter(|w| w.app == TEST)
                    .map(|w| (w.id, w.visible))
                    .collect::<Vec<_>>()
            );
        }
        return Ok(());
    }
    let expect_hidden = mode.as_deref() == Some("--expect-hidden");
    let hidden = expect_hidden || mode.as_deref() == Some("--hidden");
    if mode.as_deref() == Some("--windowless") || hidden {
        Packet::json(&Command::Status)?.write(&mut meta.write)?;
        let Reply::Status { ids, windows, .. } = Packet::read(&mut meta.read)?.parse()? else {
            return Err(io::Error::other("no initial status"));
        };
        let rows: Vec<_> = windows.iter().filter(|w| w.app == TEST).collect();
        if !ids.iter().any(|a| a == TEST)
            || (hidden && (rows.len() != 1 || rows[0].visible))
            || (!hidden && !rows.is_empty())
        {
            eprintln!(
                "running={} rows={:?}",
                ids.iter().any(|a| a == TEST),
                windows
                    .iter()
                    .filter(|w| w.app == TEST)
                    .map(|w| (w.id, w.visible))
                    .collect::<Vec<_>>()
            );
            return Err(io::Error::other(
                "expected a running fixture with no windows",
            ));
        }
        let plan = quit::Plan {
            app: TEST.into(),
            anchor: rows.first().map(|w| (w.pid, w.id)),
        };
        let now = Instant::now();
        let supports = |patch| {
            semver::Version::parse(&version).is_ok_and(|v| v >= semver::Version::new(2, 1, patch))
        };
        if expect_hidden || (!hidden && !supports(2)) || (hidden && !supports(0)) {
            if !matches!(quit::run(&plan, connect),Err(ref e) if e.to_string() == quit::NO_WINDOW) {
                return Err(io::Error::other("expected an unavailable bridge operation"));
            }
            Packet::json(&Command::Status)?.write(&mut meta.write)?;
            if !matches!(Packet::read(&mut meta.read)?.parse()?, Reply::Status { ids, windows,.. } if ids.iter().any(|id| id == TEST) && windows.iter().filter(|w| w.app == TEST).map(|w| (w.pid,w.id,w.visible)).eq(rows.iter().map(|w| (w.pid,w.id,w.visible))))
            {
                return Err(io::Error::other("fixture changed"));
            }
            println!("#{n} {version} · no eligible window, fixture unmodified");
            return Ok(());
        }
        quit::run(&plan, connect)?;
        Packet::json(&Command::Status)?.write(&mut meta.write)?;
        let Reply::Status { ids, windows, .. } = Packet::read(&mut meta.read)?.parse()? else {
            return Err(io::Error::other("no final status"));
        };
        if ids.iter().any(|a| a == TEST) || windows.iter().any(|w| w.app == TEST) {
            return Err(io::Error::other("fixture did not quit"));
        }
        // A second attempt must not relaunch the now-absent app.
        quit::run(&plan, connect)?;
        Packet::json(&Command::Status)?.write(&mut meta.write)?;
        if !matches!(Packet::read(&mut meta.read)?.parse()?, Reply::Status { ids, .. } if !ids.iter().any(|id| id == TEST))
        {
            return Err(io::Error::other("quit of absent app launched it"));
        }
        println!(
            "#{n} {version} · no visible windows (hidden={hidden}) · app quit and stayed gone in {} ms",
            now.elapsed().as_millis()
        );
        return Ok(());
    }
    Packet::json(&Command::Launch { app: TEST.into() })?.write(&mut meta.write)?;
    let Reply::Windows { app, windows } = Packet::read(&mut meta.read)?.parse()? else {
        return Err(io::Error::other("fixture did not open"));
    };
    let [row] = windows.as_slice() else {
        return Err(io::Error::other("expected exactly one fixture window"));
    };
    if app != TEST
        || row.app != TEST
        || !row.title.starts_with("Myness Test ")
        || row.pid <= 0
        || row.id == 0
    {
        return Err(io::Error::other("wrong fixture"));
    }
    let mut plan = quit::Plan {
        app: TEST.into(),
        anchor: Some((row.pid, row.id.wrapping_add(1))),
    };
    if quit::run(&plan, connect).is_ok() {
        return Err(io::Error::other("obsolete target accepted"));
    }
    Packet::json(&Command::Status)?.write(&mut meta.write)?;
    let Reply::Status { ids, windows, .. } = Packet::read(&mut meta.read)?.parse()? else {
        return Err(io::Error::other("no status"));
    };
    if !ids.iter().any(|a| a == TEST)
        || !windows
            .iter()
            .any(|w| w.app == TEST && w.pid == row.pid && w.id == row.id)
    {
        return Err(io::Error::other("fixture missing after stale command"));
    }
    println!(
        "#{n} {version} · rejected stale id · visible={}",
        row.visible
    );
    plan.anchor = Some((row.pid, row.id));
    let now = Instant::now();
    if mode.as_deref() == Some("--expect-decline") {
        // A native Dismiss can report a save panel before the independent
        // process probe. Either path must preserve the same window and show
        // exactly one attempted termination in the fixture's counters.
        if !matches!(quit::run(&plan, connect),Err(ref e) if matches!(e.to_string().as_str(),
            quit::NOT_QUIT | "Окно пока открыто. Проверь, нужно ли сохранить документ."
            | "Приложение отклонило запрос на выход"))
        {
            return Err(io::Error::other("expected a refused quit"));
        }
        Packet::json(&Command::Status)?.write(&mut meta.write)?;
        let Reply::Status { ids, windows, .. } = Packet::read(&mut meta.read)?.parse()? else {
            return Err(io::Error::other("no final status"));
        };
        if !ids.iter().any(|a| a == TEST)
            || !windows.iter().any(|w| {
                w.app == TEST
                    && w.pid == row.pid
                    && w.id == row.id
                    && w.title == "Myness Test 0-1-0"
            })
        {
            return Err(io::Error::other(
                "expected the original fixture to remain after one refused request",
            ));
        }
        println!(
            "#{n} {version} · declined once, no replay, original window still open after {} ms",
            now.elapsed().as_millis()
        );
        return Ok(());
    }
    quit::run(&plan, connect)?;
    Packet::json(&Command::Status)?.write(&mut meta.write)?;
    let Reply::Status { ids, windows, .. } = Packet::read(&mut meta.read)?.parse()? else {
        return Err(io::Error::other("no final status"));
    };
    if ids.iter().any(|a| a == TEST) || windows.iter().any(|w| w.app == TEST) {
        return Err(io::Error::other("fixture is still running"));
    }
    println!(
        "#{n} {version} · app and window gone in {} ms",
        now.elapsed().as_millis()
    );
    Ok(())
}
fn main() -> io::Result<()> {
    let peers = load_peers(&store())?;
    let slots = std::env::args()
        .nth(1)
        .ok_or_else(|| io::Error::other("provide paired fixture indices such as 1 or 123"))?;
    if slots.is_empty()
        || slots.len() > 9
        || !slots
            .bytes()
            .all(|n| (b'1'..=b'9').contains(&n) && (n - b'0') as usize <= peers.len())
    {
        return Err(io::Error::other("invalid index"));
    }
    let mut tasks = std::collections::BTreeMap::new();
    let (tx, rx) = mpsc::channel();
    browse(tx);
    let deadline = Instant::now() + Duration::from_secs(8);
    while let Ok(event) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if let Event::Found(f) = event {
            if let Some((i, p)) = peers
                .iter()
                .enumerate()
                .find(|(_, p)| valid_key(&p.key) && pin_id(&p.key) == f.id)
            {
                let n = i + 1;
                if slots.contains(&n.to_string()) && !tasks.contains_key(&n) {
                    let peer = p.clone();
                    tasks.insert(n, thread::spawn(move || inspect(f, peer, n)));
                }
                if tasks.len() == slots.len() {
                    break;
                }
            }
        }
    }
    let mut ok = tasks.len() == slots.len();
    for (n, t) in tasks {
        if let Err(e) = t.join().unwrap() {
            eprintln!("#{n} {e}");
            ok = false;
        }
    }
    if !ok {
        return Err(io::Error::other("incomplete test"));
    }
    Ok(())
}
