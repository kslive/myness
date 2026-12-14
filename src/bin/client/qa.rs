//! Offline AppKit exercise and opt-in paired-machine fixture exercise.
//! Only built with --features qa. Uses the real run loop and presentation path.
//! Never writes application preferences or posts system-wide events.
use crate::{widgets::Action, *};
use objc2_app_kit::NSApplicationActivationPolicy;
use std::{
    sync::atomic::{AtomicBool, Ordering::*},
    thread,
    time::{Duration, Instant},
};
thread_local! {static MENU:std::cell::OnceCell<objc2::rc::Retained<objc2_foundation::NSObject>>=const{std::cell::OnceCell::new()};}
pub fn refresh_menus() {
    MENU.with(|m| gui::refresh_test_menus(m.get().unwrap()));
    let app = application();
    let bar = app.mainMenu().unwrap();
    let file = bar.itemAtIndex(1).unwrap().submenu().unwrap();
    assert_eq!(file.title().to_string(), t!("File", "Файл"));
    assert_eq!(
        file.itemAtIndex(0).unwrap().title().to_string(),
        t!("Library", "Библиотека")
    );
}
static ACTIVE: AtomicBool = AtomicBool::new(false);
const TEST: &str = "org.myness.examples.scene";
pub fn active() -> bool {
    ACTIVE.load(Relaxed)
}
pub fn start(devices: Option<&str>) -> io::Result<()> {
    ACTIVE.store(true, Relaxed);
    let application = application();
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    gui::appearance();
    let _menu_receiver = gui::setup_test_menus();
    MENU.with(|m| {
        let _ = m.set(_menu_receiver);
    });
    let mut app = Client::setup(s(1136., 736.), devices.is_none())?;
    if let Some(keys) = devices {
        if keys.is_empty()
            || keys.len() > 3
            || !keys
                .bytes()
                .all(|i| i.is_ascii_digit() && i > b'0' && (i - b'0') as usize <= app.hosts.len())
        {
            return Err(invalid("Expected 1 to 3 paired fixture indices"));
        }
        let mut i = 0;
        app.hosts.retain(|_| {
            i += 1;
            i <= 9 && keys.as_bytes().contains(&(b'0' + i))
        });
        if app.hosts.len() != keys.len() || !app.hosts.iter().all(|h| h.trusted()) {
            return Err(invalid("Expected distinct paired fixture indices"));
        }
        app.selected = 0;
        app.prefs = Settings::default();
    } else {
        demo::data(&mut app);
        app.preview = false;
        app.system_motion = true;
    }
    let win = app.main.win.clone();
    CLIENT.with(|c| c.replace(Some(app)));
    win.setAlphaValue(0.);
    win.setIgnoresMouseEvents(true);
    win.center();
    win.orderBack(None);
    gui::start_driver();
    let offline = devices.is_none();
    thread::spawn(move || {
        let budget = if std::env::args().nth(3).as_deref() == Some("--reopen") {
            155
        } else {
            95
        };
        thread::sleep(Duration::from_secs(budget));
        eprintln!("QA timed out");
        std::process::exit(2)
    });
    thread::spawn(move || {
        let result = if offline { ui() } else { sessions() };
        if let Err(e) = result {
            eprintln!("QA error: {e}");
            std::process::exit(1)
        }
        main_sync(|| {
            CLIENT.with(|c| {
                c.borrow_mut().take();
            })
        });
        println!("QA completed");
        std::process::exit(0)
    });
    application.run();
    Ok(())
}
fn check(ok: bool, what: &str) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(invalid(what))
    }
}
fn inspect<T: Send + 'static>(f: impl FnOnce(&mut Client) -> T + Send + 'static) -> T {
    main_sync(|| client(f).expect("AppKit client"))
}
fn post(task: Task) {
    main_sync(move || enqueue(task))
}
fn action(action: Action) {
    post(Task::Action(0, action, Point::default()))
}
fn render() -> u64 {
    main_sync(|| {
        let views = client(|a| {
            std::iter::once(a.main.view.clone())
                .chain(a.viewers.values().map(|v| v.stage.view.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap();
        let start = Instant::now();
        for view in views {
            view.displayIfNeeded()
        }
        start.elapsed().as_micros() as u64
    })
}
fn until(seconds: f64, why: &str, mut predicate: impl FnMut() -> bool) -> io::Result<()> {
    let start = Instant::now();
    loop {
        render();
        if predicate() {
            return Ok(());
        }
        check(start.elapsed().as_secs_f64() < seconds, why)?;
        thread::sleep(Duration::from_millis(12));
    }
}
fn page(mode: Mode) -> io::Result<()> {
    action(Action::Mode(mode));
    until(2., "page transition", move || {
        inspect(move |a| a.mode == mode)
    })?;
    render();
    Ok(())
}
fn ui() -> io::Result<()> {
    render();
    let start = Instant::now();
    until(2., "logo pulse", || {
        inspect(|a| a.main.motion.pulse.get() == 0)
    })?;
    let elapsed = start.elapsed().as_secs_f64();
    println!("logo settled in {elapsed:.3}s");
    check(elapsed > 0.45 && elapsed < 1.6, "startup motion")?;
    verify_quit_buttons()?;
    let y = inspect(|a| {
        let v = 128f64.min(a.main.map.borrow().max_scroll);
        a.scroll = v;
        v
    });
    check(y > 10., "fixture has scrollable library")?;
    page(Mode::Settings)?;
    let start = Instant::now();
    action(Action::Fit);
    let mut unique = std::collections::BTreeSet::new();
    let mut first = None;
    while start.elapsed().as_millis() < 375 {
        render();
        let x = inspect(|a| a.main.motion.moves.toggle[0].value(now_us()))
            .ok_or_else(|| invalid("toggle unavailable"))?;
        if x > 0.01 && x < 0.99 {
            unique.insert((x * 1000.) as i64);
            first.get_or_insert(start.elapsed());
        }
        thread::sleep(Duration::from_millis(8));
    }
    println!(
        "toggle intermediate positions {} · first motion {:?}",
        unique.len(),
        first
    );
    check(
        unique.len() >= 4 && first.is_some_and(|t| t.as_millis() < 95),
        "click from idle skipped motion",
    )?;
    page(Mode::Quality)?;
    action(Action::HostQuality(1, 3));
    until(1., "scoped quality", || {
        inspect(|a| a.prefs.level(&a.hosts[1].id) == 3 && a.prefs.level(&a.hosts[0].id) == 0)
    })?;
    action(Action::Back);
    action(Action::Back);
    until(1., "Back did not restore scroll position", move || {
        inspect(move |a| a.mode == Mode::Library && a.scroll == y)
    })?;
    let icons = inspect(|a| a.icons.len());
    let mut samples = Vec::new();
    for _ in 0..10 {
        for m in [Mode::Screens, Mode::Library, Mode::Settings, Mode::Library] {
            let at = Instant::now();
            inspect(move |a| a.action(0, Action::Mode(m), Point::default()));
            render();
            samples.push(at.elapsed().as_micros() as u64);
        }
    }
    samples.sort();
    println!(
        "40 warm tab switches · main-queue+paint median {} µs · p95 {} µs · max {} µs",
        samples[20], samples[37], samples[39]
    );
    check(
        inspect(move |a| a.icons.len() == icons && a.scroll == y && a.nav.parent().is_none()),
        "library changed on tab return",
    )?;
    action(Action::Search);
    inspect(|a| a.search.setStringValue(&ns("Finder")));
    wake();
    until(1., "search index", || inspect(|a| a.query == "Finder"))?;
    inspect(|a| a.select(1));
    inspect(|a| a.select(0));
    check(inspect(|a| a.query == "Finder"), "query not restored")?;
    for choice in [i18n::Language::English, i18n::Language::Russian] {
        page(Mode::Settings)?;
        action(Action::Language(choice));
        until(1., "change locale", move || i18n::current() == choice)?;
        render();
        let label = if i18n::english() {
            "Animations"
        } else {
            "Анимации"
        };
        check(
            inspect(move |a| {
                a.main
                    .map
                    .borrow()
                    .hits
                    .iter()
                    .any(|b| b.action == Action::Animation && b.label == label)
            }),
            "language did not update controls",
        )?;
        action(Action::Back);
        until(1., "return to library", || {
            inspect(|a| a.mode == Mode::Library)
        })?;
        check(
            inspect(|a| a.query == "Finder"),
            "locale changed search term",
        )?;
    }
    println!("RU ↔ EN, scroll, search, segmented controls, history and icon cache intact");
    Ok(())
}
fn participants(c: &Client) -> Vec<usize> {
    c.hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| h.trusted())
        .map(|(i, _)| i)
        .collect()
}
fn online(c: &Client) -> bool {
    participants(c).iter().all(|i| {
        let h = &c.hosts[*i];
        h.ready() && h.rights.control && !h.loading && h.app(TEST).is_some()
    })
}
fn ready(c: &Client) -> bool {
    c.viewers.len() == participants(c).len()
        && c.viewers.values().all(|v| {
            v.stream.ready
                && v.stream.reason.is_empty()
                && v.stream
                    .target
                    .as_ref()
                    .is_some_and(|w| w.app == TEST && w.title.starts_with("Myness Test "))
        })
}
fn cpu() -> (f64, f64) {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
    let seconds = |t: libc::timeval| (t.tv_sec as f64) + (t.tv_usec as f64) / 1e6;
    (
        seconds(usage.ru_utime) + seconds(usage.ru_stime),
        usage.ru_maxrss as f64 / 1048576.,
    )
}
fn memory() -> io::Result<(f64, f64)> {
    let mut usage: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    let status = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V2,
            (&mut usage as *mut libc::rusage_info_v2).cast(),
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        usage.ri_resident_size as f64 / 1048576.,
        usage.ri_phys_footprint as f64 / 1048576.,
    ))
}
fn measure(label: &str, duration: f64) {
    let start = Instant::now();
    let (begin, _) = cpu();
    let frames = || {
        inspect(|a| {
            let mut rows: Vec<_> = a
                .viewers
                .iter()
                .map(|(i, v)| (*i, v.stream.display.frames.load(Acquire)))
                .collect();
            rows.sort();
            rows
        })
    };
    let old = frames();
    // Only the application driver and network threads should be running here.
    thread::sleep(Duration::from_secs_f64(duration));
    let current = frames();
    let (end, peak) = cpu();
    let elapsed = start.elapsed().as_secs_f64();
    let rates: Vec<_> = current
        .iter()
        .zip(old)
        .map(|((_, n), (_, prev))| ((n.saturating_sub(prev)) as f64 / elapsed).round() as u64)
        .collect();
    let (rss, footprint) = memory().expect("task memory");
    println!("{label} · {elapsed:.2}s · CPU {:.2}% of one core · RSS {rss:.1} MiB · peak {peak:.1} MiB · footprint {footprint:.1} MiB · decoded fps {rates:?}",(end-begin)*100./elapsed);
}
fn sessions() -> io::Result<()> {
    let n = inspect(|a| participants(a).len());
    check(n > 0, "at least one paired fixture required")?;
    until(15., "fixture absent or access not granted", || {
        inspect(|a| online(a))
    })?;
    thread::sleep(Duration::from_millis(850));
    render();
    measure("paired library", 4.0);
    if std::env::args().nth(3).as_deref() == Some("--cycle") {
        return cycles();
    }
    let at = Instant::now();
    for i in inspect(|a| participants(a)) {
        action(Action::Open(i, TEST.into()))
    }
    until(15., "missing first frame", || inspect(|a| ready(a)))?;
    println!("{n} test windows opened in {} ms", at.elapsed().as_millis());
    if matches!(
        std::env::args().nth(3).as_deref(),
        Some("--quit" | "--quit-isolated")
    ) {
        return quit_sessions(n);
    }
    if std::env::args().nth(3).as_deref() == Some("--reopen") {
        return reopen(n);
    }
    let keys = inspect(|a| {
        let mut keys = a.viewers.keys().copied().collect::<Vec<_>>();
        keys.sort();
        keys
    });
    let first = inspect(|a| {
        *a.viewers
            .iter()
            .find(|(_, v)| v.stream.host == a.hosts[0].id)
            .unwrap()
            .0
    });
    let ids = inspect(|a| {
        a.viewers
            .iter()
            .map(|(&id, v)| (id, v.stream.target.clone().unwrap()))
            .collect::<HashMap<_, _>>()
    });
    for locale in [i18n::Language::English, i18n::Language::Russian] {
        action(Action::Language(locale));
        until(1., "language switch on live window", move || {
            i18n::current() == locale
        })?;
        check(
            inspect(|a| ready(a)),
            "language switch interrupted a stream",
        )?;
    }
    println!("language switch kept live sessions intact");
    measure("live windows", 6.);
    // Always finish far from the original aspect ratio, even on a second
    // run with the same fixture. A WindowServer reset must fail this test.
    let reverse = inspect(move |a| a.viewers[&first].stage.view.bounds().size.width < 600.);
    let expected = if reverse { (720, 433) } else { (545, 618) };
    let start = Instant::now();
    let mut gaps = 0;
    for i in 0..=90 {
        let t = (if reverse { 90 - i } else { i }) as f64 / 90.;
        main_sync(move || {
            let window = client(|a| a.viewers[&first].stage.win.clone()).unwrap();
            let frame = window.frame();
            window.setFrame_display(
                r(
                    frame.origin.x,
                    frame.origin.y,
                    720. - t * 175.,
                    481. + t * 185.,
                ),
                true,
            );
        });
        render();
        let gap = inspect(move |a| {
            let v = &a.viewers[&first];
            let b = v.stage.view.bounds();
            let d = v.stream.rect;
            (b.size.width - d.size.width).abs() > 1.5
                || (b.size.height - d.size.height - draw::VIEW_BAR).abs() > 1.5
        });
        if gap {
            gaps += 1
        }
        if i % 30 == 0 {
            let (current, format, pending) = inspect(move |a| {
                let v = &a.viewers[&first];
                let size = v.stage.view.bounds().size;
                (
                    (size.width, size.height - draw::VIEW_BAR),
                    v.stream.format.as_ref().map(|f| (f.w, f.h)),
                    v.sizing.pending(),
                )
            });
            println!("drag {i} · local {current:?} remote {format:?} pending={pending}");
        }
        thread::sleep(
            (start + Duration::from_secs_f64((i + 1) as f64 / 60.))
                .saturating_duration_since(Instant::now()),
        );
    }
    until(4., "resize remained pending", move || {
        inspect(move |a| !a.viewers[&first].sizing.pending())
    })?;
    // Never let an occluded WindowServer live-resize override the remote
    // target. Check the peer before simulating the notification on reveal.
    let actual = inspect(move |a| {
        let v = &a.viewers[&first];
        let row = v.stream.format.as_ref().unwrap();
        (row.w as i32, row.h as i32)
    });
    println!("peer before reveal · {actual:?}");
    check(actual == expected, "peer lost the final requested size")?;
    // Keep this test invisible, including on a Mac with a sleeping display.
    // Order out to end WindowServer management and deliver the same event
    // our delegate receives when the window is brought forward.
    inspect(move |a| a.viewers[&first].stage.win.orderOut(None));
    post(Task::Presented(first));
    until(2., "lost local dimensions on reveal", move || {
        inspect(move |a| {
            let b = a.viewers[&first].stage.view.bounds();
            b.size.width == expected.0 as f64 && b.size.height - draw::VIEW_BAR == expected.1 as f64
        })
    })?;
    let (local, remote) = inspect(move |a| {
        let v = &a.viewers[&first];
        let b = v.stage.view.bounds();
        let f = v.stream.format.as_ref().unwrap();
        (
            (b.size.width as i32, (b.size.height - draw::VIEW_BAR) as i32),
            (f.w as i32, f.h as i32),
        )
    });
    println!("AppKit live drag · {gaps}/91 presentation gaps · final {local:?} / {remote:?}");
    check(gaps == 0, "presentation gap")?;
    check(
        local == expected && remote == local,
        "the resize did not reach the requested dimensions",
    )?;

    inspect(move |a| a.viewers[&first].stage.win.orderBack(None));
    let time = Instant::now();
    let old_token = inspect(move |a| {
        let v = &a.viewers[&first];
        v.stream.link.disconnect();
        v.stream.link.token
    });
    until(12., "network resume", move || {
        inspect(move |a| ready(a) && a.viewers[&first].stream.link.token != old_token)
    })?;
    println!(
        "dropped connection restored in {} ms",
        time.elapsed().as_millis()
    );
    post(Task::Power(false));
    until(1., "sleep", || inspect(|a| a.sleeping))?;
    thread::sleep(Duration::from_millis(320));
    let at = Instant::now();
    post(Task::Power(true));
    until(15., "wake", || inspect(|a| online(a) && ready(a)))?;
    check(
        inspect(move |a| {
            ids.iter().all(|(id, row)| {
                a.viewers.get(id).is_some_and(|v| {
                    v.stream
                        .target
                        .as_ref()
                        .is_some_and(|w| control::same_window(row, w))
                })
            })
        }),
        "wake changed the watched window",
    )?;
    println!(
        "simulated sleep/wake · all {n} original windows back in {} ms",
        at.elapsed().as_millis()
    );
    for id in keys {
        post(Task::Action(id, Action::CloseHere, Point::default()))
    }
    until(2., "local close", || inspect(|a| a.viewers.is_empty()))?;
    measure("after closing", 3.);
    measure("settled", 12.);
    Ok(())
}

thread_local! {
    static CLOSED: std::cell::RefCell<Vec<objc2::rc::Weak<objc2_app_kit::NSWindow>>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn retained_windows() -> usize {
    main_sync(|| {
        CLOSED.with(|c| {
            let mut closed = c.borrow_mut();
            closed.retain(|w| w.load().is_some());
            closed.len()
        })
    })
}
/// Open and close the same remote fixtures in one controller process. A
/// per-run high-water mark alone can't catch a retained decoder or sink.
fn cycles() -> io::Result<()> {
    let n = std::env::args()
        .nth(4)
        .map(|s| s.parse::<usize>())
        .transpose()
        .map_err(|_| invalid("Expected a cycle count"))?
        .unwrap_or(12);
    check((1..=12).contains(&n), "Expected a cycle count from 1 to 12")?;
    for number in 1..=n {
        let start = Instant::now();
        for i in inspect(|a| participants(a)) {
            action(Action::Open(i, TEST.into()));
        }
        until(8., "missing first frame in repeated sessions", || {
            inspect(|a| ready(a))
        })?;
        let opened = start.elapsed().as_millis();
        render();
        let refs = inspect(|a| {
            CLOSED.with(|c| {
                c.borrow_mut().extend(
                    a.viewers
                        .values()
                        .map(|v| objc2::rc::Weak::from_retained(&v.stage.win)),
                )
            });
            a.viewers
                .iter()
                .map(|(i, v)| (*i, std::sync::Arc::downgrade(&v.stream.display)))
                .collect::<Vec<_>>()
        });
        measure(&format!("cycle {number} · open {opened} ms"), 1.25);
        for (i, _) in &refs {
            post(Task::Action(*i, Action::CloseHere, Point::default()));
        }
        until(3., "stream retained after closing", || {
            inspect(|a| a.viewers.is_empty()) && refs.iter().all(|(_, r)| r.strong_count() == 0)
        })?;
        render();
        measure(&format!("cycle {number} · released"), 1.35);
        let count = retained_windows();
        println!("retained session windows {count}");
        // AppKit sometimes waits until the next event before releasing the
        // latest group. No window from preceding groups should accumulate.
        check(
            count <= refs.len() * 2,
            "closed windows accumulating across cycles",
        )?;
    }
    measure("settled", 12.);
    let remaining = retained_windows();
    println!("retained session windows after settling {remaining}");
    check(remaining == 0, "test window retained after settling")
}

/// The fixture exits on its own after 90 seconds. This also exercises
/// older Bridges which cannot close a remote application on request.
fn reopen(n: usize) -> io::Result<()> {
    let ids = inspect(|a| {
        a.viewers
            .iter()
            .map(|(&id, v)| (id, v.stream.target.as_ref().unwrap().clone()))
            .collect::<Vec<_>>()
    });
    println!("Waiting for {n} test apps to exit on their own");
    until(105., "expected closed placeholders", move || {
        inspect(move |a| a.viewers.len() == n && a.viewers.values().all(Viewer::closed))
    })?;
    let at = Instant::now();
    for &(id, _) in &ids {
        post(Task::Action(id, Action::Reconnect, Point::default()));
    }
    until(18., "reopen did not restore streams", || {
        inspect(|a| ready(a))
    })?;
    let ms = at.elapsed().as_millis();
    check(
        inspect(move |a| {
            ids.iter().all(|(id, old)| {
                a.viewers.get(id).is_some_and(|v| {
                    v.opening == 0
                        && v.stream
                            .target
                            .as_ref()
                            .is_some_and(|w| w.pid != old.pid && w.app == old.app)
                })
            })
        }),
        "reopen replaced the wrong viewer or kept the old process",
    )?;
    println!("{n} new fixture processes restored in the same local windows in {ms} ms");

    // Close the local window in the same run-loop turn as a relaunch.
    // The host will reply, but that reply has no remaining local owner.
    check(
        inspect(|a| {
            let keys = a.viewers.keys().copied().collect::<Vec<_>>();
            for id in keys {
                a.viewers.get_mut(&id).unwrap().ended("Окно закрыто");
                a.relaunch(id);
                if a.viewers[&id].opening == 0 {
                    return false;
                }
                a.viewers[&id].stage.win.close();
            }
            true
        }),
        "relaunch did not start",
    )?;
    until(8., "late reply recreated a closed window", || {
        inspect(|a| {
            a.viewers.is_empty() && online(a) && a.hosts.iter().all(|h| h.pending.is_empty())
        })
    })?;
    thread::sleep(Duration::from_millis(450));
    check(inspect(|a| a.viewers.is_empty()), "late duplicate window")?;
    println!("No viewers resurrected after {n} late replies");
    Ok(())
}

fn verify_quit_buttons() -> io::Result<()> {
    inspect(|a| {
        a.prefs.history(&a.hosts[0].id).favorites = vec!["Safari".into()];
    });
    for list in [false, true, false] {
        inspect(move |a| {
            a.action(0, Action::List(list), Point::default());
            a.main.dirty();
        });
        render();
        check(
            inspect(move |a| {
                let map = a.main.map.borrow();
                let h = &a.hosts[0];
                let mut saw_example = [0; 2];
                let mut launch = [0; 2];
                for hit in &map.hits {
                    let group = usize::from(matches!(&hit.action, Action::Pinned(_)));
                    let action = hit.action.clone().target();
                    if let Action::Open(0, id) = &action {
                        if id == "Safari" {
                            if map
                                .hit(p(hit.rect.cx(), hit.rect.cy()))
                                .is_none_or(|top| top.action != hit.action)
                            {
                                return false;
                            }
                            launch[group] += 1;
                        }
                    }
                    if let Action::Quit(mac, id) = &action {
                        if mac != &h.id
                            || !h.app(id).is_some_and(|item| item.active)
                            || id == "com.apple.finder"
                            || !map
                                .hit(p(hit.rect.cx(), hit.rect.cy()))
                                .is_some_and(|top| top.action == hit.action)
                        {
                            return false;
                        }
                        if id == "Safari" {
                            saw_example[group] += 1;
                        }
                    }
                }
                a.prefs.list == list && saw_example == [1, 1] && launch == [1, 1]
            }),
            "wrong quit button or overlapping click region",
        )?;
    }
    inspect(|a| {
        a.prefs.history(&a.hosts[0].id).favorites.clear();
        a.main.dirty();
    });
    render();
    println!("App grid and list · distinct launch/quit targets in Favorites and Open · no protected apps");
    Ok(())
}

fn quit_sessions(n: usize) -> io::Result<()> {
    until(6., "catalog after fixture launches", || {
        inspect(|a| {
            ready(a)
                && a.viewers.values().all(|v| {
                    let Some(row) = &v.stream.target else {
                        return false;
                    };
                    a.hosts.iter().any(|h| {
                        h.id == v.stream.host
                            && h.windows
                                .iter()
                                .any(|w| w.app == TEST && w.pid == row.pid && w.id == row.id)
                    })
                })
        })
    })?;
    let start = Instant::now();
    let jobs = inspect(|a| -> io::Result<Vec<(u64, String)>> {
        check(ready(a), "unexpected fixture")?;
        let mut jobs = Vec::new();
        for (&handle, v) in &a.viewers {
            let host = &v.stream.host;
            let row = v.stream.target.as_ref().unwrap();
            check(
                row.app == TEST && row.title.starts_with("Myness Test "),
                "test app only",
            )?;
            let map = v.stage.map.borrow();
            if v.stage.win.contentView().unwrap().bounds().size.width >= 535. {
                check(
                    map.hits.iter().any(|hit| {
                        hit.action == Action::Quit(host.clone(), TEST.into())
                            && map
                                .hit(p(hit.rect.cx(), hit.rect.cy()))
                                .is_some_and(|top| top.action == hit.action)
                    }),
                    "missing or obscured viewer quit action",
                )?;
            }
            jobs.push((handle, host.clone()));
        }
        jobs.sort();
        Ok(jobs)
    })?;
    let isolated = std::env::args().nth(3).as_deref() == Some("--quit-isolated");
    for (i, (handle, host)) in jobs.into_iter().enumerate() {
        inspect(move |a| -> io::Result<()> {
            let owner = if i % 2 == 0 { handle } else { 0 };
            let v = a
                .viewers
                .get(&handle)
                .ok_or_else(|| invalid("missing viewer"))?;
            check(
                v.stream.host == host
                    && v.stream.target.as_ref().is_some_and(|row| {
                        row.app == TEST && row.title.starts_with("Myness Test ")
                    }),
                "target changed during exercise",
            )?;
            a.request_quit(owner, &host, TEST);
            check(a.is_quitting(&host, TEST), "no active quit request")?;
            let active = a.quitting.len();
            a.request_quit(0, &host, TEST);
            check(a.quitting.len() == active, "duplicate quit")
        })?;
        if isolated {
            until(
                14.,
                "expected exactly the selected copy to quit",
                move || {
                    inspect(move |a| {
                        a.quitting.is_empty()
                            && !a.viewers.contains_key(&handle)
                            && a.viewers.len() == n - i - 1
                            && a.viewers
                                .values()
                                .all(|v| v.stream.ready && v.stream.reason.is_empty())
                            && participants(a)
                                .iter()
                                .filter(|&&slot| {
                                    a.hosts[slot].windows.iter().any(|w| w.app == TEST)
                                })
                                .count()
                                == n - i - 1
                    })
                },
            )?;
            println!("Quit #{} · {} other copies still live", i + 1, n - i - 1);
        }
    }
    until(
        14.,
        "expected closed fixture viewers and refreshed catalog",
        || {
            inspect(|a| {
                a.quitting.is_empty()
                    && a.viewers.is_empty()
                    && participants(a).iter().all(|&i| {
                        let h = &a.hosts[i];
                        h.windows.iter().all(|w| w.app != TEST)
                            && h.app(TEST).is_some_and(|item| !item.active)
                    })
            })
        },
    )?;
    println!("{n} fixture apps quit · library and viewer · cancellation, duplicate guard and cleanup passed in {} ms",start.elapsed().as_millis());
    Ok(())
}
