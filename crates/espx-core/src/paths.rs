use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("ESPX_HOME").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".espx")
}

pub fn bin_dir() -> PathBuf {
    home().join("bin")
}

pub fn export_file() -> PathBuf {
    home().join("export-esp.sh")
}

pub fn user_home() -> Option<PathBuf> {
    dirs::home_dir()
}

pub fn cargo_bin() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| user_home().map(|home| home.join(".cargo")))
        .map(|dir| dir.join("bin"))
}

pub const SYSTEM_BINS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];

pub fn fallback_bins() -> Vec<PathBuf> {
    cargo_bin()
        .into_iter()
        .chain(SYSTEM_BINS.iter().map(PathBuf::from))
        .collect()
}

pub fn espup_home() -> PathBuf {
    user_home()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".espup")
}

pub fn update_cache() -> PathBuf {
    home().join("update-check")
}

pub fn boards_file() -> PathBuf {
    home().join("boards.toml")
}

pub fn agent_log() -> PathBuf {
    home().join("agent.log")
}

pub fn sessions() -> PathBuf {
    home().join("sessions")
}

pub fn probe_locks() -> PathBuf {
    home().join("probe")
}

pub fn hub_socket() -> PathBuf {
    home().join("hub.sock")
}

pub fn resolve_dir(dir: &str) -> PathBuf {
    let path = Path::new(dir);
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_lives_under_home() {
        assert!(bin_dir().starts_with(home()));
        assert!(export_file().starts_with(home()));
        assert!(update_cache().starts_with(home()));
        assert!(sessions().starts_with(home()));
        assert!(boards_file().starts_with(home()));
        assert!(agent_log().starts_with(home()));
        assert!(hub_socket().starts_with(home()));
        assert!(home().ends_with(".espx") || std::env::var_os("ESPX_HOME").is_some());
    }
}
