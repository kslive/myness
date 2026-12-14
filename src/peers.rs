//! Per-user state only. Nothing here is copied into either application.
use crate::{apple::location, invalid};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
};
use zeroize::Zeroizing;
static ACCESS: Mutex<()> = Mutex::new(());
pub fn store() -> PathBuf {
    location().join("Library/Application Support/Myness")
}
pub fn bridge_store() -> PathBuf {
    location().join("Library/Application Support/Myness Bridge")
}
pub fn secure_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let st = fs::symlink_metadata(dir)?;
    if !st.is_dir() || st.uid() != unsafe { libc::geteuid() } {
        return Err(invalid("Служебная папка недоступна"));
    }
    if st.mode() & 0o077 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?
    }
    Ok(())
}
pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0; N];
    getrandom::fill(&mut b).map_err(|_| invalid("Нет системной энтропии"))?;
    Ok(b)
}
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}
pub fn pin_id(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes())[..10])
}
pub fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.as_bytes().iter().all(|b| b.is_ascii_hexdigit())
}
pub fn atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| invalid("Неверный путь"))?;
    secure_dir(dir)?;
    let tmp = dir.join(format!(".new-{}", hex(&random::<10>()?)));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let res = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(tmp);
    }
    res
}
pub struct Identity {
    pub(crate) private: Zeroizing<[u8; 32]>,
    pub public: String,
}
impl Identity {
    pub fn generate() -> io::Result<Self> {
        let pair = crate::secure::builder()?
            .generate_keypair()
            .map_err(|_| invalid("Не удалось создать ключ"))?;
        let mut private = Zeroizing::new([0u8; 32]);
        private.copy_from_slice(&pair.private);
        Ok(Self {
            private,
            public: hex(&pair.public),
        })
    }
    pub fn load(dir: &Path) -> io::Result<Self> {
        let _lock = ACCESS.lock().unwrap();
        secure_dir(dir)?;
        let file = dir.join("identity.key");
        if !file.try_exists()? {
            let this = Self::generate()?;
            let mut raw = Zeroizing::new(Vec::new());
            raw.extend_from_slice(this.private.as_ref());
            raw.extend_from_slice(this.public.as_bytes());
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&file)?;
            output.write_all(&raw)?;
            output.sync_all()?;
            return Ok(this);
        }
        let info = fs::symlink_metadata(&file)?;
        if !info.is_file()
            || info.uid() != unsafe { libc::geteuid() }
            || info.mode() & 0o077 != 0
            || info.len() != 96
        {
            return Err(invalid("Проверь доступ к ключу устройства"));
        }
        let raw = Zeroizing::new(fs::read(file)?);
        if raw.len() != 96 {
            return Err(invalid("Неверный ключ"));
        }
        let public = String::from_utf8_lossy(&raw[32..]).into_owned();
        if !valid_key(&public) {
            return Err(invalid("Неверный ключ"));
        }
        let mut private = Zeroizing::new([0u8; 32]);
        private.copy_from_slice(&raw[..32]);
        Ok(Self { public, private })
    }
}
#[derive(Default, Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Peer {
    pub id: String,
    pub label: String,
    pub key: String,
    pub kind: String,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}
impl Peer {
    pub fn paired(key: String, title: &str, kind: &str) -> Self {
        Self {
            id: pin_id(&key),
            label: clean_name(title),
            key,
            kind: kind.to_string(),
            ..Self::default()
        }
    }
}
pub fn clean_name(title: &str) -> String {
    title
        .trim()
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(36)
        .collect()
}
pub fn load_peers(dir: &Path) -> io::Result<Vec<Peer>> {
    match fs::read(dir.join("machines.json")) {
        Ok(b) => Ok(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}
pub fn edit(dir: &Path, f: impl FnOnce(&mut Vec<Peer>)) -> io::Result<()> {
    let _lock = ACCESS.lock().unwrap();
    let mut peers = load_peers(dir)?;
    f(&mut peers);
    atomic(
        &dir.join("machines.json"),
        &serde_json::to_vec_pretty(&peers)?,
    )
}
pub fn add(dir: &Path, peer: Peer) -> io::Result<()> {
    if !valid_key(&peer.key) {
        return Err(invalid("Ошибка ключа"));
    }
    edit(dir, |peers| {
        if !peers.iter().any(|p| p.key == peer.key) {
            peers.push(peer)
        }
    })
}
pub fn forget(dir: &Path, key: &str) -> io::Result<()> {
    edit(dir, |peers| peers.retain(|p| p.key != key))
}
pub fn has(dir: &Path, key: &str) -> bool {
    valid_key(key) && load_peers(dir).is_ok_and(|peers| peers.iter().any(|p| p.key == key))
}
pub fn model() -> &'static str {
    let mut buf = [0u8; 128];
    let mut len = buf.len();
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.model".as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return "mac";
    }
    let hw = String::from_utf8_lossy(&buf);
    if hw.starts_with("MacBook") {
        return "book";
    }
    if hw.starts_with("Macmini") {
        return "mini";
    }
    if hw.starts_with("iMac") {
        return "imac";
    }
    if hw.starts_with("MacStudio") {
        return "studio";
    }
    // Modern Apple Silicon models use opaque identifiers. Detect a built-in battery via IOKit.
    let output = std::process::Command::new("/usr/bin/pmset")
        .arg("-g")
        .arg("batt")
        .output();
    if output.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("InternalBattery")) {
        "book"
    } else {
        "mac"
    }
}
pub fn label(kind: &str, id: &str) -> String {
    let m = match kind {
        "book" => "MacBook",
        "mini" => "Mac mini",
        "imac" => "iMac",
        "studio" => "Mac Studio",
        _ => "Mac",
    };
    let suffix: String = id.chars().take(4).collect();
    format!("{m} · {}", suffix.to_ascii_uppercase())
}
