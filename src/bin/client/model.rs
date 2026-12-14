//! Presentation data is scoped to the paired identity, never to the host's network address.
use crate::network::Link;
use myness::{discovery::Found, peers::*, *};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
};

pub fn levels() -> [&'static str; 4] {
    [
        t!("Auto", "Авто"),
        t!("Smooth", "Плавно"),
        t!("Balanced", "Баланс"),
        t!("Sharp", "Чётко"),
    ]
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
    pub quality: u8,
}
impl History {
    pub fn toggle(&mut self, app: &str) {
        if self.favorites.iter().any(|a| a == app) {
            self.favorites.retain(|a| a != app)
        } else {
            self.favorites.push(app.to_owned())
        }
    }
    pub fn record(&mut self, app: &str) {
        self.recent.retain(|a| a != app);
        self.recent.insert(0, app.into());
        self.recent.truncate(18);
    }
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub selected: String,
    pub hosts: BTreeMap<String, History>,
    pub list: bool,
    // Version 2.0 stored an opt-in even when the preference was untouched.
    #[serde(rename = "sync_window_size")]
    pub fit_window: bool,
    pub quiet: bool,
    pub orca_local: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            selected: String::new(),
            hosts: BTreeMap::new(),
            list: false,
            fit_window: true,
            quiet: false,
            orca_local: false,
        }
    }
}
impl Settings {
    pub fn read() -> io::Result<Self> {
        let file = store().join("library.json");
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        let mut prefs: Self = serde_json::from_slice(&fs::read(file)?)?;
        prefs
            .hosts
            .values_mut()
            .for_each(|h| h.quality = h.quality.min(3));
        Ok(prefs)
    }
    pub fn save(&self) -> io::Result<()> {
        atomic(&store().join("library.json"), &serde_json::to_vec(self)?)
    }
    pub fn level(&self, id: &str) -> u8 {
        self.hosts
            .get(id)
            .map(|p| p.quality.min(3))
            .unwrap_or_default()
    }
    pub fn history(&mut self, id: &str) -> &mut History {
        self.hosts.entry(id.to_owned()).or_default()
    }
}
pub struct Host {
    pub id: String,
    pub peer: Peer,
    pub found: Option<Found>,
    pub meta: Option<Link>,
    pub catalog: Vec<App>,
    pub windows: Vec<Window>,
    pub rights: Permissions,
    pub version: String,
    pub status_at: u64,
    pub retry_at: u64,
    pub error: String,
    pub pending: crate::operations::Pending,
    pub loading: bool,
    pub preview: bool,
    pub level_slide: crate::motion::Glide,
}
impl Host {
    pub fn new(peer: Peer) -> Self {
        Self {
            id: pin_id(&peer.key),
            peer,
            found: None,
            meta: None,
            catalog: vec![],
            windows: vec![],
            rights: Permissions::default(),
            version: String::new(),
            status_at: 0,
            retry_at: 0,
            error: String::new(),
            pending: Default::default(),
            loading: true,
            preview: false,
            level_slide: Default::default(),
        }
    }
    pub fn discovered(found: Found) -> Self {
        let mut h = Self::new(Peer::paired(
            String::new(),
            &label(&found.kind, &found.id),
            &found.kind,
        ));
        h.id = found.id.clone();
        h.found = Some(found);
        h
    }
    pub fn trusted(&self) -> bool {
        !self.peer.key.is_empty()
    }
    pub fn online(&self) -> bool {
        self.preview || self.meta.as_ref().is_some_and(|s| s.online)
    }
    pub fn ready(&self) -> bool {
        self.online() && self.rights.capture
    }
    pub fn command(&self, command: Command) -> bool {
        self.meta
            .as_ref()
            .is_some_and(|s| s.online && s.command(command))
    }
    pub fn supports_dismiss(&self) -> bool {
        semver::Version::parse(&self.version).is_ok_and(|v| v >= semver::Version::new(2, 1, 0))
    }
    pub fn can_quit(&self, app: &str) -> bool {
        self.ready()
            && self.rights.control
            && crate::quit::allowed(app)
            && (self.version == "2.0.1" || self.supports_dismiss())
    }
    pub fn status(&self) -> &'static str {
        if self.online() {
            if !self.rights.capture {
                t!("Access required", "Нужен доступ")
            } else if !self.rights.control {
                t!("View only", "Просмотр")
            } else {
                t!("Online", "В сети")
            }
        } else if self.meta.is_some() {
            t!("Connecting", "Подключение")
        } else if !self.trusted() {
            t!("Nearby", "Рядом")
        } else if self.error.is_empty() && now_us() < 6_000_000 {
            t!("Search", "Поиск")
        } else {
            t!("Offline", "Не в сети")
        }
    }
    pub fn app(&self, id: &str) -> Option<&App> {
        self.catalog.iter().find(|row| row.id == id)
    }
    pub fn count(&self, app: &str) -> usize {
        self.windows_for(app).count()
    }
    pub fn windows_for<'a>(&'a self, app: &'a str) -> impl Iterator<Item = &'a Window> {
        self.windows
            .iter()
            .filter(move |w| w.app == app && w.selectable())
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub enum Mode {
    #[default]
    Library,
    Screens,
    Devices,
    Settings,
    Quality,
}
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub enum Filter {
    #[default]
    All,
    Active,
    Favorites,
    Recent,
    Group(u8),
}
impl Filter {
    pub fn title(self) -> &'static str {
        match self {
            Self::All => t!("All", "Все"),
            Self::Active => t!("Open", "Открытые"),
            Self::Favorites => t!("Favorites", "Избранное"),
            Self::Recent => t!("Recent", "Недавние"),
            Self::Group(n) => categories()
                .get(n as usize)
                .copied()
                .unwrap_or(t!("Other", "Другое")),
        }
    }
}
/// A favorite is an independent shortcut. Open includes every running app.
/// Categories contain the remainder. Search returns each matching app once.
pub fn sections<'h>(
    host: &'h Host,
    history: Option<&History>,
    filter: Filter,
    query: &str,
) -> Vec<(Filter, Vec<&'h App>)> {
    let query = query.to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let fav = history.map(|h| h.favorites.as_slice()).unwrap_or_default();
    let recent = history.map(|h| h.recent.as_slice()).unwrap_or_default();
    let mut result = vec![];
    let mut seen = HashSet::new();
    let matches = |app: &App| {
        words.is_empty() || {
            let group = Filter::Group(app.category).title();
            let name = format!("{} {} {}", app.name, app.id, group).to_lowercase();
            words.iter().all(|w| name.contains(w))
        }
    };
    let mut pinned = HashSet::new();
    let mut add = |group, rows: Vec<&'h App>| {
        let items: Vec<_> = rows
            .into_iter()
            .filter(|app| matches(app))
            .filter(|app| match group {
                Filter::Favorites if filter == Filter::All && words.is_empty() => {
                    pinned.insert(&app.id)
                }
                Filter::Group(_) if pinned.contains(&app.id) => false,
                _ => seen.insert(&app.id),
            })
            .collect();
        if !items.is_empty() {
            result.push((group, items))
        }
    };
    if matches!(filter, Filter::Favorites | Filter::All) {
        add(
            Filter::Favorites,
            fav.iter().filter_map(|s| host.app(s)).collect(),
        );
    }
    if matches!(filter, Filter::Recent) {
        add(filter, recent.iter().filter_map(|s| host.app(s)).collect());
    }
    if matches!(filter, Filter::Active | Filter::All) {
        add(
            Filter::Active,
            host.catalog
                .iter()
                .filter(|a| a.active || host.count(&a.id) > 0)
                .collect(),
        );
    }
    for i in 0..categories().len() as u8 {
        if matches!(filter, Filter::All) || filter == Filter::Group(i) {
            add(
                Filter::Group(i),
                host.catalog
                    .iter()
                    .filter(|a| a.category.min(7) == i)
                    .collect(),
            );
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simulator_picker_keeps_only_devices_and_revalidates_its_target() {
        use crate::widgets::WindowChoice;
        let mut h = Host::new(Peer::default());
        h.id = "host-a".into();
        let window = Window {
            app: SIMULATOR.into(),
            pid: 7,
            id: 10,
            title: "Test Device".into(),
            visible: false,
            ..Window::default()
        };
        h.windows.push(window.clone());
        assert_eq!(h.count(SIMULATOR), 0);
        for id in 11..15 {
            h.windows.push(Window {
                id,
                visible: true,
                ..window.clone()
            });
        }
        h.windows.push(Window {
            app: "org.example.editor".into(),
            ..window.clone()
        });
        assert_eq!(h.count("org.example.editor"), 1);
        assert_eq!(h.count(SIMULATOR), 4);
        let selected = h.windows_for(SIMULATOR).nth(2).unwrap().clone();
        let choice = WindowChoice::new(&h.id, &selected);
        h.windows.reverse();
        assert!(h.windows.iter().any(|w| choice.matches(&h.id, w)));
        assert!(!choice.matches("host-b", &selected));
        for changed in [
            Window {
                pid: 8,
                ..selected.clone()
            },
            Window {
                id: 14,
                ..selected.clone()
            },
            Window {
                visible: false,
                ..selected.clone()
            },
            Window {
                app: "org.example.editor".into(),
                ..selected
            },
        ] {
            assert!(!choice.matches(&h.id, &changed));
        }
    }
    #[test]
    fn groups_and_search() {
        let mut h = Host::new(Peer::default());
        for (i, s) in ["Почта", "Фото", "Видео", "Блокнот"]
            .into_iter()
            .enumerate()
        {
            h.catalog.push(App {
                id: format!("demo{i}"),
                name: s.into(),
                category: i as u8,
                active: i <= 1,
                ..App::default()
            })
        }
        let mut history = History::default();
        for a in ["demo0", "demo2", "demo0"] {
            history.record(a)
        }
        history.toggle("demo0");
        history.toggle("missing");
        let all = sections(&h, Some(&history), Filter::All, "");
        assert_eq!(all.iter().map(|(_, r)| r.len()).sum::<usize>(), 5);
        assert_eq!(all[0].0, Filter::Favorites);
        assert_eq!(all[1].0, Filter::Active);
        assert_eq!(all[1].1.len(), 2);
        assert!(std::ptr::eq(all[0].1[0], all[1].1[0]));
        assert_eq!(all[1].1[1].name, "Фото");
        assert_eq!(sections(&h, Some(&history), Filter::All, "Почта").len(), 1);
        assert_eq!(
            sections(&h, Some(&history), Filter::Active, "")[0].1.len(),
            2
        );
        h.catalog[0].active = false;
        let closed = sections(&h, Some(&history), Filter::All, "");
        assert_eq!(closed[0].1[0].name, "Почта");
        assert_eq!(closed[1].1.len(), 1);
        assert_eq!(closed[1].1[0].name, "Фото");
        assert!(closed
            .iter()
            .skip(1)
            .all(|(_, rows)| rows.iter().all(|a| a.id != "demo0")));
        h.windows.push(Window {
            app: "demo0".into(),
            id: 9,
            pid: 20,
            visible: true,
            ..Default::default()
        });
        assert_eq!(sections(&h, Some(&history), Filter::All, "")[1].1.len(), 2);
        assert_eq!(
            sections(&h, None, Filter::All, "ПОЧ 0")[0].1[0].name,
            "Почта"
        );
        assert!(sections(&h, Some(&history), Filter::Favorites, "Фото").is_empty());
        assert_eq!(
            sections(&h, Some(&history), Filter::Recent, "")[0].1.len(),
            2
        );
    }
    #[test]
    fn sizing_default_migrates_once() {
        let mut old: Settings =
            serde_json::from_str(r#"{"fit_window":false,"list":true}"#).unwrap();
        assert!(old.fit_window && old.list);
        old.fit_window = false;
        let saved: Settings = serde_json::from_slice(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!saved.fit_window && saved.list);
    }
    #[test]
    fn per_host_prefs() {
        let mut p = Settings::default();
        p.history("a").quality = 2;
        p.history("a").toggle("demo");
        assert_eq!(p.level("b"), 0);
        assert!(p.history("b").favorites.is_empty());
    }
}
