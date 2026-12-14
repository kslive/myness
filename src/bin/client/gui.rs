//! Native windows, responders and menus. A logical handle, not a row number,
//! associates each delegate with its stream for the whole window lifetime.
use crate::{widgets::*, *};
use objc2::{
    class, define_class, msg_send,
    rc::Retained,
    runtime::{ProtocolObject, Sel},
    sel, DefinedClass, MainThreadOnly,
};
use objc2_app_kit::*;
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol};
use std::{cell::RefCell, path::PathBuf, time::Duration};
pub enum Task {
    Action(u64, Action, Point),
    Focus(u64, bool),
    Resize(u64, bool),
    Transition(u64, bool),
    Closed(u64),
    Visibility(bool),
    Presented(u64),
    Dropped(u64, PathBuf),
    Reopen,
    Power(bool),
}
pub struct Stage {
    pub win: Retained<NSWindow>,
    pub view: Retained<Scene>,
    pub map: RefCell<Regions>,
    pub motion: Motion,
}
impl Stage {
    pub fn new(handle: u64, title: &str, size: Size) -> Self {
        let mtm = marker();
        let win = window(mtm, title, size.width, size.height, true, true);
        let view: Retained<Scene> = unsafe {
            let a = Scene::alloc(mtm).set_ivars(handle);
            msg_send![super(a),initWithFrame:r(0.,0.,size.width,size.height)]
        };
        win.setContentMinSize(if handle == 0 {
            s(814., 517.)
        } else {
            s(420., 265.)
        });
        view.setWantsLayer(true);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);
        win.setContentView(Some(&view));
        win.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        win.makeFirstResponder(Some(&view));
        if handle != 0 {
            view.registerForDraggedTypes(&NSArray::from_slice(&[unsafe {
                NSPasteboardTypeFileURL
            }]));
        }
        let this = Self {
            win,
            view,
            map: Default::default(),
            motion: Default::default(),
        };
        this.motion.opened.set(now_us().max(1));
        if handle == 0 {
            this.motion.signal()
        }
        this
    }
    pub fn dirty(&self) {
        self.view.setNeedsDisplay(true)
    }
    pub fn full(&self) -> bool {
        self.win.styleMask().contains(NSWindowStyleMask::FullScreen)
    }
    pub fn over(&self, pos: Point) {
        self.motion.point.set(pos);
        let hit = self.map.borrow().hit(pos);
        if self.motion.hover(hit.as_ref().map(|h| h.action.clone())) {
            wake();
            self.view.setToolTip(hit.map(|h| ns(&h.label)).as_deref());
            self.dirty();
        }
    }
    pub fn visible(&self) -> bool {
        self.win.isVisible() && !self.win.isMiniaturized()
    }
}
pub fn search_field(parent: &NSView) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(NSTextField::alloc(marker()), r(0., 0., 100., 20.));
    field.setBordered(false);
    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setEditable(true);
    field.setSelectable(true);
    field.setUsesSingleLineMode(true);
    field.setFocusRingType(NSFocusRingType::None);
    field.setTextColor(Some(&color(WHITE, 1.)));
    field.setFont(Some(&NSFont::systemFontOfSize(13.)));
    unsafe {
        field.setTarget(Some(parent));
        field.setAction(Some(sel!(searchSubmit:)));
    }
    field.setHidden(true);
    parent.addSubview(&field);
    field
}
impl Client {
    pub fn redraw(&mut self, handle: u64, area: Rect) {
        let Some(stage) = self.stage(handle) else {
            return;
        };
        let animate = !self.prefs.quiet && self.system_motion && !self.preview;
        if handle == 0 && area == draw::logo_bounds(stage.full()) {
            draw::logo(stage.full(), &stage.motion, now_us(), animate);
            return;
        }
        let mut v = Canvas::new(stage.view.bounds(), &stage.motion, animate);
        if handle == 0 {
            draw::main(self, &mut v)
        } else if let Some(viewer) = self.viewers.get(&handle) {
            draw::viewer(self, viewer, &mut v)
        }
        let regions = v.map;
        if handle == 0 {
            let has_search = regions.search.size.width > 0.;
            if self.search.isHidden() == has_search {
                self.search.setHidden(!has_search)
            }
            if has_search && self.search.frame() != regions.search {
                self.search.setFrame(regions.search)
            }
            let old = (self.scroll, self.side_scroll);
            self.scroll = self.scroll.clamp(0., regions.max_scroll);
            if self.mode == Mode::Library {
                self.side_scroll = self.side_scroll.clamp(0., regions.max_side);
            }
            if old != (self.scroll, self.side_scroll) {
                self.main.dirty()
            }
            for (id, s) in &mut self.screens {
                if let Some((_, box_)) = regions
                    .screens
                    .iter()
                    .find(|(i, _)| self.hosts.get(*i).is_some_and(|h| &h.id == id))
                {
                    s.place(*box_, 10.);
                } else {
                    s.hide()
                }
            }
        } else if let Some(viewer) = self.viewers.get_mut(&handle) {
            let reflow = self.prefs.fit_window && viewer.reflow();
            viewer
                .stream
                .layout(regions.display, 0., reflow, regions.cover);
        }
        if let Some(stage) = self.stage(handle) {
            let changed = {
                let old = stage.map.borrow();
                old.hits.len() != regions.hits.len()
                    || old
                        .hits
                        .iter()
                        .zip(&regions.hits)
                        .any(|(a, b)| a.rect != b.rect)
            };
            stage.map.replace(regions);
            if changed {
                stage.win.invalidateCursorRectsForView(&stage.view);
            }
        }
    }
}
thread_local! {
    static MENU:RefCell<Vec<Action>>=const{RefCell::new(Vec::new())};

}
pub fn menu(stage: &Stage, pt: Point, entries: Vec<(String, Action)>) {
    let m = NSMenu::new(marker());
    m.setAutoenablesItems(false);
    let mut actions = vec![];
    for (name, action) in entries {
        if name.is_empty() {
            m.addItem(&NSMenuItem::separatorItem(marker()));
            continue;
        }
        let item = unsafe {
            m.addItemWithTitle_action_keyEquivalent(&ns(&name), Some(sel!(choose:)), &ns(""))
        };
        item.setEnabled(true);
        item.setTag(actions.len() as isize);
        unsafe {
            item.setTarget(Some(&stage.view));
        }
        actions.push(action)
    }
    MENU.with(|s| s.replace(actions));
    m.popUpMenuPositioningItem_atLocation_inView(None, pt, Some(&stage.view));
    MENU.with(|s| s.borrow_mut().clear());
    stage.over(p(-1., -1.));
}
impl Scene {
    pub fn handle(&self) -> u64 {
        *self.ivars()
    }
    // WindowServer can repeatedly replay a live resize of an occluded
    // window to its old bounds while changing Spaces or blanking a display.
    // Keep its video layer sized, but don't push that animation to the peer.
    fn visible_for_drag(&self) -> bool {
        self.window().is_some_and(|win| {
            !win.isMiniaturized()
                && win
                    .occlusionState()
                    .contains(NSWindowOcclusionState::Visible)
        })
    }
    fn pointer(&self, e: &NSEvent, kind: u8) {
        let handle = self.handle();
        let pt = self.convertPoint_fromView(e.locationInWindow(), None);
        if kind == key::DOWN {
            if let Some(w) = self.window() {
                w.makeFirstResponder(Some(self));
            }
        }
        let drag = client(|a| a.pointer(handle, pt, e, kind)).unwrap_or_default();
        if drag && kind == key::DOWN {
            if let Some(win) = self.window() {
                win.performWindowDragWithEvent(e)
            }
        }
    }
}
define_class!(
    #[unsafe(super=NSView)]
    #[thread_kind=MainThreadOnly]
    #[ivars=u64]
    pub struct Scene;
    unsafe impl NSObjectProtocol for Scene{}
    unsafe impl NSWindowDelegate for Scene{
        #[unsafe(method(windowWillClose:))]
        fn closing(&self,_:&NSNotification){
            if self.handle()!=0 && !self.visible_for_drag() {
                if let Some(win)=self.window() {
                    win.setAnimationBehavior(NSWindowAnimationBehavior::None);
                }
            }
            enqueue(Task::Closed(self.handle()))
        }
        #[unsafe(method(windowDidBecomeKey:))]
        fn got_key(&self,_:&NSNotification){enqueue(Task::Focus(self.handle(),true))}
        #[unsafe(method(windowDidResignKey:))]
        fn lost_key(&self,_:&NSNotification){enqueue(Task::Focus(self.handle(),false))}
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn occlusion(&self,_:&NSNotification){
            let id=self.handle();
            if id!=0 && self.visible_for_drag() { enqueue(Task::Presented(id)) }
        }
        #[unsafe(method(windowDidEndLiveResize:))]
        fn resized(&self,_:&NSNotification){
            if self.visible_for_drag(){enqueue(Task::Resize(self.handle(),true))}
        }
        #[unsafe(method(windowWillEnterFullScreen:))]
        fn start_full(&self,_:&NSNotification){enqueue(Task::Transition(self.handle(),true))}
        #[unsafe(method(windowWillExitFullScreen:))]
        fn end_full(&self,_:&NSNotification){enqueue(Task::Transition(self.handle(),true))}
        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter(&self,_:&NSNotification){enqueue(Task::Transition(self.handle(),false))}
        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit(&self,_:&NSNotification){enqueue(Task::Transition(self.handle(),false))}
        #[unsafe(method(windowDidResize:))]
        fn resized_live(&self,_:&NSNotification){
            self.setNeedsDisplay(true);
            let id=self.handle();if id==0{return}
            let publish = !self.inLiveResize() || self.visible_for_drag();
            if client(|app|{
                if let Some(v)=app.viewers.get_mut(&id){
                    let size=self.bounds().size;
                    if !publish && app.prefs.fit_window {
                        v.sizing.obscured();
                    } else if app.prefs.fit_window && !app.sleeping {
                        v.sized(false);
                        if self.inLiveResize(){v.sync_size(now_us())}
                    }
                    let top=if v.stage.full(){0.}else{draw::VIEW_BAR};
                    let reflow=app.prefs.fit_window&&v.reflow();
                    v.stream.layout(r(0.,top,size.width,(size.height-top).max(0.)),0.,reflow,v.stage.map.borrow().cover)
                }
            }).is_none() && publish {enqueue(Task::Resize(id,false))}
        }
    }
    unsafe impl NSDraggingDestination for Scene{
        #[unsafe(method(draggingEntered:))]
        fn drag(&self,_:&ProtocolObject<dyn NSDraggingInfo>)->NSDragOperation{
            if self.handle()!=0{NSDragOperation::Copy}else{NSDragOperation::None}
        }
        #[unsafe(method(performDragOperation:))]
        fn drop_file(&self,sender:&ProtocolObject<dyn NSDraggingInfo>)->bool{
            if let Ok(clipboard::Item::File(path))=clipboard::read_from(&sender.draggingPasteboard()){
                enqueue(Task::Dropped(self.handle(),path));true
            }else{false}
        }
    }
    impl Scene{
        #[unsafe(method(isFlipped))]fn flipped(&self)->bool{true}
        #[unsafe(method(isOpaque))]fn opaque(&self)->bool{true}
        #[unsafe(method(acceptsFirstResponder))]fn accepts(&self)->bool{true}
        #[unsafe(method(acceptsFirstMouse:))]fn first(&self,_:Option<&NSEvent>)->bool{true}
        #[unsafe(method(drawRect:))]fn draw(&self,area:Rect){
            if client(|app|app.redraw(self.handle(),area)).is_none(){self.setNeedsDisplay(true)}
        }
        #[unsafe(method(mouseDown:))]fn press(&self,e:&NSEvent){self.pointer(e,key::DOWN)}
        #[unsafe(method(mouseUp:))]fn release(&self,e:&NSEvent){self.pointer(e,key::UP)}
        #[unsafe(method(rightMouseDown:))]fn right(&self,e:&NSEvent){self.pointer(e,key::DOWN)}
        #[unsafe(method(rightMouseUp:))]fn right_up(&self,e:&NSEvent){self.pointer(e,key::UP)}
        #[unsafe(method(otherMouseDown:))]fn other(&self,e:&NSEvent){self.pointer(e,key::DOWN)}
        #[unsafe(method(otherMouseUp:))]fn other_up(&self,e:&NSEvent){self.pointer(e,key::UP)}
        #[unsafe(method(mouseMoved:))]fn moved(&self,e:&NSEvent){self.pointer(e,key::MOVE)}
        #[unsafe(method(mouseDragged:))]fn dragged(&self,e:&NSEvent){self.pointer(e,key::MOVE)}
        #[unsafe(method(rightMouseDragged:))]fn right_dragged(&self,e:&NSEvent){self.pointer(e,key::MOVE)}
        #[unsafe(method(otherMouseDragged:))]fn other_dragged(&self,e:&NSEvent){self.pointer(e,key::MOVE)}
        #[unsafe(method(scrollWheel:))]fn scroll(&self,e:&NSEvent){self.pointer(e,key::SCROLL)}
        #[unsafe(method(keyDown:))]fn key_press(&self,e:&NSEvent){client(|a|a.keyboard(self.handle(),e,key::KEYDOWN,false));}
        #[unsafe(method(keyUp:))]fn key_release(&self,e:&NSEvent){client(|a|a.keyboard(self.handle(),e,key::KEYUP,false));}
        #[unsafe(method(flagsChanged:))]fn modifier(&self,e:&NSEvent){client(|a|a.keyboard(self.handle(),e,key::FLAGS,false));}
        #[unsafe(method(performKeyEquivalent:))]
        fn equiv(&self,e:&NSEvent)->bool{
            client(|a|a.keyboard(self.handle(),e,key::KEYDOWN,true)).unwrap_or_default()
        }
        #[unsafe(method(searchSubmit:))]
        fn submit(&self,_:&NSTextField){enqueue(Task::Action(self.handle(),Action::SearchSubmit,Point::default()))}
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self,_:Option<&O>){enqueue(Task::Action(self.handle(),Action::Cancel,Point::default()))}
        #[unsafe(method(choose:))]fn choose(&self,item:&NSMenuItem){
            MENU.with(|m|if let Some(action)=m.borrow().get(item.tag()as usize).cloned(){enqueue(Task::Action(self.handle(),action,Point::default()))})
        }
        #[unsafe(method(resetCursorRects))]fn cursor(&self){
            client(|a|if let Some(stage)=a.stage(self.handle()){
                for h in &stage.map.borrow().hits{self.addCursorRect_cursor(h.rect,&NSCursor::pointingHandCursor())}
            });
        }
    }
);

