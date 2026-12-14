//! Opt-in, same-user bridge for the main Mac. No TCP, mDNS or stored pairing.
//! Both ends require the peer executable to belong to the same Myness bundle.
//! The helper only exists for the lifetime of an Orca request or stream.
use crate::{
    connection::Connection,
    host, invalid,
    peers::{secure_dir, store},
};
use std::{
    collections::HashMap,
    env,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    mem,
    net::Shutdown,
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, OpenOptionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering::*},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
pub const HOST: &str = "local";
pub fn closable(app: &str) -> bool {
    crate::may_quit(app) && app != "com.stablyai.orca"
}
fn address() -> PathBuf {
    store().join("orca.sock")
}

fn sibling(relative: &str) -> io::Result<PathBuf> {
    let current = env::current_exe()?.canonicalize()?;
    let contents = current
        .parent()
        .and_then(Path::parent)
        .filter(|p| p.ends_with("Contents"))
        .ok_or_else(|| invalid("Invalid bundle"))?;
    let target = contents.join(relative);
    if target.canonicalize()? != target || !target.is_file() {
        return Err(invalid("Missing Myness component"));
    }
    Ok(target)
}
fn verify_peer(stream: &UnixStream, expected: &Path) -> io::Result<()> {
    let fd = stream.as_raw_fd();
    let (mut uid, mut gid, mut pid) = (0, 0, 0_i32);
    let mut size = mem::size_of_val(&pid) as libc::socklen_t;
    let mut bytes = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let count = unsafe {
        if libc::getpeereid(fd, &mut uid, &mut gid) != 0
            || uid != libc::geteuid()
            || libc::getsockopt(
                fd,
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&mut pid as *mut i32).cast(),
                &mut size,
            ) != 0
            || size as usize != mem::size_of_val(&pid)
            || pid <= 0
        {
            return Err(invalid("Invalid local session"));
        }
        libc::proc_pidpath(pid, bytes.as_mut_ptr().cast(), bytes.len() as u32)
    };
    if count <= 0
        || bytes
            .get(..count as usize)
            .map(|p| Path::new(OsStr::from_bytes(p)))
            != Some(expected)
    {
        return Err(invalid("Unrecognized local endpoint"));
    }
    Ok(())
}
pub fn available() -> bool {
    fs::symlink_metadata(address()).is_ok_and(|s| s.file_type().is_socket())
        && sibling("MacOS/Myness").is_ok_and(|app| {
            UnixStream::connect(address()).is_ok_and(|s| verify_peer(&s, &app).is_ok())
        })
}
fn request(mode: u8) -> io::Result<UnixStream> {
    let mut s = UnixStream::connect(address())?;
    verify_peer(&s, &sibling("MacOS/Myness")?)?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.write_all(&[mode])?;
    Ok(s)
}
pub fn connect() -> io::Result<Connection> {
    Connection::same_mac(request(b'W')?)
}
pub fn activity() -> io::Result<Vec<crate::live::Activity>> {
    let mut s = request(b'L')?;
    let data: Vec<_> = crate::wire::Packet::read(&mut s)?.parse()?;
    Ok(data)
}
fn serve(
    mut stream: UnixStream,
    state: &State,
    feed: fn() -> Vec<crate::live::Activity>,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    let mut mode = [0];
    stream.read_exact(&mut mode)?;
    if state.closed.load(Acquire) {
        return Ok(());
    }
    match mode[0] {
        b'W' => host::process(
            Connection::same_mac(stream)?,
            host::Origin::Local(&state.closed),
        ),
        b'L' => {
            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
            let rows = feed();
            if state.closed.load(Acquire) {
                return Ok(());
            }
            crate::wire::Packet::json(&rows)?.write(&mut stream)
        }
        _ => Err(invalid("Invalid local request")),
    }
}

