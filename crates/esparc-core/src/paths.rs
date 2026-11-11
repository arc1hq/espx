use std::path::PathBuf;

pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("ESPARC_HOME").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".esparc")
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

pub fn espup_home() -> PathBuf {
    user_home()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".espup")
}

pub fn update_cache() -> PathBuf {
    home().join("update-check")
}

pub fn socket() -> PathBuf {
    home().join("esparc.sock")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_lives_under_home() {
        assert!(bin_dir().starts_with(home()));
        assert!(export_file().starts_with(home()));
        assert!(update_cache().starts_with(home()));
        assert!(socket().starts_with(home()));
        assert!(home().ends_with(".esparc") || std::env::var_os("ESPARC_HOME").is_some());
    }
}
