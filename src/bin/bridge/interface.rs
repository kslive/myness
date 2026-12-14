//! Visible menu-extra and a compact, request-on-first-open setup panel.
use crate::server::Hub;
use myness::{apple::*, paint::*, peers::*, update::Role, *};
use objc2::{
    class, define_class, msg_send, rc::Retained, runtime::ProtocolObject, sel, MainThreadMarker,
    MainThreadOnly,
};
use objc2_app_kit::*;
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol};
use std::{
    cell::OnceCell,
    path::Path,
    sync::{atomic::Ordering::*, Arc, OnceLock},
    time::Duration,
};
static HUB: OnceLock<Arc<Hub>> = OnceLock::new();
thread_local! {static PANEL:OnceCell<Retained<NSWindow>>=const{OnceCell::new()};
    static STATUS:OnceCell<Retained<NSStatusItem>>=const{OnceCell::new()};
    static LOGO:std::cell::Cell<u64>=const{std::cell::Cell::new(0)};
    static NEXT_DRAW:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static LOGIN:motion::Glide=motion::Glide::default();
    static ONBOARDING:std::cell::Cell<Option<u64>>=const{std::cell::Cell::new(None)};
    static PREVIEW:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
}
#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}
pub use myness::permission::permission;
fn hub() -> &'static Arc<Hub> {
    HUB.get().unwrap()
}
fn login(change: bool) -> bool {
    unsafe {
        let service: R = msg_send![class!(SMAppService), mainAppService];
        let status: isize = msg_send![&*service, status];
        if change {
            if status == 2 {
                let _: () = msg_send![class!(SMAppService), openSystemSettingsLoginItems];
            } else {
                let mut err = nil();
                let ok: bool = if status == 1 {
                    msg_send![&*service,unregisterAndReturnError:&mut err as *mut P]
                } else {
                    msg_send![&*service,registerAndReturnError:&mut err as *mut P]
                };
                if !ok {
                    let _: () = msg_send![class!(SMAppService), openSystemSettingsLoginItems];
                }
            }
        }
        let status: isize = msg_send![&*service, status];
        status == 1
    }
}
fn title_style(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    unsafe {
        let look: R =
            msg_send![class!(NSAppearance),appearanceNamed:&*ns("NSAppearanceNameDarkAqua")];
        let _: () = msg_send![&*app,setAppearance:&*look];
    }
}
pub fn approve(code: &str) -> bool {
    NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).activate();
    pair_confirm(code, true)
}
fn top_button(rect: Rect, title: &str, light: bool) {
    fill(rect, 9., if light { 0xe8edfa } else { 0x23252b });
    border(rect, 9., 0xffffff, 0.07, 0.7);
    text(
        title,
        rect,
        12.5,
        SEMI,
        if light { 0x171820 } else { 0xe4e7ed },
        CENTER,
    )
}
fn request_frame() {
    if NEXT_DRAW.with(|v| v.replace(true)) {
        return;
    }
    let when = dispatch2::DispatchTime::try_from(Duration::from_millis(16)).unwrap();
    let result = dispatch2::DispatchQueue::main().after(when, || {
        NEXT_DRAW.with(|v| v.set(false));
        PANEL.with(|w| {
            if let Some(win) = w.get().filter(|w| w.isVisible() && !w.isMiniaturized()) {
                if let Some(view) = win.contentView() {
                    if LOGIN.with(|a| a.busy(now_us())) {
                        view.setNeedsDisplay(true)
                    } else {
                        view.setNeedsDisplayInRect(r(185., 26., 75., 68.))
                    }
                }
            }
        });
    });
    if result.is_err() {
        NEXT_DRAW.with(|v| v.set(false))
    }
}
fn motion_allowed() -> bool {
    !PREVIEW.with(|x| x.get())
        && !unsafe {
            let reduced: bool = msg_send![
                &*NSWorkspace::sharedWorkspace(),
                accessibilityDisplayShouldReduceMotion
            ];
            reduced
        }
}
fn draw_logo() {
    fill(r(0., 0., 444., 492.), 0., BG);
    glow(220., 12., 205., 0x8c74fa, 0.12);
    let at = LOGO.with(|a| a.get());
    let phase = if at == 0 || !motion_allowed() {
        1.
    } else {
        (now_us().saturating_sub(at) as f64 / 785000.).min(1.)
    };
    brand(r(195., 33., 54., 54.), phase);
    if phase < 1. {
        request_frame()
    }
}
fn draw() {
    let mock = PREVIEW.with(|x| x.get());
    let rights = if mock {
        Permissions {
            capture: true,
            control: true,
        }
    } else {
        access()
    };
    let trusted = if mock {
        1
    } else {
        load_peers(&bridge_store()).unwrap_or_default().len()
    };
    let enabled = mock || hub().accepting.load(Acquire);
    let secs = if mock {
        0
    } else {
        hub()
            .pair_until
            .load(Acquire)
            .saturating_sub(now_us())
            .div_ceil(1_000_000)
    };
    let ready = rights.capture && rights.control;
    draw_logo();
    text(
        "Myness Bridge",
        r(20., 96., 404., 32.),
        24.,
        BOLD,
        WHITE,
        CENTER,
    );
    let subtitle = if !enabled {
        t!("Connections paused", "Подключения приостановлены")
    } else if !ready {
        t!("Allow access to this Mac", "Разреши доступ к этому Маку")
    } else if secs > 0 {
        t!("Ready to pair a new Mac", "Можно подключить новый Mac")
    } else if trusted == 0 {
        t!("Ready to pair", "Готов к первому подключению")
    } else {
        t!(
            "Available on the local network",
            "Доступен в локальной сети"
        )
    };
    let tx = width(subtitle, 13., MED);
    let c = if !enabled || !ready { AMBER } else { GO };
    dot(222. - tx / 2. - 5., 146., 3., c);
    text(subtitle, r(16., 134., 424., 24.), 13., MED, c, CENTER);
    let login_on = mock || login(false);
    fill(r(24., 185., 396., 159.), 15., 0x17181c);
    border(r(24., 185., 396., 159.), 15., 0xffffff, 0.08, 0.8);
    for (i, (icon, title, on)) in [
        (
            "rectangle.on.rectangle",
            t!("Screen & System Audio", "Экран и системный звук"),
            rights.capture,
        ),
        (
            "cursorarrow.motionlines",
            t!("Control", "Управление"),
            rights.control,
        ),
        ("power", t!("Open at Login", "Запуск при входе"), login_on),
    ]
    .iter()
    .enumerate()
    {
        let y = 185. + i as f64 * 53.;
        if i > 0 {
            line(p(70., y), p(404., y), 0xffffff, 0.08, 0.7)
        }
        symbol(icon, r(41., y + 17., 19., 19.), 0xb0b5c3);
        text(title, r(72., y + 10., 210., 33.), 13.5, MED, WHITE, LEFT);
        if i == 2 {
            LOGIN.with(|a| {
                let now = now_us();
                let value = a.to(u8::from(*on) as f64, now, motion_allowed());
                motion::toggle(p(385., y + 26.5), value, 0.);
                if a.busy(now) {
                    request_frame()
                }
            });
        } else if *on {
            symbol("checkmark.circle", r(383., y + 17., 19., 19.), GO)
        } else {
            top_button(r(297., y + 11., 107., 31.), t!("Allow", "Разрешить"), false)
        }
    }
    let status = if secs > 0 {
        tf!(
            "Waiting for a new Mac   {}:{:02}",
            "Ожидание нового Мака   {}:{:02}",
            secs / 60,
            secs % 60
        )
    } else {
        tf!(
            "Trusted devices   ·   {trusted}",
            "Доверенные устройства   ·   {trusted}"
        )
    };
    text(&status, r(28., 359., 255., 26.), 12.5, NORMAL, MUTED, LEFT);
    if trusted > 0 {
        text(
            t!("Manage…", "Управлять…"),
            r(285., 359., 131., 26.),
            12.5,
            MED,
            ICE,
            RIGHT,
        )
    }
    top_button(
        r(24., 403., 396., 42.),
        if !enabled {
            t!("Resume Access", "Возобновить доступ")
        } else if secs > 0 {
            t!("Stop pairing", "Закрыть подключение новых устройств")
        } else {
            t!("Pair New Mac", "Подключить новый Mac")
        },
        true,
    );
    text(
        t!(
            "Access requires confirmation",
            "Доступ только после подтверждения"
        ),
        r(22., 453., 400., 24.),
        11.5,
        NORMAL,
        LOW,
        CENTER,
    );
}
fn prompt_remove() {
    let list = load_peers(&bridge_store()).unwrap_or_default();
    if list.is_empty() {
        return;
    }
    let mut names: Vec<_> = list
        .iter()
        .map(|p| tf!("Revoke · {}", "Отозвать · {}", p.label))
        .collect();
    names.insert(0, t!("Cancel", "Отмена").into());
    let selections: Vec<_> = names.iter().map(|s| s.as_str()).collect();
    let result=alert(t!("Trusted Computers","Доверенные компьютеры"),t!("Revoking access ends current sessions. Reconnecting will require confirmation.","При отзыве доступа текущие подключения завершатся. Для повторного доступа потребуется подтверждение."),&selections);
    if result > 0 {
        if let Some(peer) = list.get((result - 1) as usize) {
            if forget(&bridge_store(), &peer.key).is_ok() {
                hub().disconnect();
            }
        }
    }
}
fn activate(show: bool) {
    ONBOARDING.with(|state| state.set((!show).then_some(0)));
    LOGO.with(|at| at.set(now_us().max(1)));
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    PANEL.with(|w| {
        if let Some(window) = w.get() {
            if show {
                app.activate();
                window.makeKeyAndOrderFront(None)
            } else {
                window.orderFront(None)
            }
            if let Some(view) = window.contentView() {
                view.setNeedsDisplay(true)
            }
        }
    });
}
fn clicked(at: Point) {
    if at.y >= 185. && at.y < 344. {
        match ((at.y - 185.) / 53.) as u8 {
            0 => permission(false),
            1 => permission(true),
            _ => {
                login(true);
            }
        }
    } else if at.y >= 359. && at.y < 390. {
        prompt_remove()
    } else if r(24., 403., 396., 42.).contains_pt(at) {
        if !hub().accepting.swap(true, AcqRel) {
            hub().arm();
        } else if hub().open() {
            hub().pair_until.store(0, Release)
        } else {
            hub().arm()
        }
    }
}
define_class!(
    #[unsafe(super=NSView)]
    #[thread_kind=MainThreadOnly]
    struct Panel;
    unsafe impl NSObjectProtocol for Panel{}
    impl Panel{
        #[unsafe(method(isFlipped))]
        fn flipped(&self)->bool{true}
        #[unsafe(method(drawRect:))]
        fn draw_view(&self,area:Rect){if area.bottom()<=95.{draw_logo()}else{draw()}}
        #[unsafe(method(mouseDown:))]
        fn click(&self,event:&NSEvent){
            let point=self.convertPoint_fromView(event.locationInWindow(),None);
            if point.y<178.{if let Some(w)=self.window(){w.performWindowDragWithEvent(event)}}
            else{clicked(point);self.setNeedsDisplay(true)}
        }
        #[unsafe(method(resetCursorRects))]
        fn cursors(&self){for rect in [r(24.,185.,396.,159.),r(285.,359.,131.,26.),r(24.,403.,396.,42.)]{self.addCursorRect_cursor(rect,&NSCursor::pointingHandCursor())}}
    }
);
fn panel(mtm: MainThreadMarker) -> Retained<NSWindow> {
    let win = window(mtm, "Myness Bridge", 444., 492., true, false);
    let v: Retained<Panel> =
        unsafe { msg_send![Panel::alloc(mtm),initWithFrame:r(0.,0.,444.,492.)] };
    win.setContentView(Some(&v));
    win
}
pub fn preview(to: &Path) {
    let mtm = MainThreadMarker::new().unwrap();
    PREVIEW.with(|m| m.set(true));
    let _ = NSApplication::sharedApplication(mtm);
    title_style(mtm);
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    let menu = build_menu(&delegate);
    assert_eq!(menu.numberOfItems(), 10);
    assert_eq!(menu.itemAtIndex(4).unwrap().tag(), 3);
    let lang = menu.itemAtIndex(7).unwrap();
    assert_eq!(lang.title().to_string(), t!("Language", "Язык"));
    let sub = lang.submenu().unwrap();
    assert_eq!(sub.numberOfItems(), 3);
    for (i, option) in i18n::OPTIONS.into_iter().enumerate() {
        let item = sub.itemAtIndex(i as isize).unwrap();
        assert_eq!(item.title().to_string(), option.label());
        assert_eq!(item.tag(), 10 + i as isize);
        assert_eq!(item.state() == 1, option == i18n::current());
    }
    let w = panel(mtm);
    snapshot(&w.contentView().unwrap(), to).unwrap();
}
fn update_panel() {
    PANEL.with(|cell| {
        if let Some(w) = cell.get() {
            if w.isVisible() {
                let finished = ONBOARDING.with(|state| {
                    let Some(at) = state.get() else { return false };
                    let rights = access();
                    if !rights.capture
                        || !rights.control
                        || hub().clients.lock().unwrap().is_empty()
                    {
                        state.set(Some(0));
                        return false;
                    }
                    if at == 0 {
                        state.set(Some(now_us()));
                        return false;
                    }
                    if now_us().saturating_sub(at) < 1_500_000 {
                        return false;
                    }
                    state.set(None);
                    true
                });
                if finished {
                    w.orderOut(None)
                } else if let Some(v) = w.contentView() {
                    v.setNeedsDisplay(true)
                }
            }
        }
    });
    STATUS.with(|cell| {
        if let Some(item) = cell.get() {
            if let Some(menu) = item.menu(MainThreadMarker::new().unwrap()) {
                let count = hub().clients.lock().unwrap().len();
                if let Some(line) = menu.itemAtIndex(0) {
                    line.setTitle(&ns(&tf!(
                        "Myness Bridge   ·   Sessions {count}",
                        "Myness Bridge   ·   сеансов {count}"
                    )))
                }
                if let Some(line) = menu.itemAtIndex(4) {
                    line.setTitle(&ns(if hub().accepting.load(Acquire) {
                        t!("Pause Access", "Приостановить доступ")
                    } else {
                        t!("Resume Access", "Возобновить доступ")
                    }))
                }
            }
        }
    });
}
fn updates() {
    if let Some(ver) = update::pending(Role::Bridge) {
        if alert(
            t!("Update ready", "Обновление готово"),
            &tf!(
                "Version {ver} will install on quit. Restarting will interrupt connections.",
                "Версия {ver} установится при выходе. При перезапуске соединения прервутся."
            ),
            &[t!("Later", "Позже"), t!("Restart", "Перезапустить")],
        ) == 1
        {
            hub().updating.store(true, Release);
            NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).terminate(None)
        }
    } else if update::enabled() {
        std::thread::spawn(|| {
            let message = match update::check(Role::Bridge, true) {
                Ok(Some(v)) => tf!(
                    "Version {v} will install on quit",
                    "Версия {v} установится при выходе"
                ),
                Ok(None) => t!("You’re up to date", "Установлена последняя версия").into(),
                Err(e) => e.to_string(),
            };
            main_sync(move || {
                alert(
                    "Myness Bridge",
                    &i18n::message(&message),
                    &[t!("OK", "Хорошо")],
                );
            });
        });
    } else {
        alert(
            "Myness Bridge",
            &tf!(
                "Version {BUILD} · local build without an update channel",
                "Версия {BUILD} · локальная сборка без канала обновлений"
            ),
            &[t!("OK", "Хорошо")],
        );
    }
}
fn build_menu(delegate: &Delegate) -> Retained<NSMenu> {
    let mtm = MainThreadMarker::new().unwrap();
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for (i, title) in [
        "Myness Bridge",
        t!("Settings…", "Настройки…"),
        t!("Pair New Mac", "Подключить новый Mac"),
        t!("Pause Access", "Приостановить доступ"),
        t!("Updates…", "Обновления…"),
        t!("Quit Myness Bridge", "Завершить Myness Bridge"),
    ]
    .iter()
    .enumerate()
    {
        if i == 5 {
            let lang = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &ns(t!("Language", "Язык")),
                    None,
                    &ns(""),
                )
            };
            let sub = NSMenu::new(mtm);
            sub.setAutoenablesItems(false);
            for (index, choice) in i18n::OPTIONS.into_iter().enumerate() {
                let item = unsafe {
                    sub.addItemWithTitle_action_keyEquivalent(
                        &ns(choice.label()),
                        Some(sel!(choose:)),
                        &ns(""),
                    )
                };
                item.setTag(10 + index as isize);
                item.setState(if choice == i18n::current() { 1 } else { 0 });
                unsafe { item.setTarget(Some(delegate)) };
            }
            lang.setSubmenu(Some(&sub))
        }
        if i == 1 || i == 4 || i == 5 {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        unsafe {
            let entry = menu.addItemWithTitle_action_keyEquivalent(
                &ns(title),
                Some(sel!(choose:)),
                &ns(""),
            );
            entry.setTag(i as isize);
            entry.setTarget(Some(delegate));
            entry.setEnabled(i != 0);
        }
    }

    menu
}
define_class!(
    #[unsafe(super=NSObject)]
    #[thread_kind=MainThreadOnly]
    struct Delegate;
    unsafe impl NSObjectProtocol for Delegate{}
    unsafe impl NSApplicationDelegate for Delegate{
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn start(&self,_:&NSNotification){
            motion::install_waker(request_frame);
            let mtm=self.mtm();let item=NSStatusBar::systemStatusBar().statusItemWithLength(-2.);
            if let Some(btn)=item.button(mtm){
                let img=NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns("rectangle.connected.to.line.below"),Some(&ns("Myness Bridge")));
                if let Some(img)=img{img.setTemplate(true);btn.setImage(Some(&img))}else{btn.setTitle(&ns("M"))}
                btn.setToolTip(Some(&ns("Myness Bridge")));
            }
            let menu=build_menu(self);
            item.setMenu(Some(&menu));STATUS.with(|s|{let _=s.set(item);});
            PANEL.with(|cell|{let _=cell.set(panel(mtm));});
            let h=hub().clone();std::thread::spawn(move||h.run());
            let first=!bridge_store().join("setup-v1").exists();
            let already=access();
            if first{
                let _=atomic(&bridge_store().join("setup-v1"),b"1");
                if !login(false){login(true);}
                if load_peers(&bridge_store()).is_ok_and(|v|v.is_empty()){hub().arm()}
                activate(false);
            }
            update::ready(Role::Bridge);
            myness::permission::check_install(Role::Bridge, !first, ||hub().accepting.load(Acquire));
            std::thread::spawn(move||{
                if first{
                    std::thread::sleep(Duration::from_millis(650));
                    if !already.capture{main_sync(||permission(false))}
                    std::thread::sleep(Duration::from_millis(1500));
                    if !already.control{main_sync(||permission(true))}
                }
                let mut tick=0;
                loop{
                    main_sync(update_panel);
                    if tick%21600==0&&update::enabled(){std::thread::spawn(||{let _=update::check(Role::Bridge,false);});}
                    tick+=1;std::thread::sleep(Duration::from_secs(1));
                }
            });
        }
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopened(&self,_:&NSApplication,_:bool)->bool{activate(true);false}
        #[unsafe(method(applicationWillTerminate:))]
        fn app_end(&self,_:&NSNotification){
            myness::permission::record_on_quit(Role::Bridge);
            hub().disconnect();
            update::on_quit(Role::Bridge,hub().updating.load(Acquire));
        }
    }
    impl Delegate{
        #[unsafe(method(choose:))]
        fn choose(&self,sender:&NSMenuItem){
            match sender.tag(){
                10..=12=>{
                    let selected=i18n::OPTIONS[(sender.tag()-10)as usize];
                    if i18n::change(&bridge_store(),selected).is_ok(){
                        STATUS.with(|cell|if let Some(item)=cell.get(){item.setMenu(Some(&build_menu(self)))});
                    }else{alert("Myness Bridge",t!("Couldn’t save settings","Не удалось сохранить настройки"),&[t!("OK","Хорошо")]);}
                }
                1=>activate(true),2=>{hub().accepting.store(true,Release);hub().arm();activate(true)},
               3=>{if hub().accepting.fetch_xor(true,AcqRel){hub().disconnect();}},
               4=>updates(),5=>NSApplication::sharedApplication(self.mtm()).terminate(None),_=>{}}
            update_panel()
        }
    }
);
pub fn run(state: Arc<Hub>) {
    let _ = HUB.set(state);
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    title_style(mtm);
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run()
}
