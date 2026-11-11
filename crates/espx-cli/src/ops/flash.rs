use super::build::sink;
use super::monitor;
use crate::output::{emit, ok, step, tool_line};
use espx_core::board::BoardId;
use espx_core::cargo::{self, Project};
use espx_core::config::ProjectConfig;
use espx_core::error::Error;
use espx_core::event::Event;
use espx_core::hub::{FlashOptions, Hub};
use espx_core::paths::resolve_dir;
use espx_core::watch::{self, Watch};
use std::io::IsTerminal;
use std::sync::Arc;

pub fn run(
    dir: &str,
    port: Option<&str>,
    baud: Option<u32>,
    monitor: bool,
    interactive: bool,
    json: bool,
    extra: &[String],
) -> Result<(), Error> {
    let terminal = std::io::stdin().is_terminal();
    if interactive && !terminal {
        return Err(Error::NotATty("espx flash -i"));
    }
    let project = Project::open(&resolve_dir(dir))?;
    let baud = baud.or(ProjectConfig::load(&project.dir)?.baud());
    let target = match monitor::target(&project.dir, port) {
        Ok(target) => Some(target),
        Err(Error::PortRequired { .. }) if interactive => None,
        Err(e) => return Err(e),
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
    if monitor && !json && terminal {
        return cargo::flash(&project, port, baud, true, true, extra, sink(false));
    }
    if let (true, Some(target)) = (monitor, &target) {
        let hub = Arc::new(Hub::new());
        let options = FlashOptions {
            baud,
            extra: extra.to_vec(),
            holder: None,
        };
        let session = watch::flash_and_open(
            &hub,
            &BoardId(target.id.clone()),
            &project,
            options,
            &mut tool_line,
        )?;
        let watch = Watch::default();
        monitor::announce(target, espx_core::monitor::baud_or_default(None), &watch);
        watch::observe(session, &watch, &mut monitor::print(json))?;
        return Ok(());
    }
    cargo::flash(&project, port, baud, false, interactive, extra, sink(json))?;
    if json {
        emit(&Event::Done);
    } else {
        ok("flashed");
    }
    Ok(())
}