#[derive(Default)]
struct State {
    clients: Mutex<HashMap<u64, UnixStream>>,
    closed: AtomicBool,
}
pub struct Sharing {
    state: Arc<State>,
    _lock: File,
}
impl Sharing {
    pub fn start(feed: fn() -> Vec<crate::live::Activity>) -> io::Result<Self> {
        let helper = sibling("Helpers/myness-link")?;
        secure_dir(&store())?;
        let path = address();
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(store().join("orca.lock"))?;
        lock.try_lock()
            .map_err(|_| invalid("Already shared by Myness"))?;
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if !meta.file_type().is_socket() {
                return Err(invalid("Invalid local session path"));
            }
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        let state = Arc::new(State::default());
        let pool = state.clone();
        thread::Builder::new()
            .name("myness-local".into())
            .spawn(move || {
                for (ticket, incoming) in listener.incoming().enumerate() {
                    if pool.closed.load(Acquire) {
                        break;
                    }
                    let Ok(stream) = incoming else { break };
                    if verify_peer(&stream, &helper).is_err() {
                        continue;
                    }
                    let ticket = ticket as u64;
                    let Ok(cancel) = stream.try_clone() else {
                        continue;
                    };
                    {
                        let mut clients = pool.clients.lock().unwrap();
                        if pool.closed.load(Acquire) {
                            break;
                        }
                        if clients.len() >= 12 {
                            continue;
                        }
                        clients.insert(ticket, cancel);
                    }
                    let active = pool.clone();
                    thread::spawn(move || {
                        let _ = objc2::rc::autoreleasepool(|_| serve(stream, &active, feed));
                        active.clients.lock().unwrap().remove(&ticket);
                    });
                }
            })?;
        Ok(Self { state, _lock: lock })
    }
}
impl Drop for Sharing {
    fn drop(&mut self) {
        self.state.closed.store(true, Release);
        for stream in self.state.clients.lock().unwrap().values() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        // Wake a blocked accept, even when there were no sessions.
        let _ = UnixStream::connect(address());
        let _ = fs::remove_file(address());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_recursive_quit() {
        assert!(!closable("com.stablyai.orca"));
        assert!(!closable("local.myness.app"));
        assert!(!closable("com.apple.finder"));
        assert!(closable("org.example.draw"));
    }
    #[test]
    fn arbitrary_client_is_rejected() {
        let (s, _) = UnixStream::pair().unwrap();
        assert!(verify_peer(&s, Path::new("/missing/Helpers/myness-link")).is_err());
    }

    /// Real macOS peer PID checks, short-lived server and per-process HOME.
    /// No screen frames, app catalog or real input.
    #[test]
    fn private_session() -> io::Result<()> {
        use crate::{
            peers::{hex, random},
            wire::Packet,
            Reply,
        };
        use std::{
            io::Read,
            os::unix::fs::DirBuilderExt,
            process::Command,
            time::{Duration, Instant},
        };
        let test = "local::tests::private_session";
        let key = "MYNESS_TEST_ENDPOINT";
        let child = |image: &Path, role: &str| {
            let mut p = Command::new(image);
            p.args(["--exact", test, "--nocapture"]).env(key, role);
            p
        };
        match env::var(key).as_deref() {
            Ok("link") => {
                assert!(available());
                assert!(activity()?.is_empty());
                let mut valid = connect()?;
                let msg: Reply = Packet::read(&mut valid.read)?.parse()?;
                assert!(matches!(msg, Reply::Hello { .. }));
                fs::write(store().join("connected"), b"1")?;
                valid.close.set_read_timeout(Some(Duration::from_secs(5)))?;
                let result = valid.read.read(&mut [0u8; 1]);
                assert!(
                    matches!(result, Ok(0))
                        || result.is_err_and(|e| e.kind() == io::ErrorKind::ConnectionReset)
                );
                assert!(!available());
                assert!(connect().is_err());
            }
            Ok("app") => {
                let home = crate::apple::location();
                assert!(
                    home.starts_with("/private/tmp")
                        && home
                            .file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with("myness-test-")
                );
                let share = Sharing::start(Vec::new)?;
                assert!(Sharing::start(Vec::new).is_err());
                // Not even the owner's executable is the panel helper.
                let mut bad = UnixStream::connect(address())?;
                bad.set_read_timeout(Some(Duration::from_secs(2)))?;
                assert!(matches!(bad.read(&mut [0u8; 1]), Ok(0)));
                let mut link = child(&sibling("Helpers/myness-link")?, "link").spawn()?;
                let start = Instant::now();
                while !store().join("connected").exists() {
                    if let Some(status) = link.try_wait()? {
                        panic!("Helper stopped early: {status}")
                    };
                    assert!(start.elapsed() < Duration::from_secs(6));
                    thread::sleep(Duration::from_millis(12));
                }
                drop(share);
                assert!(link.wait()?.success());
                assert!(!address().exists());
                drop(Sharing::start(Vec::new)?);
            }
            _ => {
                let home =
                    Path::new("/private/tmp").join(format!("myness-test-{}", hex(&random::<6>()?)));
                fs::DirBuilder::new().mode(0o700).create(&home)?;
                let dir = home.join("Myness.app/Contents");
                let image = dir.join("MacOS/Myness");
                for name in [&image, &dir.join("Helpers/myness-link")] {
                    fs::create_dir_all(name.parent().unwrap())?;
                    fs::copy(env::current_exe()?, name)?;
                }
                let done = child(&image, "app").env("HOME", &home).status();
                fs::remove_dir_all(&home)?;
                assert!(done?.success());
            }
        }
        Ok(())
    }
}
