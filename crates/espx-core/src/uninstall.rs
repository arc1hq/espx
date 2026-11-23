use crate::bundle;
use crate::chips;
use crate::error::Error;
use crate::fetch;
use crate::paths;
use crate::rustup;
use crate::shell;
use crate::tools::{self, Tool};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Xtensa,
    Targets,
    Probe,
    Shell,
    Home,
    Binary,
}

impl Item {
    pub const ALL: [Item; 6] = [
        Item::Xtensa,
        Item::Targets,
        Item::Probe,
        Item::Shell,
        Item::Home,
        Item::Binary,
    ];
}

pub fn select(all: bool, flags: [bool; 6]) -> Vec<Item> {
    if all {
        return Item::ALL.to_vec();
    }
    Item::ALL
        .into_iter()
        .zip(flags)
        .filter_map(|(item, on)| on.then_some(item))
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct Inventory {
    pub home: Option<PathBuf>,
    pub xtensa: bool,
    pub targets: Vec<String>,
    pub probe: Option<PathBuf>,
    pub shell: Option<PathBuf>,
    pub binary: Option<PathBuf>,
}

pub fn inventory(binary: Option<PathBuf>) -> Inventory {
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
        probe: Some(Tool::ProbeRs.path()).filter(|path| path.is_file()),
        shell: shell::rc_file().ok().filter(|rc| shell::has_line(rc)),
        binary,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    XtensaRemoving,
    XtensaRemoved,
    XtensaAbsent,
    TargetsRemoving(Vec<String>),
    TargetsRemoved(Vec<String>),
    TargetsAbsent,
    ProbeRemoved { path: PathBuf },
    ProbeAbsent,
    ShellLineRemoved { rc: PathBuf },
    ShellLineAbsent,
    HomeRemoved { path: PathBuf },
    HomeAbsent { path: PathBuf },
    BinaryRemoved { path: PathBuf },
}

pub type ProgressSink<'a> = &'a mut dyn FnMut(Progress);

pub fn remove(chosen: &[Item], found: &Inventory, progress: ProgressSink) -> Result<(), Error> {
    if chosen.contains(&Item::Xtensa) {
        if found.xtensa {
            progress(Progress::XtensaRemoving);
            remove_xtensa()?;
            progress(Progress::XtensaRemoved);
        } else {
            progress(Progress::XtensaAbsent);
        }
    }
    if chosen.contains(&Item::Targets) {
        if found.targets.is_empty() {
            progress(Progress::TargetsAbsent);
        } else {
            let targets: Vec<&str> = found.targets.iter().map(String::as_str).collect();
            progress(Progress::TargetsRemoving(found.targets.clone()));
            rustup::remove_targets(&targets)?;
            progress(Progress::TargetsRemoved(found.targets.clone()));
        }
    }
    if chosen.contains(&Item::Probe) {
        match &found.probe {
            Some(path) => {
                fetch::remove_program(path).map_err(|source| Error::InstallFailed {
                    path: path.display().to_string(),
                    source,
                })?;
                progress(Progress::ProbeRemoved { path: path.clone() });
            }
            None => progress(Progress::ProbeAbsent),
        }
    }
    if chosen.contains(&Item::Shell) {
        match &found.shell {
            Some(rc) => {
                shell::remove_line(rc)?;
                progress(Progress::ShellLineRemoved { rc: rc.clone() });
            }
            None => progress(Progress::ShellLineAbsent),
        }
    }
    if chosen.contains(&Item::Home) {
        match &found.home {
            Some(home) => {
                remove_home(home)?;
                progress(Progress::HomeRemoved { path: home.clone() });
            }
            None => progress(Progress::HomeAbsent {
                path: paths::home(),
            }),
        }
    }
    if chosen.contains(&Item::Binary) {
        let exe = found.binary.clone().ok_or_else(|| {
            Error::CommandFailed("could not locate the espx binary; remove it yourself".to_string())
        })?;
        let exe = match bundle::app_of(&paths::canonical_or(exe.clone())) {
            Some(app) if bundle::linked_cli(&app) => bundle::cli_link(),
            Some(_) if chosen.contains(&Item::Home) => {
                progress(Progress::BinaryRemoved {
                    path: bundle::cli_link(),
                });
                return Ok(());
            }
            Some(app) => {
                return Err(Error::CommandFailed(format!(
                    "this espx is the command-line tool inside {}; it goes when you delete the app",
                    app.display()
                )))
            }
            None => exe,
        };
        let removed_with_home = chosen.contains(&Item::Home) && !exe.exists();
        if !removed_with_home {
            fetch::remove_program(&exe).map_err(|source| Error::InstallFailed {
                path: exe.display().to_string(),
                source,
            })?;
        }
        progress(Progress::BinaryRemoved { path: exe });
    }
    Ok(())
}

fn remove_home(home: &Path) -> Result<(), Error> {
    if cfg!(windows) {
        let running = std::env::current_exe().map(paths::canonical_or);
        let inside = paths::canonical_or(home.to_path_buf());
        if let Ok(exe) = running.as_ref().map(PathBuf::as_path) {
            if exe.starts_with(&inside) {
                fetch::remove_program_from(exe, inside.parent().unwrap_or(&inside))?;
            }
        }
    }
    std::fs::remove_dir_all(home)?;
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_select_items_in_a_fixed_order() {
        assert_eq!(select(true, [false; 6]), Item::ALL.to_vec());
        assert_eq!(
            select(false, [false, true, true, false, true, false]),
            vec![Item::Targets, Item::Probe, Item::Home]
        );
        assert!(select(false, [false; 6]).is_empty());
    }
}
