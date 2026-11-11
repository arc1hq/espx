use super::setup::{shell_rc, SHELL_LINE};
use crate::output::{confirm, ok, step, warn};
use esparc_core::chips;
use esparc_core::error::Error;
use esparc_core::paths;
use esparc_core::rustup;
use esparc_core::tools::{self, Tool};
use std::io::IsTerminal;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Xtensa,
    Targets,
    Shell,
    Home,
    Binary,
}

impl Item {
    pub const ALL: [Item; 5] = [
        Item::Xtensa,
        Item::Targets,
        Item::Shell,
        Item::Home,
        Item::Binary,
    ];
}

pub fn select(all: bool, flags: [bool; 5]) -> Vec<Item> {
    if all {
        return Item::ALL.to_vec();
    }
    Item::ALL
        .into_iter()
        .zip(flags)
        .filter_map(|(item, on)| on.then_some(item))
        .collect()
}

struct Inventory {
    home: Option<PathBuf>,
    xtensa: bool,
    targets: Vec<String>,
    shell: Option<PathBuf>,
    binary: Option<PathBuf>,
}

fn inventory() -> Inventory {
    let home = paths::home();
    let installed = rustup::installed_targets().unwrap_or_default();
    let riscv = chips::riscv_targets(chips::riscv());
    Inventory {
        home: home.is_dir().then_some(home),
        xtensa: rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) || paths::espup_home().is_dir(),
        targets: installed
            .into_iter()
            .filter(|target| riscv.contains(&target.as_str()))
            .collect(),
        shell: shell_rc().ok().filter(|rc| {
            std::fs::read_to_string(rc)
                .is_ok_and(|content| content.lines().any(|line| line.trim() == SHELL_LINE))
        }),
        binary: std::env::current_exe().ok(),
    }
}

pub fn run(selected: &[Item], interactive: bool) -> Result<(), Error> {
    if interactive && !std::io::stdin().is_terminal() {
        return Err(Error::NotATty("esparc uninstall -i"));
    }
    if !interactive && selected.is_empty() {
        return Err(Error::NothingSelected);
    }

    let found = inventory();
    let chosen = if interactive {
        ask(&found, selected)
    } else {
        selected.to_vec()
    };

    if chosen.contains(&Item::Xtensa) {
        if found.xtensa {
            step("removing Espressif's Rust fork (espup uninstall)");
            remove_xtensa()?;
            ok("esp toolchain removed");
        } else {
            ok("esp toolchain not installed");
        }
    }
    if chosen.contains(&Item::Targets) {
        if found.targets.is_empty() {
            ok("no RISC-V targets installed");
        } else {
            let targets: Vec<&str> = found.targets.iter().map(String::as_str).collect();
            step(&format!("rustup target remove {}", targets.join(" ")));
            rustup::remove_targets(&targets)?;
            ok(&format!("{} removed", targets.join(", ")));
        }
    }
    if chosen.contains(&Item::Shell) {
        match &found.shell {
            Some(rc) => {
                remove_shell_line(rc)?;
                ok(&format!("removed `{SHELL_LINE}` from {}", rc.display()));
            }
            None => ok("shell config has no esparc line"),
        }
    }
    if chosen.contains(&Item::Home) {
        match &found.home {
            Some(home) => {
                std::fs::remove_dir_all(home)?;
                ok(&format!("removed {}", home.display()));
            }
            None => ok(&format!("{} does not exist", paths::home().display())),
        }
    }
    if chosen.contains(&Item::Binary) {
        let exe = found.binary.ok_or_else(|| {
            Error::CommandFailed(
                "could not locate the esparc binary; remove it yourself".to_string(),
            )
        })?;
        std::fs::remove_file(&exe).map_err(|source| Error::InstallFailed {
            path: exe.display().to_string(),
            source,
        })?;
        ok(&format!("removed {}", exe.display()));
    }
    Ok(())
}

fn ask(found: &Inventory, preselected: &[Item]) -> Vec<Item> {
    let mut chosen = Vec::new();
    for item in Item::ALL {
        let question = match item {
            Item::Xtensa if found.xtensa => {
                "remove the esp toolchain (Espressif's Rust fork, about 1 GB)?".to_string()
            }
            Item::Targets if !found.targets.is_empty() => format!(
                "remove the RISC-V Rust targets ({})?",
                found.targets.join(", ")
            ),
            Item::Shell => match &found.shell {
                Some(rc) => format!("remove `{SHELL_LINE}` from {}?", rc.display()),
                None => continue,
            },
            Item::Home => match &found.home {
                Some(home) => format!("remove {} (tools, export file, cache)?", home.display()),
                None => continue,
            },
            Item::Binary => match &found.binary {
                Some(exe) => format!("remove esparc itself ({})?", exe.display()),
                None => continue,
            },
            _ => continue,
        };
        if preselected.contains(&item) || confirm(&question) {
            chosen.push(item);
        }
    }
    if chosen.is_empty() {
        warn("nothing selected, nothing removed");
    }
    chosen
}

fn remove_xtensa() -> Result<(), Error> {
    if Tool::Espup.is_installed() {
        tools::espup_uninstall()?;
    } else if rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) {
        rustup::uninstall_toolchain(rustup::XTENSA_TOOLCHAIN)?;
    }
    let espup_home = paths::espup_home();
    if espup_home.is_dir() {
        std::fs::remove_dir_all(&espup_home)?;
    }
    let export = paths::export_file();
    if export.is_file() {
        std::fs::remove_file(&export)?;
    }
    Ok(())
}

fn remove_shell_line(rc: &std::path::Path) -> Result<(), Error> {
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

    #[test]
    fn shell_line_is_removed_and_the_rest_kept() {
        let dir =
            std::env::temp_dir().join(format!("esparc-uninstall-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rc = dir.join(".zshrc");
        std::fs::write(&rc, format!("# rc\n{SHELL_LINE}\nalias ll='ls -l'\n")).unwrap();
        remove_shell_line(&rc).unwrap();
        assert_eq!(
            std::fs::read_to_string(&rc).unwrap(),
            "# rc\nalias ll='ls -l'\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
