use myness::host::{catalog, probe};
mod interface;
mod server;
use myness::{peers::*, update::Role, *};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use std::io;

fn service() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let dir = bridge_store();
    match args.first().map(String::as_str) {
        Some("--ui-preview") => i18n::apply(i18n::Language::Russian),
        Some("--ui-preview-en") => i18n::apply(i18n::Language::English),
        _ => i18n::load(&dir),
    }
    match args.first().map(String::as_str) {
        Some("--release-config") => println!(
            "{}",
            update::release_config().as_deref().unwrap_or("disabled")
        ),
        Some("--version") => println!("Myness Bridge {BUILD}"),
        Some("--permissions-status") => {
            // A read-only preflight for testing a staged build; never request consent here.
            let p = apple::access();
            println!("capture={} control={}", p.capture, p.control);
        }
        Some("--ui-preview" | "--ui-preview-en") => interface::preview(std::path::Path::new(
            args.get(1).ok_or_else(|| invalid("path"))?,
        )),
        Some("--probe" | "--probe-window") => {
            let mtm = MainThreadMarker::new().unwrap();
            let app = NSApplication::sharedApplication(mtm);
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            let win = probe::scene(mtm, args[0] == "--probe-window");
            std::thread::spawn(move || {
                let result = objc2::rc::autoreleasepool(|_| probe::run(win));
                if let Err(e) = result {
                    eprintln!("probe: {e}");
                    std::process::exit(2)
                }
                std::process::exit(0)
            });
            app.run();
        }
        Some("--catalog-test") => {
            let (apps, windows) = catalog::list();
            let (out, rx) = wire::Out::new(4);
            catalog::icons(
                apps.iter().map(|a| a.icon_key.clone()).take(6).collect(),
                &out,
            )?;
            println!(
                "apps={} windows={} icon_bytes={}",
                apps.len(),
                windows.len(),
                rx.try_recv().map(|p| p.1.len()).unwrap_or_default()
            );
        }
        Some("--finish-update") => update::install(
            Role::Bridge,
            args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0),
            args.get(2).is_some_and(|s| s == "1"),
        )?,
        Some(arg) if arg.starts_with("--") => return Err(invalid("Unknown flag")),
        _ => interface::run(server::Hub::new(Identity::load(&dir)?)),
    }
    Ok(())
}
fn main() {
    unsafe {
        libc::umask(0o077);
    }
    if let Err(e) = objc2::rc::autoreleasepool(|_| service()) {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
