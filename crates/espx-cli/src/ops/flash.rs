use super::build::sink;
use super::monitor;
use crate::output::{self, emit, ok, step};
use espx_core::board::BoardId;
use espx_core::cargo::{self, Project};
use espx_core::config::{BoardTarget, ProjectConfig};
use espx_core::error::Error;
use espx_core::event::Event;
use espx_core::hub::{FlashOptions, Handle};
use espx_core::paths::resolve_dir;
use espx_core::recover::{self, NeedsHuman};
use espx_core::watch::{self, Watch};
use std::sync::Arc;

const CLIENT: &str = "espx flash";

pub fn run(
    dir: &str,
    port: Option<&str>,
    baud: Option<u32>,
    monitor: bool,
    interactive: bool,
    json: bool,
    extra: &[String],
) -> Result<(), Error> {
    let terminal = output::stdin_is_terminal();
    if interactive && !terminal {
        return Err(Error::NotATty("espx flash -i"));
    }
    let project = Project::open(&resolve_dir(dir))?;
    let baud = baud.or(ProjectConfig::load(&project.dir)?.baud());
    let target = match monitor::target(&project.dir, port) {
        Ok(target) => Some(target),
        Err(Error::PortRequired { .. }) if interactive => None,
        Err(e) => {
            explain(recover::diagnose(&e, &[], false).as_ref());
            return Err(e);
        }
    };
    if extra.is_empty() {
        super::build::checked(&project, json, extra)?;
    }
    let where_ = target
        .as_ref()
        .map_or_else(String::new, |t| format!(" to {}", t.port));
    step(&format!(
        "flashing {}{where_} (cargo espflash flash --release)",
        project.describe()
    ));
    let port = target.as_ref().map(|target| target.port.as_str());
    let hub = Handle::connect(CLIENT);
    if monitor && !json && terminal && !hub.is_remote() {
        return outside(&hub, target.as_ref(), port, |port| {
            cargo::flash(&project, port, baud, true, true, extra, sink(false))
        });
    }
    let options = FlashOptions {
        baud,
        extra: extra.to_vec(),
        holder: None,
    };
    let mut needs = None;
    if let (true, Some(target)) = (monitor, &target) {
        let hub = Arc::new(hub);
        let _server = hub.serve(CLIENT).ok();
        monitor::through(&hub);
        let session = watch::flash_and_open(
            &hub,
            &BoardId(target.id.clone()),
            &project,
            &options,
            &mut |flashing| output::flash_output(flashing, false),
            &mut output::retrying,
            &mut needs,
        )
        .inspect_err(|_| explain(needs.as_ref()))?;
        let watch = Watch::default();
        monitor::announce(target, espx_core::monitor::baud_or_default(None), &watch);
        watch::observe(session, &watch, &mut monitor::print(json))?;
        return Ok(());
    }
    match &target {
        Some(target) if !interactive => {
            if hub.is_remote() {
                monitor::through(&hub);
            }
            watch::flash_retrying(
                &hub,
                &BoardId(target.id.clone()),
                &project,
                &options,
                &mut |flashing| output::flash_output(flashing, json),
                &mut output::retrying,
                &mut needs,
            )
            .inspect_err(|_| explain(needs.as_ref()))?;
        }
        _ => outside(&hub, target.as_ref(), port, |port| {
            cargo::flash(&project, port, baud, false, interactive, extra, sink(json))
        })?,
    }
    if json {
        emit(&Event::Done);
    } else {
        ok("flashed");
    }
    Ok(())
}

pub fn outside<T>(
    hub: &Handle,
    target: Option<&BoardTarget>,
    port: Option<&str>,
    work: impl FnOnce(Option<&str>) -> Result<T, Error>,
) -> Result<T, Error> {
    let Some(target) = target else {
        return work(port);
    };
    let mut work = Some(work);
    let borrowed = hub.borrow(&BoardId(target.id.clone()), None, |borrowed| {
        work.take().map_or_else(
            || Err(Error::BoardNotAttached(target.id.clone())),
            |work| work(Some(&borrowed.path)),
        )
    });
    match (borrowed, work) {
        (Err(Error::BoardNotAttached(_)), Some(work)) => work(Some(&target.port)),
        (result, _) => result,
    }
}

pub fn explain(needs: Option<&NeedsHuman>) {
    if let Some(needs) = needs {
        output::needs_human(needs);
    }
}
