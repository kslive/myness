//! Build self-contained macOS bundles. No credentials, configurations, caches or developer
//! paths are copied from the build machine. Run with cargo run --locked --example package.
use myness::{
    update::{self, Role},
    BUILD,
};
use std::{
    env, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
fn checked(c: &mut Command) -> io::Result<()> {
    if !c.status()?.success() {
        return Err(io::Error::other(format!(
            "{} failed",
            c.get_program().to_string_lossy()
        )));
    }
    Ok(())
}
fn bundle(role: Role, out: &Path, release: &Path) -> io::Result<()> {
    let sub = match role {
        Role::Bridge => "bridge",
        Role::Client => "client",
    };
    let name = role.app().trim_end_matches(".app");
    let file = role.executable();
    let app = out.join(role.app());
    if app.exists() {
        if !fs::symlink_metadata(&app)?.is_dir()
            || !app.starts_with(env::current_dir()?.join("dist"))
        {
            return Err(io::Error::other("unexpected destination"));
        }
        fs::remove_dir_all(&app)?;
    }
    let contents = app.join("Contents");
    let res = contents.join("Resources");
    let mac = contents.join("MacOS");
    fs::create_dir_all(&res)?;
    fs::create_dir_all(&mac)?;
    let accessory = if role == Role::Bridge {
        "true"
    } else {
        "false"
    };
    let permission_names = [
        (
            "NSLocalNetworkUsageDescription",
            if role == Role::Bridge {
                "Share chosen windows and screens with paired devices on the local network."
            } else {
                "Find and connect to Macs running Myness Bridge on the local network."
            },
            if role == Role::Bridge {
                "Чтобы передавать выбранные окна и экраны подключённым устройствам в локальной сети."
            } else {
                "Чтобы находить компьютеры с Myness Bridge и подключаться в локальной сети."
            },
        ),
        (
            "NSScreenCaptureUsageDescription",
            if role == Role::Client {
                "Share your chosen window or desktop with paired devices through the Myness plugin in Orca."
            } else {
                "Show the selected window or screen on a paired Mac."
            },
            if role == Role::Client {
                "Чтобы показывать выбранное окно или экран на подключённых устройствах через плагин Myness в Orca."
            } else {
                "Чтобы показывать выбранное окно или экран на подключённом Маке."
            },
        ),
        (
            "NSAccessibilityUsageDescription",
            "Control your selected app using a paired device.",
            "Чтобы управлять выбранным приложением с подключённого устройства.",
        ),
        (
            "NSAudioCaptureUsageDescription",
            "Share app audio when you turn it on.",
            "Чтобы передавать звук приложения, когда ты его включишь.",
        ),
    ];
    let entries = &permission_names[..if role == Role::Bridge { 4 } else { 3 }];
    for locale in ["en", "ru"] {
        let dir = res.join(format!("{locale}.lproj"));
        fs::create_dir_all(&dir)?;
        let body = entries
            .iter()
            .map(|(key, en, ru)| {
                format!(
                    "\"{key}\" = \"{}\";\n",
                    if locale == "ru" { ru } else { en }
                )
            })
            .collect::<String>();
        fs::write(dir.join("InfoPlist.strings"), body)?;
    }
    let privacy = entries
        .iter()
        .map(|(key, default, _)| format!("<key>{key}</key><string>{default}</string>"))
        .collect::<String>();
    let id = role.identifier();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>{name}</string>
<key>CFBundleDisplayName</key><string>{name}</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleLocalizations</key><array><string>en</string><string>ru</string></array>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleExecutable</key><string>{file}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>{BUILD}</string>
<key>CFBundleVersion</key><string>{BUILD}</string>
<key>CFBundleIconFile</key><string>Myness</string>
<key>LSMinimumSystemVersion</key><string>14.2</string>
<key>LSUIElement</key><{accessory}/>
<key>NSPrincipalClass</key><string>NSApplication</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSBonjourServices</key><array><string>_myness._tcp</string></array>
<key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/></dict>
{privacy}
</dict></plist>"#
    );
    fs::write(contents.join("Info.plist"), plist)?;
    fs::copy("assets/Myness.icns", res.join("Myness.icns"))?;
    fs::copy(
        "third-party/OpenUU-LICENSE.txt",
        res.join("OpenUU-LICENSE.txt"),
    )?;
    if Path::new("third-party/NOTICES.txt").is_file() {
        fs::copy("third-party/NOTICES.txt", res.join("NOTICES.txt"))?;
    }
    if Path::new("LICENSE").is_file() {
        fs::copy("LICENSE", res.join("LICENSE.txt"))?;
    }
    fs::copy(release.join(sub), mac.join(file))?;
    fs::set_permissions(mac.join(file), fs::Permissions::from_mode(0o755))?;
    checked(
        Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(contents.join("Info.plist")),
    )?;
    let identity = env::var("MYNESS_CODESIGN_IDENTITY").unwrap_or_else(|_| "-".into());
    if role == Role::Client {
        let helpers = contents.join("Helpers");
        fs::create_dir_all(&helpers)?;
        for (file, identifier) in [
            ("myness-link", "local.myness.link"),
            ("myness-view", "local.myness.view"),
        ] {
            let path = helpers.join(file);
            fs::copy(release.join(file), &path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
            let mut c = Command::new("/usr/bin/codesign");
            c.args(["--force", "--sign", &identity, "--identifier", identifier]);
            if identity != "-" {
                c.args(["--timestamp", "--options", "runtime"]);
            }
            checked(c.arg(path))?;
        }
    }
    let mut sign = Command::new("/usr/bin/codesign");
    sign.args(["--force", "--sign", &identity]);
    if identity != "-" {
        sign.args(["--timestamp", "--options", "runtime"]);
    }
    checked(sign.arg(&app))?;
    update::verify(&app, role, BUILD)?;
    if update::enabled() {
        update::continuous_identity(&app, &app)?;
    }
    let archive = out.join(role.archive());
    if archive.exists() {
        fs::remove_file(&archive)?
    }
    checked(
        Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--norsrc", "--keepParent"])
            .arg(&app)
            .arg(&archive),
    )?;
    println!("{}  {}", update::digest(&archive)?, role.archive());
    Ok(())
}
// Optional diagnostic app. This bundle never goes in the distribution archives.
fn fixture(out: &Path, release: &Path) -> io::Result<()> {
    let path = out.join("Myness QA Window.app");
    fs::create_dir(&path)?;
    let c = path.join("Contents");
    let mac = c.join("MacOS");
    fs::create_dir_all(&mac)?;
    fs::copy(release.join("examples/scene"), mac.join("Scene"))?;
    fs::set_permissions(mac.join("Scene"), fs::Permissions::from_mode(0o755))?;
    fs::write(
        c.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Myness QA Window</string>
<key>CFBundleIdentifier</key><string>org.myness.examples.scene</string>
<key>CFBundleExecutable</key><string>Scene</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
</dict></plist>"#,
    )?;
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&path),
    )?;
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&path),
    )?;
    println!("Built {}", path.display());
    Ok(())
}
fn main() -> io::Result<()> {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Err(io::Error::other("Build on Apple silicon macOS"));
    }
    if (option_env!("MYNESS_OTA_REPO").is_some() || option_env!("MYNESS_OTA_VERIFIER").is_some())
        && !update::enabled()
    {
        return Err(io::Error::other("Invalid OTA repository or verifier. Set both variables or unset both for local builds."));
    }
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    env::set_current_dir(&project)?;
    let only = env::args().nth(1);
    let roles = match only.as_deref() {
        Some("--fixture-only") => vec![],
        Some("--bridge-only") => vec![Role::Bridge],
        Some("--client-only") => vec![Role::Client],
        None => vec![Role::Bridge, Role::Client],
        _ => {
            return Err(io::Error::other(
                "expected --bridge-only, --client-only or --fixture-only",
            ))
        }
    };
    let home = env::var("HOME").map_err(io::Error::other)?;
    let out = project.join("dist");
    fs::create_dir_all(&out)?;
    if out.canonicalize()? != out {
        return Err(io::Error::other("dist must not be a symlink"));
    }
    let target = project.join("target");
    let flags = format!(
        "--remap-path-prefix={}=/src/myness\u{1f}--remap-path-prefix={home}=/build",
        project.display()
    );
    let mut c = Command::new(env!("CARGO"));
    c.args(["build", "--locked", "--release", "-j", "4"])
        .arg("--target-dir")
        .arg(&target)
        .env("MACOSX_DEPLOYMENT_TARGET", "14.2")
        .env("CARGO_ENCODED_RUSTFLAGS", flags);
    if roles.is_empty() {
        checked(c.args(["--example", "scene"]))?;
        return fixture(&out, &target.join("release"));
    }
    if roles.contains(&Role::Client) {
        c.args([
            "--features",
            "orca",
            "--bin",
            "myness-link",
            "--bin",
            "myness-view",
        ]);
    }
    for role in &roles {
        c.arg("--bin").arg(match role {
            Role::Bridge => "bridge",
            Role::Client => "client",
        });
    }
    checked(&mut c)?;
    for role in roles {
        bundle(role, &out, &target.join("release"))?;
    }
    Ok(())
}
