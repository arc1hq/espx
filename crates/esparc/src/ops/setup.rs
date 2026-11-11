use crate::output::{ok, print_downloading, step, warn};
use esparc_core::chips::{self, Arch, Chip};
use esparc_core::error::Error;
use esparc_core::fetch;
use esparc_core::manifest;
use esparc_core::paths;
use esparc_core::rustup;
use esparc_core::tools::{self, Sync, Tool};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SHELL_LINE: &str = "eval \"$(esparc env)\"";

pub fn run(chip: Option<&str>, shell: bool) -> Result<(), Error> {
    let target = fetch::target_triple()
        .ok_or_else(|| Error::UnsupportedPlatform(fetch::platform_description()))?;
    let selected = match chip {
        Some(list) => chips::select(list).map_err(Error::UnknownChip)?,
        None => chips::riscv(),
    };
    let xtensa = selected.iter().any(|chip| chip.arch == Arch::Xtensa);

    rustup::ensure()?;

    step("reading the tools manifest");
    let url = format!("{}/v1/tools.txt?target={target}", fetch::base_url());
    let available = manifest::parse_tools(&fetch::text(&url)?)?;
    for tool in Tool::CORE {
        sync_tool(tool, &available)?;
    }
    if xtensa {
        sync_tool(Tool::Espup, &available)?;
    }

    sync_rustup(&selected)?;
    if xtensa {
        sync_xtensa(&selected)?;
    }

    if shell {
        match add_shell_line() {
            Ok(rc) => ok(&format!("added `{SHELL_LINE}` to {}", rc.display())),
            Err(e) => warn(&format!("could not update the shell config: {e}")),
        }
    }

    ok(&format!(
        "ready for {} (tools in {})",
        selected
            .iter()
            .map(|chip| chip.id)
            .collect::<Vec<_>>()
            .join(", "),
        paths::bin_dir().display()
    ));
    Ok(())
}

fn sync_tool(tool: Tool, available: &manifest::Tools) -> Result<(), Error> {
    match tools::plan(tool, available)? {
        Sync::UpToDate(version) => ok(&format!("{} {version} already installed", tool.name())),
        Sync::Install {
            version,
            size,
            previous,
        } => {
            print_downloading(tool.name(), &version, size);
            tools::install(tool, available)?;
            match previous {
                Some(previous) => ok(&format!("{} {previous} -> {version}", tool.name())),
                None => ok(&format!("{} {version}", tool.name())),
            }
        }
    }
    Ok(())
}

fn sync_rustup(selected: &[&Chip]) -> Result<(), Error> {
    let targets = chips::riscv_targets(selected.iter().copied());
    if targets.is_empty() {
        return Ok(());
    }

    if rustup::missing(&["rust-src"], &rustup::installed_components()?).is_empty() {
        ok("rust-src already installed");
    } else {
        step("adding the rust-src component (rustup component add rust-src)");
        rustup::add_component("rust-src")?;
        ok("rust-src");
    }

    let missing = rustup::missing(&targets, &rustup::installed_targets()?);
    if missing.is_empty() {
        ok(&format!("{} already installed", targets.join(", ")));
    } else {
        step(&format!(
            "adding Rust targets (rustup target add {})",
            missing.join(" ")
        ));
        rustup::add_targets(&missing)?;
        ok(&missing.join(", "));
    }
    Ok(())
}

fn sync_xtensa(selected: &[&Chip]) -> Result<(), Error> {
    let export = paths::export_file();
    if rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) && export.is_file() {
        ok("esp toolchain (Espressif's Rust fork) already installed");
        return Ok(());
    }
    step("installing Espressif's Rust fork for Xtensa chips (espup install, about 1 GB)");
    tools::espup_install(selected)?;
    ok(&format!(
        "esp toolchain installed; esparc sources {} itself",
        export.display()
    ));
    Ok(())
}

pub fn shell_rc() -> Result<PathBuf, Error> {
    let shell = std::env::var("SHELL").unwrap_or_default();
    let name = shell.rsplit('/').next().unwrap_or_default();
    let home = paths::user_home().ok_or_else(|| Error::ShellUnsupported(name.to_string()))?;
    match name {
        "zsh" => Ok(home.join(".zshrc")),
        "bash" => Ok(home.join(".bashrc")),
        other => Err(Error::ShellUnsupported(other.to_string())),
    }
}

fn add_shell_line() -> Result<PathBuf, Error> {
    let rc = shell_rc()?;
    append_once(&rc, SHELL_LINE)?;
    Ok(rc)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_once_preserves_content_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("esparc-setup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rc = dir.join(".zshrc");
        std::fs::write(&rc, "# my precious config\nalias ll='ls -la'").unwrap();

        append_once(&rc, SHELL_LINE).unwrap();
        append_once(&rc, SHELL_LINE).unwrap();
        let content = std::fs::read_to_string(&rc).unwrap();
        assert_eq!(
            content,
            format!("# my precious config\nalias ll='ls -la'\n{SHELL_LINE}\n")
        );

        let fresh = dir.join(".bashrc");
        append_once(&fresh, SHELL_LINE).unwrap();
        assert_eq!(
            std::fs::read_to_string(&fresh).unwrap(),
            format!("{SHELL_LINE}\n")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
