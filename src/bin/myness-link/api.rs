//! Narrow local IPC for an Orca worker. One JSON request on stdin, one response
//! on stdout. Never accept a network address, path, shell or raw Bridge command.
use super::{connect, send, Result};
use myness::{
    connection::Connection as Channel,
    discovery::{browse, Event},
    peers::{load_peers, pin_id, store, valid_key},
    wire::Packet,
    Command, Reply, Window,
};
use serde::Deserialize;
use serde_json::{json, Value};

use std::{
    collections::HashSet,
    io::{self, Read},
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Query {
    Hosts,
    Live { host: String },
    Catalog { host: String },
    Icons { host: String, keys: Vec<String> },
    Launch { host: String, app: String },
    Windows { host: String, app: String },
    Close { host: String, window: String },
    Quit { host: String, app: String },
}

pub fn host_id(key: &str) -> String {
    format!("h{}", pin_id(key))
}
pub fn id(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|u| u.is_ascii_hexdigit() && !u.is_ascii_uppercase())
}
pub fn host_ok(s: &str) -> bool {
    s == myness::local::HOST || s.strip_prefix('h').is_some_and(|p| id(p, 20))
}
pub fn window_ok(s: &str) -> bool {
    s.strip_prefix('w').is_some_and(|p| id(p, 32))
}
pub fn bundle(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with(['-', '.'])
        && !s.contains("..")
        && s.bytes()
            .all(|u| u.is_ascii_alphanumeric() || matches!(u, b'-' | b'.' | b'_'))
}

pub fn hosts() -> Result<Value> {
    let peers = load_peers(&store()).map_err(|_| "pairing")?;
    let local = myness::local::available();
    let mut rows: Vec<Value> = Vec::new();
    if local {
        rows.push(json!({"id":myness::local::HOST,"name":"This Mac","kind":myness::peers::model(),"nearby":true}));
    }
    let mut keys = HashSet::new();
    let mut hosts: Vec<_> = peers
        .into_iter()
        .filter(|p| valid_key(&p.key) && keys.insert(host_id(&p.key)))
        .take(64 - rows.len())
        .collect();
    if hosts.is_empty() {
        return Ok(json!({"hosts":rows}));
    }
    let (tx, rx) = mpsc::channel();
    browse(tx);
    let mut seen = HashSet::new();
    let until = Instant::now() + Duration::from_millis(750);
    while seen.len() < hosts.len() {
        let Ok(ev) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) else {
            break;
        };
        if let Event::Found(f) = ev {
            let tag = format!("h{}", f.id);
            if keys.contains(&tag) {
                seen.insert(tag);
            }
        }
    }
    rows.extend(hosts.drain(..).map(|p|{
        let tag=host_id(&p.key);
        json!({"id":tag,"name":myness::peers::clean_name(&p.label),"kind":p.kind,"nearby":seen.contains(&tag)})
    }));
    Ok(json!({"hosts":rows}))
}

fn text(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(max)
        .collect()
}

// The opaque selector includes the peer, bundle, process and WindowServer
// instance. A stale selection must never silently open a different document.
use myness::live::{self, simulator, token};
pub fn read(ch: &mut Channel) -> Result<Reply> {
    match Packet::read(&mut ch.read)
        .and_then(|p| p.parse())
        .map_err(|_| "offline")?
    {
        Reply::Fail { message } if message.contains("окна пока нет") => {
            Err("windowless")
        }
        Reply::Fail { message }
            if message.contains("окно закрыто") || message.contains("Окно закрыто") =>
        {
            Err("gone")
        }
        Reply::Fail { .. } | Reply::Notice { .. } => Err("rejected"),
        reply => Ok(reply),
    }
}
pub fn resolve(ch: &mut Channel, host: &str, selection: &str) -> Result<Window> {
    if !host_ok(host) || !window_ok(selection) {
        return Err("invalid");
    }
    send(&mut ch.write, Command::Status)?;
    let Reply::Status { windows, .. } = read(ch)? else {
        return Err("video");
    };
    unique_window(windows, host, selection)
}
fn unique_window(windows: Vec<Window>, host: &str, selection: &str) -> Result<Window> {
    let mut found = windows
        .into_iter()
        .filter(|row| row.selectable() && token(host, row) == selection);
    let row = found.next().ok_or("gone")?;
    if found.next().is_some() {
        return Err("ambiguous");
    }
    Ok(row)
}

