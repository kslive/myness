//! Adapted from the catalog/window separation in OpenUU (MIT © 2026 onekb).
//! The client can request a bundle identifier from this catalog, never a path or a shell command.
use crate::{apple::*, main_sync, wire::Out, App, Reply, Window, SIMULATOR};
use base64::{engine::general_purpose::STANDARD, Engine};
use objc2::{class, msg_send, rc::Retained};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy as Policy, NSRunningApplication,
    NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{NSArray, NSError, NSString, NSURL};
use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Item {
    pub info: App,
    path: PathBuf,
}
pub type Catalog = HashMap<String, Item>;
type Active = HashMap<i32, (String, String, PathBuf)>;
static CACHE: OnceLock<Mutex<Option<(Instant, Catalog)>>> = OnceLock::new();
// Emulator windows are regular macOS windows, but the SDK's Qt host
// may have no CFBundleIdentifier. Only consider an existing device window
// owned by a matching process. Never query ADB or an AVD directory.
fn android_executable(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|v| v.to_str()),
        Some("qemu-system-aarch64" | "qemu-system-x86_64" | "qemu-system-arm" | "qemu-system-i386")
    ) && path.parent().is_some_and(|p| {
        p.ends_with("emulator/qemu/darwin-aarch64") || p.ends_with("emulator/qemu/darwin-x86_64")
    })
}
/// Check the exact SDK process and CGWindow again before a local handoff.
pub fn android_window(w: &Window) -> bool {
    w.app == crate::live::ANDROID
        && crate::live::android_device(&w.title)
        && android_owner(w.pid)
        && bounds(w.id, w.pid).is_some()
}
pub(super) fn android_owner(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let mut name = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe { libc::proc_pidpath(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    len > 0
        && name
            .get(..len as usize)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .is_some_and(|s| android_executable(Path::new(s)))
}
fn available() -> Active {
    let mut res = Active::new();
    for a in NSWorkspace::sharedWorkspace().runningApplications().iter() {
        if a.activationPolicy() != Policy::Regular {
            continue;
        }
        let (Some(b), Some(n), Some(url)) =
            (a.bundleIdentifier(), a.localizedName(), a.bundleURL())
        else {
            continue;
        };
        if let Some(path) = url.path() {
            res.insert(
                a.processIdentifier(),
                (
                    b.to_string(),
                    n.to_string(),
                    PathBuf::from(path.to_string()),
                ),
            );
        }
    }
    res
}
fn group(id: &str, title: &str, category: &str, path: &Path) -> u8 {
    let key = format!("{id} {title}").to_lowercase();
    let has = |p: &[&str]| p.iter().any(|t| key.contains(t));
    if has(&[
        "chrome",
        "safari",
        "firefox",
        "browser",
        "edgemac",
        "brave",
        "vivaldi",
        "company.thebrowser",
        "opera",
        "com.kagi",
        "yandex.browser",
        "zen-browser",
    ]) {
        return 2;
    }
    if has(&[
        "telegram",
        "slack",
        "discord",
        "skype",
        "zoom.us",
        "facetime",
        "ichat",
        "mail",
        "whatsapp",
        "messages",
        "signal",
        "com.microsoft.teams",
        "webex",
        "com.tdesktop",
        "com.openai.chat",
        "anthropic.claude",
    ]) {
        return 1;
    }
    if has(&[
        "xcode",
        "developer",
        "simulator",
        "terminal",
        "com.apple.dt.",
        "jetbrains",
        "iterm",
        "ghostty",
        "docker",
        "android studio",
        "com.microsoft.vscode",
        "cursor",
        "sourcetree",
        "zed-industries",
        "testflight",
        "github",
        "com.openai.codex",
        "warp-terminal",
        "xquartz",
        "postman",
        "devtools",
        "swift",
        "playground",
        "tower",
        "com.apple.console",
        "windsurf",
    ]) {
        return 3;
    }
    if has(&[
        "figma",
        "sketch",
        "pixelmator",
        "illustrator",
        "photoshop",
        "affinity",
        "canva",
        "photos",
        "freeform",
        "designer",
        "lightroom",
        "blender",
        "com.apple.preview",
    ]) {
        return 4;
    }
    if has(&[
        "music",
        "podcast",
        "quicktime",
        "spotify",
        "com.apple.tv",
        "vlc",
        "iina",
        "obsproject",
        "garageband",
        "davinci",
        "photobooth",
        "finalcut",
        "imovie",
        "video",
        "sound",
        "media",
    ]) {
        return 5;
    }
    if has(&[
        "finder",
        "notion",
        "obsidian",
        "reminders",
        "calendar",
        "ical",
        "notes",
        "pages",
        "numbers",
        "keynote",
        "microsoft.",
        "textedit",
        "com.apple.iwork",
        "todoist",
        "contacts",
        "com.apple.addressbook",
        "com.apple.stickies",
        "linear",
    ]) {
        return 0;
    }
    match category.split('.').next_back().unwrap_or_default() {
        "developer-tools" => 3,
        "social-networking" | "news" => 1,
        "graphics-design" | "photography" => 4,
        "music" | "video" | "entertainment" | "games" => 5,
        "business" | "productivity" | "finance" | "education" | "reference" | "writing" => 0,
        "utilities" | "medical" | "weather" | "travel" | "lifestyle" => 6,
        _ if id.starts_with("com.apple.") || path.to_string_lossy().contains("Utilities/") => 6,
        _ => 7,
    }
}
fn discover(dir: &Path, depth: u8, paths: &mut Vec<PathBuf>) {
    let Ok(items) = dir.read_dir() else { return };
    for entry in items.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.')
            || !entry.file_type().is_ok_and(|v| v.is_dir())
        {
            continue;
        }
        if path.extension().is_some_and(|x| x == "app") {
            paths.push(path);
        } else if depth > 0 && path.extension().is_none() {
            discover(&path, depth - 1, paths);
        }
    }
}
fn item(path: PathBuf, active: Option<(&str, &str)>) -> Option<Item> {
    unsafe {
        let full = ns(path.to_str()?);
        let b: Option<R> = msg_send![class!(NSBundle),bundleWithPath:&*full];
        let b = b?;
        let pl: Option<R> = msg_send![&*b, infoDictionary];
        let pl = pl?;
        let kind = obj_string(&pl, "CFBundlePackageType");
        if !kind.is_empty() && kind != "APPL" {
            return None;
        }
        let id = obj_string(&pl, "CFBundleIdentifier");
        if id.is_empty() || id.starts_with("local.myness.") || id.len() > 255 {
            return None;
        }
        if active.is_none()
            && (number(&pl, "LSUIElement") > 0. || number(&pl, "LSBackgroundOnly") > 0.)
        {
            return None;
        }
        let name = if let Some((bid, n)) = active {
            if bid != id {
                return None;
            }
            n.to_owned()
        } else {
            let fm: R = msg_send![class!(NSFileManager), defaultManager];
            let display: Retained<NSString> = msg_send![&*fm,displayNameAtPath:&*full];
            display.to_string().trim_end_matches(".app").to_owned()
        };
        if name.is_empty() || name.len() > 256 || name.starts_with("Install macOS") {
            return None;
        }
        let category = group(
            &id,
            &name,
            &obj_string(&pl, "LSApplicationCategoryType"),
            &path,
        );
        let mut key = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut key);
        obj_string(&pl, "CFBundleVersion").hash(&mut key);
        let icon_key = format!("{:016x}", key.finish());
        Some(Item {
            info: App {
                id,
                name,
                category,
                active: active.is_some(),
                icon_key,
            },
            path,
        })
    }
}
fn system_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for dir in [
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        location().join("Applications"),
    ] {
        discover(&dir, 1, &mut paths)
    }
    paths.push("/System/Library/CoreServices/Finder.app".into());
    paths.push("/Applications/Xcode.app/Contents/Developer/Applications/Simulator.app".into());
    paths.sort();
    paths
}
pub fn catalog() -> Catalog {
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let mut lock = cache.lock().unwrap();
    if let Some((t, res)) = lock.as_ref() {
        if t.elapsed() < Duration::from_secs(8) {
            return res.clone();
        }
    }
    let mut res = Catalog::new();
    for path in system_paths() {
        if let Some(i) = objc2::rc::autoreleasepool(|_| item(path, None)) {
            res.entry(i.info.id.clone()).or_insert(i);
        }
    }
    for (_, (bid, name, path)) in main_sync(available) {
        if let Some(i) = item(path, Some((&bid, &name))) {
            res.insert(bid, i);
        }
    }
    *lock = Some((Instant::now(), res.clone()));
    res
}
pub fn list() -> (Vec<App>, Vec<Window>) {
    let mut items: Vec<_> = catalog().into_values().map(|x| x.info).collect();
    items.sort_by_cached_key(|a| (a.category, a.name.to_lowercase()));
    let windows = snapshot(None).1;
    if windows
        .iter()
        .any(|w| w.app == crate::live::ANDROID && w.selectable())
    {
        items.push(App {
            id: crate::live::ANDROID.into(),
            name: "Android Emulator".into(),
            category: 3,
            active: true,
            icon_key: String::new(),
        });
    }
    (items, windows)
}
pub fn icons(keys: Vec<String>, out: &Out) -> io::Result<()> {
    let wanted = keys.into_iter().take(200).collect::<HashSet<_>>();
    for done in catalog()
        .into_values()
        .filter(|v| wanted.contains(&v.info.icon_key))
        .collect::<Vec<_>>()
        .chunks(6)
    {
        let group = done.to_vec();
        let items = main_sync(move || {
            group
                .into_iter()
                .filter_map(|it| {
                    let icon = NSWorkspace::sharedWorkspace().iconForFile(&ns(it.path.to_str()?));
                    let small = png(&icon, 104, 104)?;
                    Some((it.info.icon_key, STANDARD.encode(small)))
                })
                .collect()
        });
        out.send(&Reply::Icons { items })?;
    }
    Ok(())
}
pub fn geometry(d: &O) -> Option<(i32, u32, objc2_foundation::NSRect)> {
    unsafe {
        let b: Option<R> = msg_send![d,objectForKey:&*ns("kCGWindowBounds")];
        let b = b?;
        Some((
            number(d, "kCGWindowOwnerPID") as i32,
            number(d, "kCGWindowNumber") as u32,
            r(
                number(&b, "X"),
                number(&b, "Y"),
                number(&b, "Width"),
                number(&b, "Height"),
            ),
        ))
    }
}
pub fn raw(id: u32) -> Option<Retained<NSArray<O>>> {
    unsafe {
        Retained::from_raw(CGWindowListCopyWindowInfo(if id == 0 { 16 } else { 8 }, id).cast())
    }
}
/// An all-windows snapshot also contains off-Space and minimized documents.
/// Its iteration order is *not* the stacking order. For pointer hit testing
/// WindowServer must supply the on-screen list in front-to-back order.
pub fn front_to_back() -> Option<Retained<NSArray<O>>> {
    const ON_SCREEN_ONLY: u32 = 1 << 0;
    const EXCLUDE_DESKTOP: u32 = 1 << 4;
    unsafe {
        Retained::from_raw(CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0).cast())
    }
}
pub fn bounds(id: u32, pid: i32) -> Option<objc2_foundation::NSRect> {
    if id == 0 {
        return None;
    }
    if let Some(d) = raw(id) {
        if let Some((owner, num, rect)) = d.iter().next().and_then(|x| geometry(&x)) {
            if owner == pid && num == id {
                return Some(rect);
            }
        }
    }
    // IncludingWindow can omit hidden, minimized and off-Space windows.
    // Fall back to the same snapshot used by the catalog, with both IDs pinned.
    raw(0)?.iter().find_map(|d| {
        let (owner, num, rect) = geometry(&d)?;
        (owner == pid && num == id).then_some(rect)
    })
}
/// Stage Manager mirrors each thumbnail with its own on-screen surface.
/// Compare those exact rectangles, not arbitrary width thresholds: a small
/// document or watch simulator can still be a legitimate full-sized window.
fn stage_surfaces(list: &NSArray<O>) -> Vec<objc2_foundation::NSRect> {
    let manager = main_sync(|| {
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&ns(
            "com.apple.WindowManager",
        ))
        .iter()
        .find(|a| !a.isTerminated())
        .map(|a| a.processIdentifier())
    });
    let Some(manager) = manager else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            if number(&item, "kCGWindowOwnerPID") as i32 != manager
                || number(&item, "kCGWindowLayer") != 0.
                || number(&item, "kCGWindowIsOnscreen") == 0.
                || number(&item, "kCGWindowAlpha") < 0.03
            {
                return None;
            }
            geometry(&item).map(|(_, _, b)| b)
        })
        .collect()
}
pub fn snapshot(app: Option<&str>) -> (Vec<String>, Vec<Window>) {
    let active = main_sync(available);
    let mut ids: Vec<_> = active.values().map(|a| a.0.clone()).collect();
    if !access().capture {
        return (ids, vec![]);
    }
    let mut result = Vec::new();
    if let Some(raw) = raw(0) {
        let staged = stage_surfaces(&raw);
        for d in raw.iter() {
            if number(&d, "kCGWindowLayer") != 0. || number(&d, "kCGWindowAlpha") < 0.03 {
                continue;
            }
            let Some((pid, id, rect)) = geometry(&d) else {
                continue;
            };
            if rect.size.width <= 0. || rect.size.height <= 0. {
                continue;
            }
            let title = obj_string(&d, "kCGWindowName");
            let android = app.is_none_or(|a| a == crate::live::ANDROID)
                && crate::live::android_device(&title)
                && android_owner(pid);
            if !android && (rect.size.width < 70. || rect.size.height < 45.) {
                continue;
            }
            let (bundle, name) = if android {
                if !ids.iter().any(|id| id == crate::live::ANDROID) {
                    ids.push(crate::live::ANDROID.into())
                }
                (crate::live::ANDROID, "Android Emulator")
            } else if let Some((bundle, name, _)) = active.get(&pid) {
                (bundle.as_str(), name.as_str())
            } else {
                continue;
            };
            if app.is_some_and(|a| a != bundle) {
                continue;
            }
            if title.is_empty()
                && (bundle == "com.apple.finder" || number(&d, "kCGWindowIsOnscreen") == 0.)
            {
                continue;
            }
            result.push(Window {
                id,
                pid,
                app: bundle.to_owned(),
                title: if title.is_empty() {
                    name.to_owned()
                } else {
                    title.chars().take(180).collect()
                },
                w: rect.size.width,
                h: rect.size.height,
                visible: number(&d, "kCGWindowIsOnscreen") > 0.
                    && !staged.contains(&rect)
                    && (!android || (rect.size.width >= 120. && rect.size.height >= 120.)),
            });
        }
    }
    result.sort_by_key(|x| !x.visible);
    (ids, result)
}
fn activate_running(id: &str) -> bool {
    let id = id.to_owned();
    main_sync(move || {
        let running = NSRunningApplication::runningApplicationsWithBundleIdentifier(&ns(&id));
        let mut apps = running
            .iter()
            .filter(|a| a.activationPolicy() == Policy::Regular && !a.isTerminated());
        let Some(app) = apps.next() else { return false };
        if apps.next().is_some() {
            return false;
        }
        if app.isHidden() {
            app.unhide();
        }
        app.isActive() || app.activateWithOptions(NSApplicationActivationOptions::empty())
    })
}

