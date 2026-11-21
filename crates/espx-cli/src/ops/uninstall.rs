use crate::output::{self, confirm, ok, step, warn};
use espx_core::error::Error;
use espx_core::shell::SHELL_LINE;
use espx_core::uninstall::{self, Inventory, Item, Progress};

pub fn run(selected: &[Item], interactive: bool) -> Result<(), Error> {
    if interactive && !output::stdin_is_terminal() {
        return Err(Error::NotATty("espx uninstall -i"));
    }
    if !interactive && selected.is_empty() {
        return Err(Error::NothingSelected);
    }

    let found = uninstall::inventory(std::env::current_exe().ok());
    let chosen = if interactive {
        ask(&found, selected)
    } else {
        selected.to_vec()
    };
    uninstall::remove(&chosen, &found, &mut print)
}

fn print(progress: Progress) {
    match progress {
        Progress::XtensaRemoving => step("removing Espressif's Rust fork (espup uninstall)"),
        Progress::XtensaRemoved => ok("esp toolchain removed"),
        Progress::XtensaAbsent => ok("esp toolchain not installed"),
        Progress::TargetsRemoving(targets) => {
            step(&format!("rustup target remove {}", targets.join(" ")));
        }
        Progress::TargetsRemoved(targets) => ok(&format!("{} removed", targets.join(", "))),
        Progress::TargetsAbsent => ok("no RISC-V targets installed"),
        Progress::ProbeRemoved { path } => ok(&format!("removed {}", path.display())),
        Progress::ProbeAbsent => ok("probe-rs not installed"),
        Progress::ShellLineRemoved { rc } => {
            ok(&format!("removed `{SHELL_LINE}` from {}", rc.display()));
        }
        Progress::ShellLineAbsent => ok("shell config has no espx line"),
        Progress::HomeRemoved { path } | Progress::BinaryRemoved { path } => {
            ok(&format!("removed {}", path.display()));
        }
        Progress::HomeAbsent { path } => ok(&format!("{} does not exist", path.display())),
    }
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
            Item::Probe => match &found.probe {
                Some(path) => format!("remove probe-rs ({})?", path.display()),
                None => continue,
            },
            Item::Shell => match &found.shell {
                Some(rc) => format!("remove `{SHELL_LINE}` from {}?", rc.display()),
                None => continue,
            },
            Item::Home => match &found.home {
                Some(home) => format!("remove {} (tools, export file, cache)?", home.display()),
                None => continue,
            },
            Item::Binary => match &found.binary {
                Some(exe) => format!("remove espx itself ({})?", exe.display()),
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
