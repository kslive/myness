//! Deterministic offscreen designs, generated from standard macOS app icons.
//! Does not read the user's profile, start discovery or capture any screen.
use crate::*;
use objc2_app_kit::NSWorkspace;

pub fn data(app: &mut Client) {
    let ws = NSWorkspace::sharedWorkspace();
    for (i, (kind, title)) in [("book", "Air"), ("book", "Pro"), ("mini", "Mini")]
        .into_iter()
        .enumerate()
    {
        let mut h = Host::new(Peer::paired(format!("example-{i}"), title, kind));
        h.preview = true;
        h.loading = false;
        h.rights = Permissions {
            capture: true,
            control: true,
        };
        h.version = if i == 0 { "2.0.1" } else { BUILD }.to_string();
        app.hosts.push(h);
    }
    for (group,apps) in [
        (0,"Finder|Safari|Notes|Mail|Calendar|Reminders|Contacts|Books|TextEdit|Stickies"),
        (1,"Messages|FaceTime|Freeform"),
        (3,"Utilities/Terminal|Script Editor|Shortcuts|Utilities/Activity Monitor"),
        (4,"Photos|Preview|Font Book"),
        (5,"Music|QuickTime Player|Podcasts|TV|VoiceMemos"),
        (6,"Calculator|System Settings|Maps|Clock|Home|Weather|Utilities/Keychain Access|Utilities/Disk Utility")
    ]{
        for item in apps.split('|'){
            let name=item.split('/').next_back().unwrap_or_default();
            let path=match item{
                "Finder"=>"/System/Library/CoreServices/Finder.app".to_string(),
                "Safari"=>"/Applications/Safari.app".to_string(),
                "Script Editor"=>"/System/Applications/Utilities/Script Editor.app".to_string(),
                _=>format!("/System/Applications/{item}.app"),
            };
            let icon=ws.iconForFile(&ns(&path));
            let ic:R=Retained::into_super(icon).into();
            app.icons.insert(name.to_owned(),ic);
            let active=matches!(name,"Safari"|"Finder"|"Messages"|"Photos"|"Terminal"|"Music"|"Mail");
            let h=&mut app.hosts[0];
            let bid=if name=="Finder"{"com.apple.finder"}else{name};
            h.catalog.push(App{id:bid.into(),name:name.into(),active,icon_key:name.into(),category:group});
            if active{
                let n=if name=="Safari"{3}else{1};
                for _ in 0..n{h.windows.push(Window{app:bid.into(),..Default::default()})}
            }
        }
    }
}
pub fn preview(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let _ = application();
    gui::appearance();
    for (name, width, height, mode, list) in [
        ("library", 1136., 657., Mode::Library, false),
        ("list", 814., 518., Mode::Library, true),
        ("screens", 1274., 623., Mode::Screens, false),
        ("devices", 980., 726., Mode::Devices, false),
        ("settings", 980., 719., Mode::Settings, false),
        ("quality", 980., 719., Mode::Quality, false),
        ("empty", 968., 696., Mode::Devices, false),
    ] {
        let mut app = Client::setup(s(width, height), true)?;
        if name != "empty" {
            data(&mut app);
        }
        app.mode = mode;
        app.prefs.list = list;
        let view = app.main.view.clone();
        let win = app.main.win.clone();
        CLIENT.with(|c| c.replace(Some(app)));
        snapshot(&view, &dir.join(format!("{name}.png")))?;
        CLIENT.with(|c| c.borrow_mut().take());
        win.setDelegate(None);
        win.close();
        TASKS.with(|q| q.borrow_mut().clear());
    }
    Ok(())
}
