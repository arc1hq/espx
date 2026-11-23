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

pub fn program(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

pub const EXPORT_FILE: &str = if cfg!(windows) {
    "export-esp.ps1"
} else {
    "export-esp.sh"
};

pub fn export_file() -> PathBuf {
    home().join(EXPORT_FILE)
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

pub const SYSTEM_BINS: &[&str] = if cfg!(windows) {
    &[]
} else {
    &["/opt/homebrew/bin", "/usr/local/bin"]
};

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

pub fn plain(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path;
    };
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    let bytes = rest.as_bytes();
    if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == br":\" {
        return PathBuf::from(rest);
    }
    path
}

pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(plain)
}

pub fn canonical_or(path: PathBuf) -> PathBuf {
    canonical(&path).unwrap_or(path)
}

pub fn within(file: &Path, root: &Path) -> Option<String> {
    let inside = file.strip_prefix(root).ok()?;
    let parts: Vec<_> = inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    Some(parts.join("/"))
}

pub fn spelled(file: &Path) -> String {
    let text = file.display().to_string();
    if cfg!(windows) && text.starts_with('/') {
        return text.replace('\\', "/");
    }
    text
}

pub fn resolve_dir(dir: &str) -> PathBuf {
    canonical_or(PathBuf::from(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verbatim_path_becomes_the_plain_one() {
        let plain = |text: &str| super::plain(PathBuf::from(text)).display().to_string();
        assert_eq!(plain(r"\\?\D:\code\sig"), r"D:\code\sig");
        assert_eq!(plain(r"\\?\UNC\nas\code"), r"\\nas\code");
        assert_eq!(plain(r"\\?\Volume{1}\code"), r"\\?\Volume{1}\code");
        assert_eq!(plain("/home/me/sig"), "/home/me/sig");
    }

    #[test]
    fn a_path_inside_a_root_is_spelled_with_slashes() {
        let root = Path::new("/code/sig");
        assert_eq!(
            within(&root.join("src").join("main.rs"), root).as_deref(),
            Some("src/main.rs")
        );
        assert_eq!(within(Path::new("/elsewhere/main.rs"), root), None);
    }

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
