use super::build::sink;
use super::monitor;
use crate::output::step;
use espx_core::cargo::{self, Project};
use espx_core::error::Error;
use espx_core::paths::resolve_dir;
use espx_core::watch::Watch;
use std::io::IsTerminal;

pub fn run(
    dir: &str,
    port: Option<&str>,
    watch: &Watch,
    json: bool,
    extra: &[String],
) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    if extra.is_empty() {
        super::build::checked(&project, json, extra)?;
    }
    let interactive = std::io::stdin().is_terminal();
    if !json && !watch.active() {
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
    cargo::flash(&project, port, None, false, interactive, extra, sink(json))?;
    monitor::observe_board(Some(&project), &project.dir, port, None, watch, None, json)?;
    Ok(())
}