/// Wait out the Stage Manager transition before offering a device picker.
/// The same IDs can survive the transition while their dimensions change.
#[derive(Default)]
struct StableWindows(Vec<(i32, u32, i64, i64)>);
impl StableWindows {
    fn observe(&mut self, rows: &[Window]) -> bool {
        let mut next: Vec<_> = rows
            .iter()
            .filter(|w| w.visible && w.selectable())
            .map(|w| (w.pid, w.id, w.w.round() as i64, w.h.round() as i64))
            .collect();
        next.sort_unstable();
        let ready = !next.is_empty() && next == self.0;
        self.0 = next;
        ready
    }
}
fn after_activation(id: &str) -> Option<Vec<Window>> {
    let mut stable = StableWindows::default();
    for delay in [80, 95, 110, 125, 150, 180, 215] {
        std::thread::sleep(Duration::from_millis(delay));
        let rows = objc2::rc::autoreleasepool(|_| snapshot(Some(id)).1);
        if stable.observe(&rows) {
            return Some(rows);
        }
    }
    None
}
/// Wait for just this device. A second emulator may already be visible.
pub(super) fn restored_device(target: &Window) -> Option<Window> {
    let mut stable = StableWindows::default();
    for delay in [65, 75, 90, 100, 120, 160, 200, 250, 300] {
        std::thread::sleep(Duration::from_millis(delay));
        let row = objc2::rc::autoreleasepool(|_| snapshot(Some(&target.app)).1)
            .into_iter()
            .find(|w| crate::stage::same_window(target, w));
        if stable.observe(row.as_slice()) {
            return row;
        }
    }
    None
}
pub fn launch(id: &str) -> Result<Vec<Window>, String> {
    let app = catalog()
        .remove(id)
        .ok_or("Приложение исчезло. Обнови каталог.")?;
    if !access().capture {
        return Err("На этом Маке нужно разрешить запись экрана для Myness Bridge".into());
    }
    let (active, existing) = snapshot(Some(id));
    let visible = existing.iter().any(|w| w.visible);
    if visible && id != SIMULATOR {
        return Ok(existing);
    }
    // Simulator's helper can be the only remaining row while the real
    // devices are tucked away by Stage Manager. Ask the running process to
    // come forward, without creating or rebooting a simulated device.
    if active.iter().any(|name| name == id) && activate_running(id) {
        if let Some(rows) = after_activation(id) {
            return Ok(rows);
        }
    } else if visible {
        return Ok(existing);
    }
    // A hidden app can still have CGWindowIDs; ask Launch Services for a real
    // reopen event. Merely returning such IDs strands the client on a black pane.
    if id != SIMULATOR && existing.len() == 1 && access().control {
        super::input::raise(&existing[0]);
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let path = app.path;
    main_sync(move || {
        let config = NSWorkspaceOpenConfiguration::configuration();
        config.setActivates(true);
        config.setAddsToRecentItems(false);
        let cb = block2::RcBlock::new(
            move |running: *mut NSRunningApplication, err: *mut NSError| {
                let _ = tx.send(!running.is_null() && err.is_null());
            },
        );
        let file = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
        NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
            &file,
            &config,
            Some(&cb),
        );
    });
    if !rx.recv_timeout(Duration::from_secs(24)).unwrap_or_default() {
        return Err("macOS не запустила приложение. Проверь его на удалённом экране.".into());
    }
    let mut stable = StableWindows::default();
    for pass in 0..72 {
        let rows = objc2::rc::autoreleasepool(|_| snapshot(Some(id)).1);
        if stable.observe(&rows) {
            return Ok(rows);
        }
        let hidden = !rows.iter().any(|w| w.visible);
        if id != SIMULATOR && pass == 4 && hidden && rows.len() == 1 && access().control {
            super::input::raise(&rows[0]);
        }
        if pass >= 18 && hidden && !rows.is_empty() && id != SIMULATOR {
            return Ok(rows);
        }
        std::thread::sleep(Duration::from_millis(155));
    }
    Err("Приложение запущено, но доступного окна пока нет. Проверь «Экраны».".into())
}
/// Request the ordinary AppKit quit once. Preserve all Save / Cancel decisions
/// and never activate, launch, unhide or force-terminate the target.
pub fn quit_running(app: &str, expected: Option<i32>) -> io::Result<i32> {
    use crate::invalid;
    let rights = access();
    if !rights.control || !rights.capture {
        return Err(invalid("Управление недоступно"));
    }
    if !crate::may_quit(app) {
        return Err(invalid("Это системное приложение"));
    }
    let bundle = app.to_owned();
    main_sync(move || terminate_regular(&bundle, expected))
}

