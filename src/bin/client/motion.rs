pub use myness::motion::{toggle, Glide};
#[derive(Default)]
pub struct Moves {
    pub toggle: [Glide; 3],
    pub section: Glide,
    pub selection: Glide,
    pub tab: Glide,
    pub tab_width: Glide,
    pub layout: Glide,
    pub toolbar: Glide,
    pub language: Glide,
}
impl Moves {
    pub fn switching(&self, now: u64) -> bool {
        self.toggle.iter().any(|g| g.busy(now))
    }
    pub fn busy(&self, now: u64) -> bool {
        self.switching(now)
            || [
                &self.section,
                &self.selection,
                &self.tab,
                &self.tab_width,
                &self.layout,
                &self.toolbar,
                &self.language,
            ]
            .iter()
            .any(|g| g.busy(now))
    }
}
