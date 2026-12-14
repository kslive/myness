use myness::{apple::*, files::Source, wire::*};
// Exercise the real protocol on loopback. A subprocess gets a private HOME
// so neither the user's pairing store nor their inbox is touched.
use super::*;
use std::{
    env, fs,
    net::{Ipv4Addr, TcpListener},
    os::unix::fs::DirBuilderExt,
};

#[test]
fn encrypted_file_session() -> io::Result<()> {
    const CHILD: &str = "MYNESS_TEST_FILE_SESSION";
    if let Some(name) = env::var_os(CHILD) {
        let home = env::temp_dir().join(&name);
        assert!(name.to_string_lossy().starts_with("myness-test-"));
        assert_eq!(home.parent(), Some(env::temp_dir().as_path()));
        assert_eq!(location(), home);
        assert_eq!(fs::read_dir(&home)?.count(), 0);
        return exercise();
    }
    let name = format!("myness-test-{}", hex(&random::<16>()?));
    let home = env::temp_dir().join(&name);
    fs::DirBuilder::new().mode(0o700).create(&home)?;
    let result = std::process::Command::new(env::current_exe()?)
        .args(["--exact", "server::file_session::encrypted_file_session"])
        .env(CHILD, &name)
        .env("HOME", &home)
        .output();
    let ran = home.join("complete").is_file();
    fs::remove_dir_all(&home)?;
    let result = result?;
    assert!(
        ran && result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

fn exercise() -> io::Result<()> {
    let host = Identity::generate()?;
    let controller = Identity::generate()?;
    add(
        &bridge_store(),
        Peer::paired(controller.public.clone(), "Fixture", "mac"),
    )?;
    let key = host.public.clone();
    let hub = Hub::new(host);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let socket = TcpStream::connect(listener.local_addr()?)?;
    let peer = listener.accept()?.0;
    let service = thread::spawn(move || objc2::rc::autoreleasepool(|_| hub.connection(peer)));
    let mut link = secure::client(socket, &controller, &key, &pin_id(&key), |_| false)?;
    let next = |link: &mut secure::Channel| Packet::read(&mut link.read)?.parse::<Reply>();
    assert!(matches!(next(&mut link)?, Reply::Hello { v: PROTOCOL, .. }));
    let name = "Документ 1.txt";
    let path = location().join(name);
    let inbox = files::inbox();
    for (i, len) in [0, BLOCK * 20 + 31].into_iter().enumerate() {
        let body: Vec<u8> = (0..len).map(|p| (p % 251) as u8).collect();
        fs::write(&path, &body)?;
        let file = Source::open(&path)?;
        Packet::json(&Command::Put {
            name: name.to_string(),
            size: file.size,
        })?
        .write(&mut link.write)?;
        assert!(
            matches!(next(&mut link)?,Reply::Begin{name:ref n,size} if n==name && size==len as u64)
        );
        let mut bytes = 0;
        file.send(&mut link.write, |v| bytes = v)?;
        assert_eq!(bytes, len as u64);
        Packet::json(&Command::Done)?.write(&mut link.write)?;
        let expected = if i == 0 {
            name
        } else {
            "Документ 1 2.txt"
        };
        assert!(matches!(next(&mut link)?,Reply::Saved{name:ref n} if n==expected));
        assert!(fs::read(inbox.join(expected))? == body);
    }
    assert_eq!(fs::metadata(inbox.join(name))?.len(), 0);
    // Drop a third upload mid-packet sequence. No partial file may survive.
    Packet::json(&Command::Put {
        name: "unfinished.bin".into(),
        size: 3,
    })?
    .write(&mut link.write)?;
    assert!(matches!(next(&mut link)?, Reply::Begin { .. }));
    Packet(FILE, vec![1, 2]).write(&mut link.write)?;
    link.close.shutdown(Shutdown::Both)?;
    service.join().unwrap()?;
    assert_eq!(fs::read_dir(inbox)?.count(), 2);
    fs::write(location().join("complete"), b"ok")
}