fn terminate_regular(bundle: &str, expected: Option<i32>) -> io::Result<i32> {
    use crate::invalid;
    let running = NSWorkspace::sharedWorkspace().runningApplications();
    let mut matches = running.iter().filter(|a| {
        !a.isTerminated()
            && a.activationPolicy() == Policy::Regular
            && a.processIdentifier() > 0
            && expected.is_none_or(|pid| a.processIdentifier() == pid)
            && a.bundleIdentifier()
                .is_some_and(|id| id.to_string() == bundle)
    });
    let app = matches.next().ok_or_else(|| invalid("Окно уже закрыто"))?;
    if matches.next().is_some() {
        return Err(invalid(
            "Открыто несколько копий. Выбери окно нужного приложения.",
        ));
    }
    let pid = app.processIdentifier();
    if !app.terminate() {
        return Err(invalid("Приложение отклонило запрос на выход"));
    }
    Ok(pid)
}

pub fn dismiss(app: &str, id: u32, pid: i32, quit: bool) -> io::Result<()> {
    use crate::invalid;
    if !access().control || !access().capture || id == 0 || pid <= 0 {
        return Err(invalid("Управление недоступно"));
    }
    let row = snapshot(Some(app))
        .1
        .into_iter()
        .find(|r| r.id == id && r.pid == pid && r.app == app)
        .ok_or_else(|| invalid("Окно уже закрыто"))?;
    if quit {
        quit_running(app, Some(pid))?;
    } else if !super::input::close_window(&row) {
        return Err(invalid(
            "Это окно нельзя закрыть через Универсальный доступ",
        ));
    }
    // Leave Save/Cancel and all other confirmation dialogs entirely to the user.
    for _ in 0..16 {
        if bounds(id, pid).is_none() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(90));
    }
    Err(invalid(
        "Окно пока открыто. Проверь, нужно ли сохранить документ.",
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn android_requires_the_emulator_host() {
        assert!(android_executable(Path::new(
            "/sdk/emulator/qemu/darwin-aarch64/qemu-system-aarch64"
        )));
        assert!(!android_executable(Path::new("/other/qemu-system-aarch64")));
        assert!(!android_executable(Path::new(
            "/sdk/emulator/qemu/darwin-aarch64/tool"
        )));
    }
    #[test]
    fn wait_for_real_devices_and_stable_dimensions() {
        let mut state = StableWindows::default();
        let mut device = Window {
            app: SIMULATOR.into(),
            pid: 7,
            id: 11,
            w: 80.,
            h: 150.,
            visible: true,
            ..Window::default()
        };
        let helper = Window {
            id: 33,
            visible: false,
            ..device.clone()
        };
        assert!(!state.observe(std::slice::from_ref(&helper)));
        assert!(!state.observe(std::slice::from_ref(&helper)));
        assert!(!state.observe(std::slice::from_ref(&device)));
        device.w = 379.;
        device.h = 826.;
        assert!(!state.observe(std::slice::from_ref(&device)));
        let other = Window {
            id: 12,
            ..device.clone()
        };
        assert!(!state.observe(&[other.clone(), device.clone()]));
        assert!(state.observe(&[device.clone(), other.clone(), helper]));
        assert!(!state.observe(&[]));
        assert!(!state.observe(&[device, other]));
    }
    #[test]
    fn separates() {
        for (id, group_id) in [
            ("com.apple.dt.Xcode", 3),
            ("com.tdesktop.Telegram", 1),
            ("com.apple.Safari", 2),
            ("com.apple.finder", 0),
            ("com.apple.quicktimeplayer", 5),
        ] {
            assert_eq!(group(id, "", "", Path::new("/")), group_id)
        }
    }
}
