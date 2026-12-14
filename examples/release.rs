//! Offline release tool. Never publishes or contacts a remote host.
//! The private Ed25519 seed belongs outside this tree, on the release machine.
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use myness::{
    invalid,
    peers::{atomic, hex, random},
    update::{self, Envelope, Release, Role},
    BUILD, PROTOCOL,
};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use zeroize::Zeroizing;

const ROLES: [Role; 2] = [Role::Client, Role::Bridge];
fn seed() -> io::Result<Zeroizing<[u8; 32]>> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut()).map_err(|_| invalid("Entropy unavailable"))?;
    Ok(bytes)
}
fn key_path(path: &Path) -> io::Result<PathBuf> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    if !path.is_absolute() {
        return Err(invalid("Use an absolute key path"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Invalid key path"))?
        .canonicalize()?;
    let info = fs::metadata(&parent)?;
    if parent.starts_with(&project)
        || info.uid() != unsafe { libc::geteuid() }
        || info.mode() & 0o077 != 0
    {
        return Err(invalid(
            "Use a private directory (mode 0700) outside the project",
        ));
    }
    Ok(parent.join(
        path.file_name()
            .ok_or_else(|| invalid("Missing file name"))?,
    ))
}
fn generate(path: &Path) -> io::Result<()> {
    let bytes = seed()?;
    let path = key_path(path)?;
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes.as_ref())?;
    f.sync_all()?;
    let key = SigningKey::from_bytes(&bytes);
    println!(
        "MYNESS_OTA_VERIFIER={}",
        STANDARD.encode(key.verifying_key().as_bytes())
    );
    Ok(())
}
fn load(path: &Path) -> io::Result<SigningKey> {
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(key_path(path)?)?;
    let st = f.metadata()?;
    if !st.is_file()
        || st.nlink() != 1
        || st.uid() != unsafe { libc::geteuid() }
        || st.mode() & 0o077 != 0
        || st.len() != 32
    {
        return Err(invalid("Expected a private 32-byte key (mode 0600)"));
    }
    let mut data = Zeroizing::new([0u8; 32]);
    f.read_exact(data.as_mut())?;
    Ok(SigningKey::from_bytes(&data))
}
fn document(key: &SigningKey, role: Role, path: &Path) -> io::Result<Vec<u8>> {
    let m = Release {
        version: BUILD.into(),
        role,
        protocol: PROTOCOL,
        size: fs::symlink_metadata(path)?.len(),
        sha256: update::digest(path)?,
    };
    let payload = serde_json::to_vec(&m)?;
    Ok(serde_json::to_vec_pretty(&Envelope {
        payload: STANDARD.encode(&payload),
        signature: STANDARD.encode(key.sign(&payload).to_bytes()),
    })?)
}
struct Extraction(PathBuf);
impl Drop for Extraction {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn validate(
    doc: &[u8],
    key: &VerifyingKey,
    role: Role,
    archive: &Path,
    production: bool,
) -> io::Result<()> {
    let release = update::parse(doc, role, key)?;
    if release.version != BUILD || !update::matches(&release, archive)? {
        return Err(invalid("Archive or version mismatch"));
    }
    let stage = env::temp_dir().join(format!("myness-release-{}", hex(&random::<12>()?)));
    fs::create_dir(&stage)?;
    let stage = Extraction(stage);
    let status = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(archive)
        .arg(&stage.0)
        .status()?;
    if !status.success() {
        return Err(invalid("Invalid archive"));
    }
    let app = stage.0.join(role.app());
    update::verify(&app, role, BUILD)?;
    if production {
        // Verify the exact bytes that will be shipped. The same Apple signing
        // identity and updater settings must be present in both bundles.
        let reference = archive
            .parent()
            .ok_or_else(|| invalid("Invalid path"))?
            .join(role.app());
        update::verify(&reference, role, BUILD)?;
        update::continuous_identity(&reference, &app)?;
        let executable = app.join("Contents/MacOS").join(role.executable());
        let local = reference.join("Contents/MacOS").join(role.executable());
        if update::digest(&local)? != update::digest(&executable)? {
            return Err(invalid("Archive is out of sync with bundle"));
        }
        let result = Command::new(executable).arg("--release-config").output()?;
        if !result.status.success()
            || String::from_utf8_lossy(&result.stdout).trim()
                != update::release_config().ok_or_else(|| invalid("No channel"))?
        {
            return Err(invalid("Rebuild both bundles with the same update channel"));
        }
    }
    println!(
        "Verified {} {} ({} bytes)",
        role.app(),
        release.version,
        release.size
    );
    Ok(())
}
fn main() -> io::Result<()> {
    unsafe {
        libc::umask(0o077);
    }
    let args: Vec<_> = env::args_os().skip(1).collect();
    let mode = args.first().and_then(|v| v.to_str()).unwrap_or_default();
    if mode == "keygen" && args.len() == 2 {
        return generate(Path::new(&args[1]));
    }
    if !matches!(
        (mode, args.len()),
        ("sign", 2) | ("verify", 1) | ("self-test", 1)
    ) {
        return Err(invalid(
            "Usage: release keygen /path/key | sign /path/key | verify | self-test",
        ));
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .canonicalize()?
        .join("dist");
    if dir.canonicalize()? != dir {
        return Err(invalid("dist must not be a symlink"));
    }
    let test = mode == "self-test";
    let key = match mode {
        "sign" => Some(load(Path::new(&args[1]))?),
        "self-test" => Some(SigningKey::from_bytes(&*seed()?)),
        _ => None,
    };
    let verifier = if test {
        key.as_ref().unwrap().verifying_key()
    } else {
        update::release_verifier()
            .ok_or_else(|| invalid("Configure both update variables before building"))?
    };
    if key.as_ref().is_some_and(|k| k.verifying_key() != verifier) {
        return Err(invalid("The signing key does not match the update channel"));
    }
    let mut results = Vec::new();
    for role in ROLES {
        let zip = dir.join(role.archive());
        let meta = dir.join(role.metadata());
        let doc = if let Some(key) = &key {
            document(key, role, &zip)?
        } else {
            fs::read(&meta)?
        };
        validate(&doc, &verifier, role, &zip, !test)?;
        if test {
            let other = if role == Role::Bridge {
                Role::Client
            } else {
                Role::Bridge
            };
            assert!(update::parse(&doc, other, &verifier).is_err());
            let mut corrupt: Envelope = serde_json::from_slice(&doc)?;
            corrupt.payload = STANDARD.encode(b"modified");
            assert!(update::parse(&serde_json::to_vec(&corrupt)?, role, &verifier).is_err());
            assert!(
                update::continuous_identity(&dir.join(role.app()), &dir.join(other.app())).is_err()
            );
        }
        results.push((meta, doc));
    }
    if mode == "sign" {
        for (path, doc) in results {
            atomic(&path, &doc)?;
        }
    }
    if test {
        println!("Ephemeral self-test only. No signing key or manifest was saved.")
    }
    Ok(())
}
