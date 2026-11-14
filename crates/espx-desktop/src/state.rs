use espx_core::paths;
use espx_desktop::settings;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const FILE: &str = "desktop-state.toml";
pub const RECENT: usize = 12;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopState {
    pub recent: Vec<PathBuf>,
    pub update_checked: Option<u64>,
}

impl DesktopState {
    pub fn parse(text: &str) -> DesktopState {
        toml::from_str(text).unwrap_or_default()
    }

    pub fn load(path: &Path) -> DesktopState {
        fs::read_to_string(path)
            .map(|text| DesktopState::parse(&text))
            .unwrap_or_default()
    }

    pub fn text(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        settings::save(path, &self.text())
    }

    pub fn change(path: &Path, change: impl FnOnce(&mut DesktopState)) -> io::Result<()> {
        let mut state = DesktopState::load(path);
        change(&mut state);
        state.save(path)
    }

    pub fn opened(&mut self, dir: &Path) {
        self.forget(dir);
        self.recent.insert(0, dir.to_path_buf());
        self.recent.truncate(RECENT);
    }

    pub fn forget(&mut self, dir: &Path) {
        self.recent.retain(|known| known != dir);
    }

    pub fn last_location(&self) -> Option<&Path> {
        self.recent.first().and_then(|dir| dir.parent())
    }
}

pub fn file() -> PathBuf {
    paths::home().join(FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(state: &DesktopState) -> Vec<&str> {
        state
            .recent
            .iter()
            .map(|dir| dir.to_str().unwrap_or_default())
            .collect()
    }

    #[test]
    fn opening_moves_a_folder_to_the_front_and_keeps_the_list_short() {
        let mut state = DesktopState::default();
        state.opened(Path::new("/code/a"));
        state.opened(Path::new("/code/b"));
        state.opened(Path::new("/code/a"));
        assert_eq!(dirs(&state), ["/code/a", "/code/b"]);
        for index in 0..RECENT + 3 {
            state.opened(&PathBuf::from(format!("/code/{index}")));
        }
        assert_eq!(state.recent.len(), RECENT);
        assert_eq!(
            state.recent[0],
            PathBuf::from(format!("/code/{}", RECENT + 2))
        );
    }

    #[test]
    fn forgetting_removes_only_that_folder() {
        let mut state = DesktopState::default();
        state.opened(Path::new("/code/a"));
        state.opened(Path::new("/code/b"));
        state.forget(Path::new("/code/a"));
        state.forget(Path::new("/code/missing"));
        assert_eq!(dirs(&state), ["/code/b"]);
    }

    #[test]
    fn the_last_location_is_the_parent_of_the_newest_project() {
        let mut state = DesktopState::default();
        assert_eq!(state.last_location(), None);
        state.opened(Path::new("/Users/me/code/blinky"));
        state.opened(Path::new("/Users/me/work/radio"));
        assert_eq!(state.last_location(), Some(Path::new("/Users/me/work")));
    }

    #[test]
    fn the_file_round_trips_and_a_broken_one_is_empty() {
        let mut state = DesktopState::default();
        state.opened(Path::new("/code/a"));
        state.opened(Path::new("/code/b"));
        assert_eq!(DesktopState::parse(&state.text()), state);
        assert_eq!(DesktopState::parse("recent = 3"), DesktopState::default());
        assert_eq!(DesktopState::parse("[[nope"), DesktopState::default());
        assert_eq!(
            DesktopState::parse("recent = [\"/x\"]\nlater = true\n").recent,
            [PathBuf::from("/x")]
        );
    }

    #[test]
    fn saving_stages_the_file_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("espx-desktop-state-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        let path = dir.join(FILE);
        assert_eq!(DesktopState::load(&path), DesktopState::default());
        let mut state = DesktopState::default();
        state.opened(Path::new("/code/blinky"));
        state.save(&path).unwrap();
        assert_eq!(DesktopState::load(&path), state);
        assert!(!path.with_extension("toml.new").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_change_keeps_what_another_writer_saved() {
        let dir = std::env::temp_dir().join(format!("espx-desktop-change-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        let path = dir.join(FILE);
        DesktopState::change(&path, |state| {
            state.update_checked = Some(1_700_000_000_000);
        })
        .unwrap();
        DesktopState::change(&path, |state| state.opened(Path::new("/code/blinky"))).unwrap();
        let state = DesktopState::load(&path);
        assert_eq!(state.update_checked, Some(1_700_000_000_000));
        assert_eq!(dirs(&state), ["/code/blinky"]);
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("update_checked = 1700000000000"));
        fs::remove_dir_all(&dir).ok();
    }
}
