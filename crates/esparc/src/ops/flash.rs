use super::build::sink;
use super::monitor::{self, Watch};
use super::resolve_dir;
use crate::output::{emit, ok, step};
use esparc_core::cargo::{self, Project};
use esparc_core::error::Error;
use esparc_core::event::Event;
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
        return Err(Error::NotATty("esparc flash -i"));
    }
    let project = Project::open(&resolve_dir(dir))?;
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
        let watch = Watch::new(None, None, json)?;
        monitor::observe_board(
            Some(&project),
            &project.dir,
            port,
            None,
            &watch,
            None,
            &mut monitor::print(json),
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
