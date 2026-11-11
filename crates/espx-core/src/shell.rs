use crate::error::Error;
use crate::paths;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SHELL_LINE: &str = "eval \"$(espx env)\"";

pub fn rc_file() -> Result<PathBuf, Error> {
    let shell = std::env::var("SHELL").unwrap_or_default();
    let name = shell.rsplit('/').next().unwrap_or_default();
    let home = paths::user_home().ok_or_else(|| Error::ShellUnsupported(name.to_string()))?;
    match name {
        "zsh" => Ok(home.join(".zshrc")),
        "bash" => Ok(home.join(".bashrc")),
        other => Err(Error::ShellUnsupported(other.to_string())),
    }
}

pub fn add_line() -> Result<PathBuf, Error> {
    let rc = rc_file()?;
    append_once(&rc, SHELL_LINE)?;
    Ok(rc)
}

pub fn has_line(rc: &Path) -> bool {
    std::fs::read_to_string(rc)
        .is_ok_and(|content| content.lines().any(|line| line.trim() == SHELL_LINE))
}

pub fn append_once(rc: &Path, line: &str) -> Result<(), Error> {
    let existing = std::fs::read_to_string(rc).unwrap_or_default();
    if existing.lines().any(|l| l.trim() == line) {
        return Ok(());
    }
    let fail = |source| Error::WriteFailed {
        path: rc.display().to_string(),
        source,
    };
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(rc)
        .map_err(fail)?;
    let newline = if existing.is_empty() || existing.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    file.write_all(format!("{newline}{line}\n").as_bytes())
        .map_err(fail)
}

pub fn remove_line(rc: &Path) -> Result<(), Error> {
    let content = std::fs::read_to_string(rc)?;
    let kept: Vec<&str> = content
        .lines()
        .filter(|line| line.trim() != SHELL_LINE)
        .collect();
    let mut rewritten = kept.join("\n");
    if content.ends_with('\n') && !rewritten.is_empty() {
        rewritten.push('\n');
    }
    std::fs::write(rc, rewritten).map_err(|source| Error::WriteFailed {
        path: rc.display().to_string(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("espx-shell-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn append_once_preserves_content_and_is_idempotent() {
        let dir = scratch("append");
        let rc = dir.join(".zshrc");
        std::fs::write(&rc, "# my precious config\nalias ll='ls -la'").unwrap();

        append_once(&rc, SHELL_LINE).unwrap();
        append_once(&rc, SHELL_LINE).unwrap();
        let content = std::fs::read_to_string(&rc).unwrap();
        assert_eq!(
            content,
            format!("# my precious config\nalias ll='ls -la'\n{SHELL_LINE}\n")
        );
        assert!(has_line(&rc));

        let fresh = dir.join(".bashrc");
        append_once(&fresh, SHELL_LINE).unwrap();
        assert_eq!(
            std::fs::read_to_string(&fresh).unwrap(),
            format!("{SHELL_LINE}\n")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_line_is_removed_and_the_rest_kept() {
        let dir = scratch("remove");
        let rc = dir.join(".zshrc");
        std::fs::write(&rc, format!("# rc\n{SHELL_LINE}\nalias ll='ls -l'\n")).unwrap();
        remove_line(&rc).unwrap();
        assert_eq!(
            std::fs::read_to_string(&rc).unwrap(),
            "# rc\nalias ll='ls -l'\n"
        );
        assert!(!has_line(&rc));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
