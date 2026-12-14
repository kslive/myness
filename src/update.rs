//! Signed, host-independent updates for both applications. Unconfigured builds do no HTTP.
//! A release is downloaded in the background. Swap only after quit and after re-verification.
use crate::{invalid, peers::*, BUILD, PROTOCOL};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering::*},
    time::{Duration, Instant},
};
const MAX_ARCHIVE: u64 = 192 * 1024 * 1024;
static CHECKING: AtomicBool = AtomicBool::new(false);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Client,
    Bridge,
}
impl Role {
    pub fn file(self) -> &'static str {
        match self {
            Self::Client => "Myness",
            Self::Bridge => "Myness-Bridge",
        }
    }
    pub fn executable(self) -> &'static str {
        match self {
            Self::Client => "Myness",
            Self::Bridge => "MynessBridge",
        }
    }
    pub fn app(self) -> &'static str {
        match self {
            Self::Client => "Myness.app",
            Self::Bridge => "Myness Bridge.app",
        }
    }
    pub fn identifier(self) -> &'static str {
        match self {
            Self::Client => "local.myness.app",
            Self::Bridge => "local.myness.bridge",
        }
    }
    fn root(self) -> PathBuf {
        match self {
            Self::Client => store(),
            Self::Bridge => bridge_store(),
        }
        .join("Updates")
    }
    pub fn archive(self) -> String {
        format!("{}-mac-arm64.zip", self.file())
    }
    pub fn metadata(self) -> String {
        format!("{}-mac-arm64.json", self.file())
    }
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: String,
    pub role: Role,
    pub sha256: String,
    pub size: u64,
    pub protocol: u16,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub payload: String,
    pub signature: String,
}
struct Config {
    repo: String,
    verifier: VerifyingKey,
}
fn config() -> Option<Config> {
    let repo = option_env!("MYNESS_OTA_REPO")?.trim().to_owned();
    if repo.split('/').count() != 2
        || repo.split('/').any(|s| {
            s.is_empty()
                || s.starts_with('.')
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        })
    {
        return None;
    }
    let bytes: [u8; 32] = STANDARD
        .decode(option_env!("MYNESS_OTA_VERIFIER")?.trim())
        .ok()?
        .try_into()
        .ok()?;
    let verifier = VerifyingKey::from_bytes(&bytes).ok()?;
    if verifier.is_weak() {
        return None;
    }
    Some(Config { repo, verifier })
}
pub fn release_verifier() -> Option<VerifyingKey> {
    config().map(|cfg| cfg.verifier)
}
/// Fingerprint of the public update configuration embedded in the binary.
pub fn release_config() -> Option<String> {
    let cfg = config()?;
    let mut sha = Sha256::new();
    sha.update(cfg.repo.as_bytes());
    sha.update(cfg.verifier.as_bytes());
    Some(hex(&sha.finalize()))
}
pub fn enabled() -> bool {
    config().is_some()
}
pub fn parse(doc: &[u8], role: Role, key: &VerifyingKey) -> io::Result<Release> {
    if key.is_weak() {
        return Err(invalid("Ошибка открытого ключа"));
    }
    if doc.len() > 8192 {
        return Err(invalid("Слишком большой манифест"));
    }
    let e: Envelope = serde_json::from_slice(doc)?;
    let payload = STANDARD
        .decode(&e.payload)
        .map_err(|_| invalid("Неверные данные релиза"))?;
    let raw = STANDARD
        .decode(e.signature)
        .map_err(|_| invalid("Нет подписи"))?;
    let sig = Signature::from_slice(&raw).map_err(|_| invalid("Ошибка подписи"))?;
    key.verify_strict(&payload, &sig)
        .map_err(|_| invalid("Релиз не подписан доверенным ключом"))?;
    let m: Release = serde_json::from_slice(&payload)?;
    let v = Version::parse(&m.version).map_err(|_| invalid("Неверная версия"))?;
    if !v.pre.is_empty()
        || !v.build.is_empty()
        || m.role != role
        || m.protocol != PROTOCOL
        || !valid_key(&m.sha256)
        || m.size == 0
        || m.size > MAX_ARCHIVE
    {
        return Err(invalid("Этот релиз несовместим"));
    }
    Ok(m)
}
fn newer(m: &Release) -> bool {
    Version::parse(&m.version).is_ok_and(|v| v > Version::parse(BUILD).expect("crate version"))
}
pub fn digest(p: &Path) -> io::Result<String> {
    let mut f = fs::File::open(p)?;
    let mut sha = Sha256::new();
    let mut b = [0; 65536];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        sha.update(&b[..n]);
    }
    Ok(hex(&sha.finalize()))
}
pub fn matches(m: &Release, p: &Path) -> io::Result<bool> {
    let info = fs::symlink_metadata(p)?;
    Ok(info.is_file() && info.len() == m.size && digest(p)? == m.sha256)
}
fn fetch(url: &str, dest: &Path, max: u64) -> io::Result<()> {
    let ok = Command::new("/usr/bin/curl")
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--location",
            "--max-redirs",
            "4",
            "--connect-timeout",
            "8",
            "--max-time",
            "180",
            "--max-filesize",
            &max.to_string(),
            "--output",
        ])
        .arg(dest)
        .arg("--")
        .arg(url)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !ok.success() || fs::metadata(dest)?.len() > max {
        return Err(invalid("Не удалось загрузить обновление"));
    }
    Ok(())
}
pub fn pending(role: Role) -> Option<String> {
    let cfg = config()?;
    let dir = role.root();
    let m = parse(
        &fs::read(dir.join("pending.json")).ok()?,
        role,
        &cfg.verifier,
    )
    .ok()?;
    (newer(&m) && dir.join("pending.zip").is_file()).then_some(m.version)
}
pub fn check(role: Role, manual: bool) -> io::Result<Option<String>> {
    let cfg = config().ok_or_else(|| invalid("Для этой сборки нет канала обновлений"))?;
    let dir = role.root();
    secure_dir(&dir)?;
    if !manual
        && fs::metadata(dir.join("checked"))
            .ok()
            .and_then(|f| f.modified().ok())
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|s| s < Duration::from_secs(6 * 3600))
    {
        return Ok(pending(role));
    }
    if CHECKING.swap(true, AcqRel) {
        return Err(invalid("Проверка уже идёт"));
    }
    struct Unlock;
    impl Drop for Unlock {
        fn drop(&mut self) {
            CHECKING.store(false, Release)
        }
    }
    let _guard = Unlock;
    let base = format!("https://github.com/{}/releases", cfg.repo);
    let doc = dir.join("release.tmp");
    let zip = dir.join("download.tmp");
    fetch(
        &format!("{base}/latest/download/{}", role.metadata()),
        &doc,
        8192,
    )?;
    let bytes = fs::read(&doc)?;
    let m = parse(&bytes, role, &cfg.verifier)?;
    if !newer(&m) {
        atomic(&dir.join("checked"), b"1")?;
        return Ok(None);
    }
    if pending(role).is_some_and(|v| v == m.version) && matches(&m, &dir.join("pending.zip"))? {
        return Ok(Some(m.version));
    }
    fetch(
        &format!("{base}/download/v{}/{}", m.version, role.archive()),
        &zip,
        m.size,
    )?;
    if !matches(&m, &zip)? {
        let _ = fs::remove_file(zip);
        return Err(invalid("Контрольная сумма не совпала"));
    }
    fs::rename(zip, dir.join("pending.zip"))?;
    atomic(&dir.join("pending.json"), &bytes)?;
    atomic(&dir.join("checked"), b"1")?;
    Ok(Some(m.version))
}
fn plist(root: &Path, key: &str) -> io::Result<String> {
    let out = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(root.join("Contents/Info.plist"))
        .output()?;
    if !out.status.success() {
        return Err(invalid("Повреждён пакет"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
pub fn verify(folder: &Path, role: Role, ver: &str) -> io::Result<()> {
    if !fs::symlink_metadata(folder)?.is_dir()
        || plist(folder, "CFBundleIdentifier")? != role.identifier()
        || plist(folder, "CFBundleShortVersionString")? != ver
        || plist(folder, "CFBundleExecutable")? != role.executable()
    {
        return Err(invalid("Другое приложение или версия"));
    }
    let app = folder.join("Contents/MacOS").join(role.executable());
    if !fs::symlink_metadata(&app)?.is_file()
        || !app.canonicalize()?.starts_with(folder.canonicalize()?)
    {
        return Err(invalid("Неверный исполняемый файл"));
    }
    let status = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--deep"])
        .arg(folder)
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(invalid("Подпись пакета повреждена"));
    }
    Ok(())
}
/// Check the installed app's *existing* macOS designated requirement against
/// the proposed build. Valid signatures on two unrelated apps are not enough.
/// In particular, ad-hoc builds have hash-based identity and cannot carry TCC
/// grants across changes to the executable. Never auto-install across that boundary.
pub fn continuous_identity(installed: &Path, candidate: &Path) -> io::Result<()> {
    let command = Command::new("/usr/bin/codesign")
        .args(["--display", "-r-"])
        .arg(installed)
        .output()?;
    if !command.status.success() {
        return Err(invalid("Подпись пакета повреждена"));
    }
    // codesign -r- emits the requirement to stdout. Only diagnostics go to stderr.
    let text = String::from_utf8_lossy(&command.stdout);
    let req = text
        .lines()
        .find_map(|s| s.strip_prefix("designated => "))
        .filter(|s| {
            s.contains("anchor apple generic")
                && s.contains("identifier ")
                && s.contains("certificate ")
                && s.contains("1.2.840.113635.100.6.1.13")
                && s.contains("subject.OU")
                && s.len() < 8192
        })
        .ok_or_else(|| invalid("Для автообновлений нужна постоянная подпись разработчика"))?;
    let status = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--deep"])
        .arg(format!("-R={req}"))
        .arg(candidate)
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(invalid(
            "Подпись разработчика изменилась. Установка отменена.",
        ));
    }
    Ok(())
}
fn swap(x: &Path, y: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(x.as_os_str().as_bytes())?;
    let b = CString::new(y.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
fn extract(zip: &Path, to: &Path, role: Role, ver: &str) -> io::Result<PathBuf> {
    let status = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(zip)
        .arg(to)
        .status()?;
    if !status.success() {
        return Err(invalid("Архив повреждён"));
    }
    let staged = to.join(role.app());
    verify(&staged, role, ver)?;
    Ok(staged)
}
pub(crate) fn installed(role: Role) -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let app = exe
        .ancestors()
        .nth(3)
        .ok_or_else(|| invalid("Приложение не установлено"))?;
    if app.file_name() != Some(role.app().as_ref())
        || exe != app.join("Contents/MacOS").join(role.executable())
    {
        return Err(invalid("Неизвестный путь"));
    }
    Ok(app.to_owned())
}
pub fn ready(role: Role) {
    if enabled() {
        let _ = atomic(&role.root().join("ready"), BUILD.as_bytes());
    }
}
pub fn on_quit(role: Role, reopen: bool) {
    if pending(role).is_some() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe)
                .args([
                    "--finish-update",
                    &std::process::id().to_string(),
                    if reopen { "1" } else { "0" },
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
}
/// Only self-update this same installed application. No paths or shell text in the manifest.
pub fn install(role: Role, pid: i32, reopen: bool) -> io::Result<()> {
    let cfg = config().ok_or_else(|| invalid("Канал отключён"))?;
    let dst = installed(role)?;
    verify(&dst, role, BUILD)?;
    let dir = role.root();
    let zip = dir.join("pending.zip");
    let m = parse(&fs::read(dir.join("pending.json"))?, role, &cfg.verifier)?;
    if !newer(&m) || !matches(&m, &zip)? || pid <= 1 {
        return Err(invalid("Релиз отклонён"));
    }
    for _ in 0..250 {
        if unsafe { libc::kill(pid, 0) } != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if unsafe { libc::kill(pid, 0) } == 0 {
        return Err(invalid("Приложение ещё открыто"));
    }
    let stage = dst
        .parent()
        .ok_or_else(|| invalid("Путь"))?
        .join(format!(".myness-{}", hex(&random::<10>()?)));
    secure_dir(&stage)?;
    let result = (|| {
        let next = extract(&zip, &stage, role, &m.version)?;
        continuous_identity(&dst, &next)?;
        if dst.join("Contents/Helpers/myness-view").exists()
            && !next.join("Contents/Helpers/myness-view").exists()
        {
            return Err(invalid(
                "Установлен отдельный модуль совместимости. Обнови комплект целиком.",
            ));
        }
        let _ = fs::remove_file(dir.join("ready"));
        swap(&dst, &next)?;
        let reopen_app = || {
            Command::new("/usr/bin/open")
                .args(["-g", "-a"])
                .arg(&dst)
                .status()
                .is_ok_and(|s| s.success())
        };
        let installed = verify(&dst, role, &m.version).is_ok();
        let healthy = if installed && reopen {
            if reopen_app() {
                let t = Instant::now();
                while t.elapsed() < Duration::from_secs(22)
                    && fs::read_to_string(dir.join("ready")).ok().as_ref() != Some(&m.version)
                {
                    std::thread::sleep(Duration::from_millis(200));
                }
                fs::read_to_string(dir.join("ready")).ok().as_ref() == Some(&m.version)
            } else {
                false
            }
        } else {
            installed
        };
        if !healthy {
            swap(&dst, &next)?;
            let _ = fs::remove_file(dir.join("pending.json"));
            if reopen {
                reopen_app();
            }
            return Err(invalid("Возвращена предыдущая версия"));
        }
        let _ = fs::remove_file(dir.join("pending.json"));
        let _ = fs::remove_file(&zip);
        let backup = dir.join(format!("previous-{}.backup", role.file()));
        if backup.exists() {
            let _ = fs::remove_dir_all(&backup);
        }
        fs::rename(next, backup)?;
        Ok(())
    })();
    if result.is_ok() || !stage.join(role.app()).exists() || verify(&dst, role, BUILD).is_ok() {
        let _ = fs::remove_dir_all(stage);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    #[test]
    fn authentication_and_role() {
        let key = SigningKey::from_bytes(&random().unwrap());
        let mut m = Release {
            version: "99.1.1".into(),
            role: Role::Client,
            size: 1024,
            sha256: hex(&[1; 32]),
            protocol: PROTOCOL,
        };
        let data = serde_json::to_vec(&m).unwrap();
        let mut doc = Envelope {
            payload: STANDARD.encode(&data),
            signature: STANDARD.encode(key.sign(&data).to_bytes()),
        };
        let b = serde_json::to_vec(&doc).unwrap();
        assert!(newer(
            &parse(&b, Role::Client, &key.verifying_key()).unwrap()
        ));
        assert!(parse(&b, Role::Bridge, &key.verifying_key()).is_err());
        doc.payload = STANDARD.encode("bogus");
        assert!(parse(
            &serde_json::to_vec(&doc).unwrap(),
            Role::Client,
            &key.verifying_key()
        )
        .is_err());
        m.version = "0.0.1".into();
        assert!(!newer(&m));
    }
    #[test]
    fn swap_and_rollback() {
        let dir = std::env::temp_dir().join(hex(&random::<16>().unwrap()));
        secure_dir(&dir).unwrap();
        let a = dir.join("app");
        let b = dir.join("stage");
        fs::write(&a, b"old").unwrap();
        fs::write(&b, b"new").unwrap();
        swap(&a, &b).unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"new");
        swap(&a, &b).unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"old");
        fs::remove_dir_all(dir).unwrap();
    }
}
