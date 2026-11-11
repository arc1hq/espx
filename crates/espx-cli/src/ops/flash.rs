use super::build::sink;
use super::monitor;
use crate::output::{emit, ok, step};
use espx_core::cargo::{self, Project};
use espx_core::config::ProjectConfig;
use espx_core::error::Error;
use espx_core::event::Event;
use espx_core::paths::resolve_dir;
use espx_core::watch::Watch;
use std::io::IsTerminal;

pub fn run(
    dir: &str,
    port: Option<&str>,
    baud: Option<u32>,
    monitor: bool,
    interactive: bool,
    json: bool,
    extra: &[String],
) -> Result<(), Error> {
    if interactive && !std::io::stdin().is_terminal() {
        return Err(Error::NotATty("espx flash -i"));
    }
    let project = Project::open(&resolve_dir(dir))?;
    let baud = baud.or(ProjectConfig::load(&project.dir)?.baud());
    if extra.is_empty() {
        super::build::checked(&project, json, extra)?;
    }
    let where_ = port.map_or_else(String::new, |p| format!(" to {p}"));
    step(&format!(
        "flashing {}{where_} (cargo espflash flash --release)",
        project.describe()
    ));
    if monitor && !json {
        let interactive = interactive || std::io::stdin().is_terminal();
        return cargo::flash(&project, port, baud, true, interactive, extra, sink(false));
    }
    cargo::flash(&project, port, baud, false, interactive, extra, sink(json))?;
    if monitor {
        monitor::observe_board(
            Some(&project),
            &project.dir,
            port,
            None,
            &Watch::default(),
            None,
            json,
        )?;
        return Ok(());
    }
    if json {
        emit(&Event::Done);
    } else {
        ok("flashed");
    }
    Ok(())
}
