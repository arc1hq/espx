use super::build::sink;
use super::monitor;
use crate::output::{self, step};
use espx_core::board::BoardId;
use espx_core::cargo::{self, Project};
use espx_core::config::ProjectConfig;
use espx_core::error::Error;
use espx_core::hub::{FlashOptions, Handle};
use espx_core::paths::resolve_dir;
use espx_core::recover;
use espx_core::watch::{self, Watch};
use std::sync::Arc;

const CLIENT: &str = "espx run";

pub fn run(
    dir: &str,
    port: Option<&str>,
    watch: &Watch,
    json: bool,
    extra: &[String],
) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    let target = monitor::target(&project.dir, port).inspect_err(|error| {
        super::flash::explain(recover::diagnose(error, &[], false).as_ref());
    })?;
    let baud = ProjectConfig::load(&project.dir)?.baud();
    if extra.is_empty() {
        super::build::checked(&project, json, extra)?;
    }
    let hub = Handle::connect(CLIENT);
    if !json && !watch.active() && output::stdin_is_terminal() && !hub.is_remote() {
        step(&format!(
            "building, flashing and monitoring {} on {} (Ctrl+R resets, Ctrl+C exits)",
            project.describe(),
            target.port
        ));
        return cargo::flash(
            &project,
            Some(&target.port),
            baud,
            true,
            true,
            extra,
            sink(false),
        );
    }
    step(&format!(
        "building and flashing {} on {} (cargo espflash flash --release)",
        project.describe(),
        target.port
    ));
    let hub = Arc::new(hub);
    let _server = hub.serve(CLIENT).ok();
    monitor::through(&hub);
    let options = FlashOptions {
        baud,
        extra: extra.to_vec(),
        holder: None,
    };
    let mut needs = None;
    let session = watch::flash_and_open(
        &hub,
        &BoardId(target.id.clone()),
        &project,
        &options,
        &mut |flashing| output::flash_output(flashing, false),
        &mut output::retrying,
        &mut needs,
    )
    .inspect_err(|_| super::flash::explain(needs.as_ref()))?;
    monitor::announce(&target, espx_core::monitor::baud_or_default(None), watch);
    watch::observe(session, watch, &mut monitor::print(json))?;
    Ok(())
}