pub fn appearance() {
    let app = application();
    unsafe {
        let look: R =
            msg_send![class!(NSAppearance),appearanceNamed:&*ns("NSAppearanceNameDarkAqua")];
        let _: () = msg_send![&*app,setAppearance:&*look];
    }
}
/// Login items and update relaunches can start after displays went to
/// sleep. There is no initial workspace notification for that case.
fn displays_asleep() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGGetActiveDisplayList(limit: u32, ids: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayIsAsleep(id: u32) -> u32;
    }
    let mut ids = [0u32; 16];
    let mut count = 0;
    unsafe {
        if CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) != 0 || count == 0
        {
            return CGDisplayIsAsleep(CGMainDisplayID()) != 0;
        }
        ids.iter()
            .take(count as usize)
            .all(|id| CGDisplayIsAsleep(*id) != 0)
    }
}
pub fn run() {
    let app = application();
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    appearance();
    let d: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(marker()), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*d)));
    app.run();
}
/// Dispatching onto the main queue runs the close handler but can leave
/// AppKit waiting in nextEvent when the display is off. End that one event
/// cycle so AppKit releases the closed windows even if no user input follows.
/// This private application event never leaves our process.
pub fn finish_window_closes() {
    if let Some(event) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        Point::default(),
        NSEventModifierFlags::empty(),
        0., 0, None, 0, 0, 0,
    ) {
        application().postEvent_atStart(&event, false);
    }
}
pub fn start_driver() {
    myness::motion::install_waker(wake);
    std::thread::spawn(|| {
        let _ = DRIVER.set(std::thread::current());
        loop {
            let ms = main_sync(|| client(|a| a.pump()).unwrap_or(100));
            std::thread::park_timeout(Duration::from_millis(ms));
        }
    });
}
#[cfg(feature = "qa")]
pub fn setup_test_menus() -> Retained<NSObject> {
    let d: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(marker()), init] };
    // Keep the receiver of refreshLanguage alive during the test without
    // registering applicationDidFinishLaunching (it starts a second client).
    menus(&d);
    Retained::into_super(d)
}
#[cfg(feature = "qa")]
pub fn refresh_test_menus(receiver: &NSObject) {
    unsafe {
        let _: () = msg_send![receiver, refreshLanguage];
    }
}

