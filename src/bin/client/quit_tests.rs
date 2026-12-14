use super::*;
use myness::{
    peers::{pin_id, Identity},
    secure, Permissions,
};
use std::{
    cell::RefCell,
    net::{TcpListener, TcpStream},
    sync::Arc,
};

const APP: &str = "org.example.editor";
fn row(pid: i32, id: u32) -> Window {
    Window {
        pid,
        id,
        app: APP.into(),
        visible: true,
        ..Default::default()
    }
}
fn plan() -> Plan {
    Plan {
        app: APP.into(),
        anchor: Some((7, 42)),
    }
}
#[test]
fn rejects_system_apps_before_connecting() {
    for id in [
        "",
        "com.apple.finder",
        "com.apple.dock",
        "com.apple.WindowManager",
        "com.apple.loginwindow",
        "com.apple.systemuiserver",
        "local.myness.bridge",
        "com.apple.SecurityAgent",
        "com.apple.accessibility.universalAccessAuthWarn",
    ] {
        let p = Plan {
            app: id.into(),
            ..plan()
        };
        assert!(run(&p, || panic!("contacted a host for a protected app")).is_err());
    }
}
#[test]
fn stale_window_never_selects_another_process() {
    for other in [
        row(7, 43),
        row(8, 42),
        row(0, 42),
        row(7, 0),
        Window {
            app: "org.example.other".into(),
            ..row(7, 42)
        },
    ] {
        assert!(plan().select(&[other]).is_err());
    }
    assert!(plan().select(&[row(8, 42), row(7, 53)]).is_err());
}
#[test]
fn windowless_or_ambiguous_copy_is_not_a_global_target() {
    let p = Plan {
        anchor: None,
        ..plan()
    };
    assert!(p.select(&[]).unwrap().is_none());
    assert!(p.select(&[row(7, 42), row(9, 43)]).is_err());
    let windows = [
        Window {
            visible: false,
            ..row(7, 2)
        },
        row(7, 3),
    ];
    assert_eq!(p.select(&windows).unwrap().unwrap().id, 3);
}

fn reply(c: &mut Channel, m: Reply) {
    Packet::json(&m).unwrap().write(&mut c.write).unwrap()
}
fn command(c: &mut Channel) -> Command {
    Packet::read(&mut c.read).unwrap().parse().unwrap()
}
fn access() -> Permissions {
    Permissions {
        capture: true,
        control: true,
    }
}
fn hello(c: &mut Channel, version: &str, permissions: Permissions) {
    reply(
        c,
        Reply::Hello {
            v: PROTOCOL,
            version: version.into(),
            access: permissions,
        },
    );
}
fn snapshot(c: &mut Channel, active: bool) {
    assert!(matches!(command(c), Command::Status));
    reply(
        c,
        Reply::Status {
            ids: if active { vec![APP.into()] } else { vec![] },
            windows: if active { vec![row(7, 42)] } else { vec![] },
            access: access(),
        },
    );
}
fn format(c: &mut Channel, w: Window) {
    reply(
        c,
        Reply::Format {
            window: w,
            w: 500,
            h: 300,
            fps: 30,
            hardware: false,
            codec: "H264".into(),
        },
    );
}
fn watch(c: &mut Channel) {
    assert!(matches!(command(c),Command::Watch{app,id:42,pid:7,..} if app==APP));
    format(c, row(7, 42));
    assert!(matches!(command(c),Command::Input{input} if input.event==key::FOCUS));
    assert!(matches!(command(c), Command::Ping { t: 1 }));
}