pub fn choices(host: &str, app: &str, windows: &[Window]) -> Value {
    let rows = windows
        .iter()
        .filter(|w| w.selectable() && w.app == app)
        .take(128)
        .map(|w| {
            json!({"id":token(host,w),"title":text(&w.title,160),"visible":w.panel_visible(),
               "width":w.w.round() as u32,"height":w.h.round() as u32})
        })
        .collect::<Vec<_>>();
    json!({"windows":rows,"simulator":simulator(app)})
}
fn flags(host: &str) -> Value {
    if host == myness::local::HOST {
        return Value::Null;
    }
    let path = store().join("library.json");
    let Ok(data) = std::fs::read(path) else {
        return Value::Null;
    };
    let Ok(dict) = serde_json::from_slice::<Value>(&data) else {
        return Value::Null;
    };
    dict["hosts"][&host[1..]].clone()
}
fn selected_activity(
    host: &str,
    cached: Option<Vec<live::Activity>>,
    direct: impl FnOnce(&str) -> Result<live::Activity>,
) -> Result<live::Activity> {
    let shared = cached.is_some();
    if let Some(selected) = cached.into_iter().flatten().find(|row| row.host == host) {
        return Ok(selected);
    }
    // Local control is explicitly opt-in. Never redirect it to a paired Mac.
    if host == myness::local::HOST {
        return Err(if shared { "denied" } else { "offline" });
    }
    // A live controller socket can have a partial snapshot during wake,
    // discovery or reconnect. Missing is distinct from zero active devices.
    direct(host)
}
fn live_windows(host: &str) -> Result<Value> {
    if !host_ok(host) {
        return Err("invalid");
    }
    let row = selected_activity(host, myness::local::activity().ok(), direct_activity)?;
    Ok(json!({"macs":[row]}))
}
fn direct_activity(host: &str) -> Result<live::Activity> {
    let (mut ch, _) = connect(host)?;
    send(&mut ch.write, Command::Status)?;
    let Reply::Status { ids, windows, .. } = read(&mut ch)? else {
        return Err("rejected");
    };
    Ok(live::activity(
        host.into(),
        ids.iter().map(String::as_str),
        &windows,
    ))
}
pub fn catalog(host: &str) -> Result<Value> {
    if !host_ok(host) {
        return Err("invalid");
    }
    let (mut ch, control) = connect(host)?;
    send(&mut ch.write, Command::Catalog)?;
    let Reply::Catalog { apps, windows, .. } = read(&mut ch)? else {
        return Err("rejected");
    };
    let prefs = flags(host);
    let mut seen = HashSet::new();
    let apps=apps.into_iter().filter(|a|bundle(&a.id)&&seen.insert(a.id.clone())&&(!simulator(&a.id)||windows.iter().any(|w|w.app==a.id&&w.selectable()))).take(1800).map(|a|{
        let n=windows.iter().filter(|w|w.app==a.id&&w.selectable()).count();
        let fav=prefs["favorites"].as_array().is_some_and(|v|v.iter().any(|s|*s==a.id));
        let recent=prefs["recent"].as_array().and_then(|v|v.iter().position(|s|*s==a.id));
        json!({"id":a.id,"name":text(&a.name,100),"group":a.category.min(7),
            "icon":if id(&a.icon_key,16){a.icon_key}else{String::new()},
            "active":a.active||n>0,"canQuit":a.id!=live::ANDROID && if host==myness::local::HOST {myness::local::closable(&a.id)} else {myness::may_quit(&a.id)},"count":n,"favorite":fav,"recent":recent,"simulator":simulator(&a.id)})
    }).collect::<Vec<_>>();
    Ok(json!({"apps":apps,"control":control}))
}
fn icons(host: &str, keys: Vec<String>) -> Result<Value> {
    if !host_ok(host) || keys.is_empty() || keys.len() > 12 || !keys.iter().all(|k| id(k, 16)) {
        return Err("invalid");
    }
    let (mut ch, _) = connect(host)?;
    send(&mut ch.write, Command::Icons { keys: keys.clone() })?;
    send(&mut ch.write, Command::Ping { t: 0 })?;
    let mut items = serde_json::Map::new();
    let mut bytes = 0;
    for _ in 0..=keys.len() {
        match read(&mut ch)? {
            Reply::Icons { items: chunk } => {
                for (key, image) in chunk.into_iter().take(6) {
                    if keys.contains(&key)
                        && image.starts_with("iVBORw0KGgo")
                        && image.len() <= 280_000
                        && bytes + image.len() < 680_000
                    {
                        bytes += image.len();
                        items.insert(key, Value::String(image));
                    }
                }
            }
            Reply::Pong { t: 0 } => return Ok(json!({"icons":items})),
            _ => return Err("rejected"),
        }
    }
    Err("rejected")
}
pub fn open(host: &str, app: &str, launch: bool) -> Result<Value> {
    if launch && simulator(app) {
        return Err("gone");
    }
    if !host_ok(host) || !bundle(app) {
        return Err("invalid");
    }
    let (mut ch, control) = connect(host)?;
    if launch && !control {
        return Err("denied");
    }
    let _ = ch.close.set_read_timeout(Some(Duration::from_secs(38)));
    let cmd = if launch {
        Command::Launch { app: app.into() }
    } else {
        Command::Windows { app: app.into() }
    };
    send(&mut ch.write, cmd)?;
    match read(&mut ch)? {
        Reply::Windows { app: id, windows } if id == app => Ok(choices(host, app, &windows)),
        _ => Err("rejected"),
    }
}
fn close(host: &str, token: &str) -> Result<Value> {
    if !host_ok(host) || !window_ok(token) {
        return Err("invalid");
    }
    let (mut ch, control) = connect(host)?;
    if !control {
        return Err("denied");
    }
    let row = resolve(&mut ch, host, token)?;
    if !myness::may_quit(&row.app) {
        return Err("denied");
    }
    send(
        &mut ch.write,
        Command::Dismiss {
            app: row.app.clone(),
            id: row.id,
            pid: row.pid,
            quit: false,
        },
    )?;
    match read(&mut ch)? {
        Reply::Dismissed {
            app,
            id,
            pid,
            quit: false,
        } if app == row.app && id == row.id && pid == row.pid => Ok(json!({"requested":true})),
        _ => Err("rejected"),
    }
}
fn quit(host: &str, app: &str) -> Result<Value> {
    if app == live::ANDROID || (host == myness::local::HOST && !myness::local::closable(app)) {
        return Err("invalid");
    }
    if !host_ok(host) || !bundle(app) || !myness::may_quit(app) {
        return Err("invalid");
    }
    let (mut ch, control) = connect(host)?;
    if !control {
        return Err("denied");
    }
    send(&mut ch.write, Command::QuitApp { app: app.into() })?;
    match read(&mut ch)? {
        Reply::QuitRequested { app: a, pid } if a == app && pid > 0 => {
            Ok(json!({"requested":true}))
        }
        _ => Err("rejected"),
    }
}
pub fn dispatch(q: Query) -> Result<Value> {
    match q {
        Query::Hosts => hosts(),
        Query::Live { host } => live_windows(&host),
        Query::Catalog { host } => catalog(&host),
        Query::Icons { host, keys } => icons(&host, keys),
        Query::Windows { host, app } => open(&host, &app, false),
        Query::Close { host, window } => close(&host, &window),
        Query::Quit { host, app } => quit(&host, &app),
        Query::Launch { host, app } => open(&host, &app, true),
    }
}
fn request() -> Result<Value> {
    let mut data = Vec::new();
    io::stdin()
        .lock()
        .take(32_769)
        .read_to_end(&mut data)
        .map_err(|_| "invalid")?;
    if data.len() > 32_768 {
        return Err("invalid");
    }
    let query = serde_json::from_slice(&data).map_err(|_| "invalid")?;
    dispatch(query)
}
pub fn run() {
    match request() {
        Ok(data) => println!("{}", json!({"ok":true,"data":data})),
        Err(code) => println!("{}", json!({"ok":false,"error":code})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use myness::SIMULATOR;
    #[test]
    fn no_simulator_cold_starts_or_self_quit() {
        for id in [SIMULATOR, live::ANDROID] {
            assert_eq!(open("local", id, true), Err("gone"));
        }
        assert_eq!(quit("local", "com.stablyai.orca"), Err("invalid"));
    }
    fn row(pid: i32, id: u32) -> Window {
        Window {
            pid,
            id,
            visible: true,
            app: "org.example.notes".into(),
            ..Default::default()
        }
    }
    #[test]
    fn missing_controller_row_is_not_an_empty_device_list() {
        let empty = |host: &str| live::activity(host.to_owned(), [], &[]);
        let local = myness::local::HOST;
        let cached = Some(vec![empty(local), empty("another")]);
        let chosen = selected_activity("selected", cached, |peer| {
            assert_eq!(peer, "selected");
            Ok(live::activity(peer.into(), ["sample"], &[]))
        })
        .unwrap();
        assert_eq!(chosen.host, "selected");
        assert_eq!(chosen.active.len(), 1);
        assert!(
            selected_activity("selected", Some(vec![empty("selected")]), |_| panic!())
                .unwrap()
                .active
                .is_empty()
        );
        assert!(matches!(
            selected_activity(local, Some(vec![empty("other")]), |_| panic!()),
            Err("denied")
        ));
        assert!(matches!(
            selected_activity(local, None, |_| panic!()),
            Err("offline")
        ));
        assert!(matches!(
            selected_activity("selected", None, |_| Err("offline")),
            Err("offline")
        ));
    }
    #[test]
    fn exact_window_on_exact_mac() {
        let a = row(22, 5);
        let b = row(23, 5);
        let c = row(22, 6);
        let t = token("one", &a);
        assert!(window_ok(&t));
        assert_eq!(
            unique_window(vec![b.clone(), a.clone(), c.clone()], "one", &t),
            Ok(a.clone())
        );
        assert!(unique_window(vec![b, c], "one", &t).is_err());
        assert!(unique_window(vec![a.clone()], "other", &t).is_err());
        assert!(unique_window(vec![a.clone(), a.clone()], "one", &t).is_err());
        assert_ne!(
            t,
            token(
                "one",
                &Window {
                    app: "org.example.other".into(),
                    ..a
                }
            )
        );
    }
    #[test]
    fn cannot_inject_or_pass_a_command() {
        for value in [
            json!({"op":"input"}),
            json!({"op":"launch","host":"","app":"","command":"foo"}),
            json!({"op":"quit_app","app":"org.example.notes"}),
        ] {
            assert!(serde_json::from_value::<Query>(value).is_err())
        }
        for a in ["", "-x", "..", "/a", "a/b", "a\n", "a; &", "file:///tmp/a"] {
            assert!(!bundle(a))
        }
        assert!(host_ok("local"));
        for h in [
            "",
            "localhost",
            "local ",
            "hdead",
            "something.local",
            "h../../",
        ] {
            assert!(!host_ok(h))
        }
        assert!(host_ok(&host_id(&"d".repeat(64))));
    }
    #[test]
    fn exact_device_ignores_placeholder() {
        let stub = Window {
            app: SIMULATOR.into(),
            visible: false,
            ..row(11, 10)
        };
        let one = Window {
            id: 1,
            visible: true,
            ..stub.clone()
        };
        let two = Window {
            id: 2,
            visible: true,
            ..stub.clone()
        };
        let v = choices("mac", SIMULATOR, &[one, two, stub, row(5, 6)]);
        assert_eq!(v["windows"].as_array().unwrap().len(), 2);
        assert_ne!(v["windows"][0]["id"], v["windows"][1]["id"]);
    }
}