pub fn refresh_menus() {
    if let Some(delegate) = application().delegate() {
        unsafe {
            let _: () = msg_send![&*delegate, refreshLanguage];
        }
    }
}
fn menus(d: &Delegate) {
    let bar = NSMenu::new(marker());
    let sub = |title: &str| {
        let item = NSMenuItem::new(marker());
        bar.addItem(&item);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(marker()), &ns(title));
        item.setSubmenu(Some(&menu));
        menu
    };
    let add = |m: &NSMenu, title: &str, key: &str, sel: Sel| unsafe {
        m.addItemWithTitle_action_keyEquivalent(&ns(title), Some(sel), &ns(key))
    };
    let own = |m: &NSMenu, title: &str, key: &str, tag: isize| {
        let item = add(m, title, key, sel!(action:));
        item.setTag(tag);
        unsafe { item.setTarget(Some(d)) };
    };
    let app = sub("Myness");
    own(&app, t!("Settings…", "Настройки…"), ",", 1);
    own(&app, t!("Updates…", "Обновления…"), "", 2);
    app.addItem(&NSMenuItem::separatorItem(marker()));
    add(&app, t!("Hide Myness", "Скрыть Myness"), "h", sel!(hide:));
    add(
        &app,
        t!("Quit Myness", "Выйти из Myness"),
        "q",
        sel!(terminate:),
    );
    let file = sub(t!("File", "Файл"));
    own(&file, t!("Library", "Библиотека"), "0", 3);
    own(&file, t!("Macs and Access", "Маки и доступ"), "", 4);
    own(&file, t!("Received Files", "Полученные файлы"), "", 5);
    file.addItem(&NSMenuItem::separatorItem(marker()));
    add(
        &file,
        t!("Close Window", "Закрыть окно"),
        "w",
        sel!(performClose:),
    );
    let edit = sub(t!("Edit", "Правка"));
    for (name, k, act) in [
        (t!("Undo", "Отменить"), "z", sel!(undo:)),
        (t!("Cut", "Вырезать"), "x", sel!(cut:)),
        (t!("Copy", "Копировать"), "c", sel!(copy:)),
        (t!("Paste", "Вставить"), "v", sel!(paste:)),
        (t!("Select All", "Выделить всё"), "a", sel!(selectAll:)),
    ] {
        add(&edit, name, k, act);
    }
    own(&edit, t!("Find App", "Найти приложение"), "k", 6);
    let menu = sub(t!("Window", "Окно"));
    add(
        &menu,
        t!("Minimize", "Свернуть"),
        "m",
        sel!(performMiniaturize:),
    );
    add(&menu, t!("Zoom", "Увеличить"), "", sel!(performZoom:));
    add(
        &menu,
        t!("Enter Full Screen", "На весь экран"),
        "f",
        sel!(toggleFullScreen:),
    )
    .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Control);
    menu.addItem(&NSMenuItem::separatorItem(marker()));
    add(
        &menu,
        t!("Bring All to Front", "Все окна на передний план"),
        "",
        sel!(arrangeInFront:),
    );
    application().setWindowsMenu(Some(&menu));
    application().setMainMenu(Some(&bar));
}
define_class!(
    #[unsafe(super=NSObject)]
    #[thread_kind=MainThreadOnly]
    struct Delegate;
    unsafe impl NSObjectProtocol for Delegate{}
    unsafe impl NSApplicationDelegate for Delegate{
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn start(&self,_:&NSNotification){
            menus(self);
            let center=NSWorkspace::sharedWorkspace().notificationCenter();
            unsafe{
                for name in [NSWorkspaceWillSleepNotification,NSWorkspaceScreensDidSleepNotification,NSWorkspaceSessionDidResignActiveNotification]{
                    center.addObserver_selector_name_object(self,sel!(willSleep:),Some(name),None);
                }
                for name in [NSWorkspaceDidWakeNotification,NSWorkspaceScreensDidWakeNotification,NSWorkspaceSessionDidBecomeActiveNotification]{
                    center.addObserver_selector_name_object(self,sel!(didWake:),Some(name),None);
                }
            }
            let area=NSScreen::mainScreen(marker()).map(|s|s.visibleFrame().size).unwrap_or(s(1440.,890.));
            match Client::setup(s((area.width-46.).clamp(814.,1136.),(area.height-56.).clamp(517.,764.)),false){
                Err(e)=>{alert(t!("Couldn’t start Myness","Не удалось запустить Myness"),&e.to_string(),&[t!("Close","Закрыть")]);application().terminate(None);}
                Ok(mut app)=>{
                    let w=app.main.win.clone();
                    let asleep=displays_asleep();
                    app.sleeping=asleep;
                    app.update_local(false);
                    let arg=std::env::args().nth(1);
                    if arg.as_deref()==Some("--resume-current") && !asleep {
                        app.resume_until=now_us()+12_000_000;
                    }
                    CLIENT.with(|c|c.replace(Some(app)));
                    if asleep || matches!(arg.as_deref(),Some("--resume-current"|"--background")) {
                        w.orderBack(None);
                    } else {
                        w.makeKeyAndOrderFront(None);
                        application().activate();
                    }
                    update::ready(Role::Client);
                    start_driver();

                }
            }
        }
        #[unsafe(method(applicationDidBecomeActive:))]
        fn active(&self,_:&NSNotification){
            client(|a|if a.mode==Mode::Settings {a.main.dirty()});
            if client(|a|a.sleeping)==Some(true) && !displays_asleep() {enqueue(Task::Power(true))}
        }
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self,_:&NSApplication,_:bool)->bool{
            if client(|a|a.sleeping)==Some(true) && !displays_asleep() {enqueue(Task::Power(true))}
            enqueue(Task::Reopen);
            false
        }
        #[unsafe(method(applicationDidHide:))]
        fn hidden(&self,_:&NSNotification){enqueue(Task::Visibility(false))}
        #[unsafe(method(applicationDidUnhide:))]
        fn shown(&self,_:&NSNotification){enqueue(Task::Visibility(true))}
        #[unsafe(method(applicationWillTerminate:))]
        fn stop(&self,_:&NSNotification){
            myness::permission::record_on_quit(Role::Client);
            let reopen=client(|a|{a.local.take();a.save();a.screens.clear();a.viewers.clear();a.exit_update}).unwrap_or(false);
            update::on_quit(Role::Client,reopen);
        }
    }
    impl Delegate{
        #[unsafe(method(refreshLanguage))]fn language(&self){menus(self)}
        #[unsafe(method(willSleep:))]
        fn sleep(&self,_:&NSNotification){enqueue(Task::Power(false))}
        #[unsafe(method(didWake:))]
        fn wake_up(&self,_:&NSNotification){enqueue(Task::Power(true))}
        #[unsafe(method(action:))]
        fn action(&self,item:&NSMenuItem){
            let a=match item.tag(){
                1=>Action::Mode(Mode::Settings),2=>Action::Update,3=>Action::Mode(Mode::Library),
                4=>Action::Mode(Mode::Devices),5=>Action::Inbox,_=>Action::Search
            };
            enqueue(Task::Reopen);enqueue(Task::Action(0,a,Point::default()))
        }
    }
);

pub fn rename(before: &str) -> Option<String> {
    let d = NSAlert::new(marker());
    d.setMessageText(&ns(t!("Mac name in Myness", "Имя Мака в Myness")));
    let field = NSTextField::initWithFrame(NSTextField::alloc(marker()), r(0., 0., 260., 26.));
    field.setStringValue(&ns(before));
    d.setAccessoryView(Some(&field));
    d.addButtonWithTitle(&ns(t!("Save", "Сохранить")));
    d.addButtonWithTitle(&ns(t!("Cancel", "Отмена")));
    d.window().setInitialFirstResponder(Some(&field));
    if d.runModal() != 1000 {
        return None;
    }
    let name = clean_name(&field.stringValue().to_string());
    (!name.is_empty()).then_some(name)
}