// Run the real client state machine against a scripted, authenticated local
// peer. No system events are posted and no saved identities are accessed.
fn exercise(p: Plan, script: fn(&mut Channel, usize)) -> io::Result<()> {
    let server = Arc::new(Identity::generate()?);
    let client = Identity::generate()?;
    let handlers = RefCell::new(Vec::new());
    let result = run(&p, || {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let socket = TcpStream::connect(listener.local_addr()?)?;
        let (peer, _) = listener.accept()?;
        let sid = Arc::clone(&server);
        let pin = client.public.clone();
        let index = handlers.borrow().len();
        assert!(index < 2, "unexpected replay");
        handlers.borrow_mut().push(thread::spawn(move || {
            let mut c = secure::server(
                peer,
                &sid,
                |key| key == pin,
                || false,
                |_, _| false,
                |_| Ok(()),
            )
            .unwrap();
            c.close
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            script(&mut c, index);
        }));
        secure::client(
            socket,
            &client,
            &server.public,
            &pin_id(&server.public),
            |_| false,
        )
    });
    for handler in handlers.into_inner() {
        handler.join().unwrap()
    }
    result
}
#[test]
fn legacy_sends_one_targeted_shortcut_across_format_changes() {
    exercise(plan(),|c,i| {
        hello(c,"2.0.1",access());
        snapshot(c,i==0);
        if i==0 {
            watch(c);
            format(c, Window{w:700., ..row(7,42)});
            Packet(KEY,vec![1,2]).write(&mut c.write).unwrap();
            reply(c, Reply::Pong{t:1});
            for event in [key::KEYDOWN,key::KEYUP] {
                assert!(matches!(command(c),Command::Input{input} if input.event==event && input.flags==1<<20 && input.code==12 && input.text.is_empty()));
            }
            assert!(matches!(command(c),Command::Ping{t:2}));
            reply(c,Reply::Pong{t:2});
        }
        assert!(matches!(command(c),Command::Stop));
    }).unwrap()
}
#[test]
fn changed_format_during_focus_blocks_all_key_events() {
    let err = exercise(plan(), |c, i| {
        assert_eq!(i, 0);
        hello(c, "2.0.1", access());
        snapshot(c, true);
        watch(c);
        format(c, row(8, 42));
        assert!(Packet::read(&mut c.read).is_err());
    })
    .unwrap_err();
    assert_eq!(err.to_string(), CHANGED)
}
#[test]
fn native_uses_only_dismiss_then_checks_status_on_another_connection() {
    exercise(plan(), |c, i| {
        hello(c, "2.1.0", access());
        snapshot(c, i == 0);
        if i == 0 {
            assert!(matches!(command(c),Command::Dismiss{app,pid:7,id:42,quit:true} if app==APP));
            reply(
                c,
                Reply::Dismissed {
                    app: APP.into(),
                    pid: 7,
                    id: 42,
                    quit: true,
                },
            );
        }
        assert!(matches!(command(c), Command::Stop));
    })
    .unwrap()
}
#[test]
fn refuses_missing_access_and_incompatible_bridge() {
    assert!(exercise(plan(), |c, _| {
        hello(
            c,
            "2.0.1",
            Permissions {
                control: false,
                capture: true,
            },
        );
        assert!(Packet::read(&mut c.read).is_err());
    })
    .is_err());
    assert!(exercise(plan(), |c, _| {
        hello(c, "2.0.0", access());
        snapshot(c, true);
        assert!(Packet::read(&mut c.read).is_err());
    })
    .is_err());
}
#[test]
fn absent_app_is_not_relaunched() {
    exercise(
        Plan {
            anchor: None,
            ..plan()
        },
        |c, i| {
            assert_eq!(i, 0);
            hello(c, "2.0.1", access());
            snapshot(c, false);
            assert!(Packet::read(&mut c.read).is_err());
        },
    )
    .unwrap();
}

fn running(c: &mut Channel, windows: Vec<Window>) {
    assert!(matches!(command(c), Command::Status));
    reply(
        c,
        Reply::Status {
            ids: vec![APP.into()],
            windows,
            access: access(),
        },
    );
}

#[test]
fn windowless_native_quits_once_without_launch_or_watch() {
    exercise(
        Plan {
            anchor: None,
            ..plan()
        },
        |c, i| {
            hello(c, "2.1.2", access());
            if i == 0 {
                running(c, vec![]);
                assert!(matches!(command(c),Command::QuitApp{app} if app==APP));
                reply(
                    c,
                    Reply::QuitRequested {
                        app: APP.into(),
                        pid: 7,
                    },
                );
            } else {
                snapshot(c, false);
            }
            assert!(matches!(command(c), Command::Stop));
        },
    )
    .unwrap()
}

#[test]
fn native_respects_a_hidden_anchor_without_activation() {
    exercise(plan(), |c, i| {
        hello(c, "2.1.2", access());
        if i == 0 {
            running(
                c,
                vec![Window {
                    visible: false,
                    ..row(7, 42)
                }],
            );
            assert!(matches!(command(c),Command::Dismiss{app,pid:7,id:42,quit:true} if app==APP));
            reply(
                c,
                Reply::Dismissed {
                    app: APP.into(),
                    pid: 7,
                    id: 42,
                    quit: true,
                },
            );
        } else {
            snapshot(c, false);
        }
        assert!(matches!(command(c), Command::Stop));
    })
    .unwrap()
}

#[test]
fn stale_pid_does_not_fall_back_to_unanchored_quit() {
    let e = exercise(plan(), |c, i| {
        assert_eq!(i, 0);
        hello(c, "2.1.2", access());
        running(c, vec![]);
        assert!(Packet::read(&mut c.read).is_err());
    })
    .unwrap_err();
    assert_eq!(e.to_string(), CHANGED);
}

#[test]
fn older_bridge_does_not_reopen_windowless_or_hidden_apps() {
    let err = exercise(
        Plan {
            anchor: None,
            ..plan()
        },
        |c, i| {
            assert_eq!(i, 0);
            hello(c, "2.1.0", access());
            running(c, vec![]);
            assert!(Packet::read(&mut c.read).is_err());
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), NO_WINDOW);
    let err = exercise(plan(), |c, i| {
        assert_eq!(i, 0);
        hello(c, "2.0.1", access());
        running(
            c,
            vec![Window {
                visible: false,
                ..row(7, 42)
            }],
        );
        assert!(Packet::read(&mut c.read).is_err());
    })
    .unwrap_err();
    assert_eq!(err.to_string(), NO_WINDOW);
}

#[test]
fn invalid_receipt_stops_without_a_replay() {
    let err = exercise(
        Plan {
            anchor: None,
            ..plan()
        },
        |c, i| {
            assert_eq!(i, 0);
            hello(c, "2.1.2", access());
            running(c, vec![]);
            assert!(matches!(command(c),Command::QuitApp{app} if app==APP));
            reply(
                c,
                Reply::QuitRequested {
                    app: "org.example.other".into(),
                    pid: 100,
                },
            );
            assert!(Packet::read(&mut c.read).is_err());
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), UNVERIFIED);
}
