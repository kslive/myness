//! Small, bounded per-device navigation history. No search terms or
//! thumbnails are persisted to the profile.
use crate::*;

#[derive(Default)]
struct Library {
    filter: Filter,
    query: String,
    highlight: Option<(Filter, String)>,
    offsets: HashMap<(Filter, bool), f64>,
    search_offset: f64,
}
impl Library {
    fn set_position(&mut self, list: bool, offset: f64) {
        if self.query.is_empty() {
            self.offsets.insert((self.filter, list), offset);
        } else {
            self.search_offset = offset
        }
    }
    fn position(&self, list: bool) -> f64 {
        if self.query.is_empty() {
            self.offsets
                .get(&(self.filter, list))
                .copied()
                .unwrap_or_default()
        } else {
            self.search_offset
        }
    }
}
#[derive(Default)]
pub struct Navigation {
    library: HashMap<String, Library>,
    positions: HashMap<Mode, f64>,
    back: Vec<Mode>,
}
impl Navigation {
    pub fn parent(&self) -> Option<Mode> {
        self.back.last().copied()
    }
    fn visit(&mut self, current: Mode, next: Mode) {
        if matches!(next, Mode::Library | Mode::Screens) {
            self.back.clear()
        } else if let Some(i) = self.back.iter().position(|m| *m == next) {
            self.back.truncate(i)
        } else if next != current {
            self.back.push(current)
        }
    }
    pub fn root(&self, current: Mode) -> Mode {
        self.back.first().copied().unwrap_or(current)
    }
    pub fn remove(&mut self, id: &str) {
        self.library.remove(id);
    }
}
impl Client {
    fn remember(&mut self) {
        if self.mode != Mode::Library {
            self.nav.positions.insert(self.mode, self.scroll);
            return;
        }
        let Some(host) = self.hosts.get(self.selected) else {
            return;
        };
        let lib = self.nav.library.entry(host.id.clone()).or_default();
        lib.query.clone_from(&self.query);
        lib.filter = self.filter;
        lib.highlight.clone_from(&self.highlight);
        lib.set_position(self.prefs.list, self.scroll);
    }
    fn restore_position(&mut self) {
        if self.mode == Mode::Library {
            let Some(host) = self.hosts.get(self.selected) else {
                return;
            };
            let lib = self.nav.library.entry(host.id.clone()).or_default();
            self.filter = lib.filter;
            self.query.clone_from(&lib.query);
            self.highlight.clone_from(&lib.highlight);
            self.search.setStringValue(&ns(&self.query));
            self.scroll = lib.position(self.prefs.list);
        } else {
            self.scroll = self
                .nav
                .positions
                .get(&self.mode)
                .copied()
                .unwrap_or_default();
        }
        self.main.win.makeFirstResponder(Some(&self.main.view));
        self.main.over(p(-1., -1.));
        self.main.dirty();
    }
    pub fn mode(&mut self, next: Mode) {
        if next == self.mode {
            return;
        }
        self.remember();
        self.nav.visit(self.mode, next);
        self.mode = next;
        self.restore_position();
    }
    pub fn back(&mut self) {
        if let Some(prev) = self.nav.parent() {
            self.mode(prev)
        } else if matches!(self.mode, Mode::Devices | Mode::Settings | Mode::Quality) {
            self.mode(Mode::Library)
        }
    }
    pub fn select(&mut self, i: usize) {
        let Some(h) = self.hosts.get(i).filter(|h| h.trusted()) else {
            return;
        };
        if self.selected == i && self.mode == Mode::Library && self.prefs.selected == h.id {
            return;
        }
        self.remember();
        self.prefs.selected = self.hosts[i].id.clone();
        self.selected = i;
        self.nav.visit(self.mode, Mode::Library);
        self.mode = Mode::Library;
        self.restore_position();
        self.changed();
    }
    pub fn layout(&mut self, filter: Filter, list: bool) {
        if self.filter == filter && self.prefs.list == list {
            return;
        }
        self.remember();
        self.filter = filter;
        self.prefs.list = list;
        self.highlight = None;
        self.scroll = 0.;
        if let Some(h) = self.hosts.get(self.selected) {
            let lib = self.nav.library.entry(h.id.clone()).or_default();
            lib.filter = filter;
            lib.highlight = None;
            if self.query.is_empty() {
                self.scroll = lib.position(list)
            }
        }
        self.main.motion.hover(None);
        self.changed();
    }
    pub fn update_query(&mut self, new: String) {
        if self.query == new {
            return;
        }
        self.remember();
        self.scroll = 0.;
        self.highlight = None;
        self.query = new;
        if let Some(host) = self.hosts.get(self.selected) {
            let lib = self.nav.library.entry(host.id.clone()).or_default();
            lib.query.clone_from(&self.query);
            lib.highlight = None;
            lib.search_offset = 0.;
            if self.query.is_empty() {
                self.scroll = lib.position(self.prefs.list)
            }
        }
        self.main.dirty();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_returns_to_previous_section() {
        let mut n = Navigation::default();
        use Mode::*;
        for (from, to, want) in [
            (Screens, Settings, Some(Screens)),
            (Settings, Devices, Some(Settings)),
            (Devices, Settings, Some(Screens)),
            (Settings, Quality, Some(Settings)),
            (Quality, Settings, Some(Screens)),
            (Settings, Screens, None),
            (Screens, Library, None),
        ] {
            n.visit(from, to);
            assert_eq!(n.parent(), want);
        }
        for _ in 0..50 {
            n.visit(Library, Settings);
            n.visit(Settings, Devices);
            n.visit(Devices, Library)
        }
        assert!(n.back.is_empty());
    }
    #[test]
    fn independent_scroll() {
        let mut lib = Library::default();
        lib.set_position(false, 403.);
        lib.set_position(true, 215.);
        lib.filter = Filter::Active;
        assert_eq!(lib.position(false), 0.);
        lib.set_position(false, 76.);
        lib.filter = Filter::All;
        lib.query = "editor".into();
        lib.set_position(false, 8.);
        lib.query.clear();
        assert_eq!(lib.position(true), 215.);
        assert_eq!(lib.position(false), 403.);
    }
}
