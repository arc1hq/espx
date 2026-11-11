use super::build::sink;
use super::monitor::{self, Watch};
use super::resolve_dir;
use crate::output::step;
use esparc_core::cargo::{self, Project};
use esparc_core::error::Error;
use std::io::IsTerminal;

pub fn run(dir: &str, port: Option<&str>, watch: &Watch, extra: &[String]) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    let interactive = std::io::stdin().is_terminal();
    if !watch.active() {
        step(&format!(
            "building, flashing and monitoring {} (Ctrl+R resets, Ctrl+C exits)",
            project.describe()
        ));
        return cargo::flash(&project, port, None, true, interactive, extra, sink(false));
    }
    step(&format!(
        "building and flashing {} (cargo espflash flash --release)",
        project.describe()
    ));
    cargo::flash(
        &project,
        port,
        None,
        false,
        interactive,
        extra,
        sink(watch.json),
    )?;
    monitor::observe_board(
        Some(&project),
        &project.dir,
        port,
        None,
        watch,
        None,
        &mut monitor::print(watch.json),
    )?;
    Ok(())
}
