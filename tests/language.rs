//! Run in an isolated test process because the display language is global.
use myness::{
    i18n::{self, Language},
    peers::random,
};
use std::{fs, io, os::unix::fs::PermissionsExt};

#[test]
fn separate_languages_survive_relaunch_and_errors_keep_their_meaning() -> io::Result<()> {
    let path = std::env::temp_dir().join(format!(
        "myness-language-{:016x}",
        u64::from_ne_bytes(random()?)
    ));
    fs::create_dir(&path)?;
    let result = objc2::rc::autoreleasepool(|_| -> io::Result<()> {
        let client = path.join("controller");
        let bridge = path.join("bridge");
        i18n::change(&client, Language::English)?;
        i18n::change(&bridge, Language::Russian)?;
        i18n::load(&client);
        assert!(i18n::english());
        assert_eq!(i18n::current(), Language::English);
        assert_eq!(i18n::message("Окно закрыто"), "Window closed");
        assert_eq!(i18n::message("Научный журнал.pdf"), "Научный журнал.pdf");
        assert_eq!(i18n::windows(1), "1 window");
        assert_eq!(i18n::windows(11), "11 windows");
        assert_eq!(
            fs::metadata(client.join("language"))?.permissions().mode() & 0o777,
            0o600
        );
        i18n::load(&bridge);
        assert!(!i18n::english());
        assert_eq!(i18n::current(), Language::Russian);
        assert_eq!(i18n::message("Окно закрыто"), "Окно закрыто");
        assert_eq!(i18n::windows(11), "11 окон");
        assert_eq!(i18n::windows(21), "21 окно");
        assert_eq!(i18n::windows(32), "32 окна");
        fs::write(bridge.join("language"), b"invalid")?;
        i18n::load(&bridge);
        assert_eq!(i18n::current(), Language::System);
        i18n::load(&client);
        assert!(i18n::english());
        Ok(())
    });
    fs::remove_dir_all(path)?;
    result
}
