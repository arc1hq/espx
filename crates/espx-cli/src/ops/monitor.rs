use crate::output::{emit, print_event, step};
use espx_core::cargo::Project;
use espx_core::error::Error;
use espx_core::espflash;
use espx_core::event::Event;
use espx_core::monitor;
use espx_core::paths::resolve_dir;
use espx_core::tools::{self, Tool};
use espx_core::watch::{self, Watch};
use std::io::IsTerminal;
use std::path::Path;

pub fn run(
    dir: &str,
    port: Option<&str>,
    baud: Option<u32>,
    watch: &Watch,
    json: bool,
    record: Option<&str>,
    extra: &[String],
) -> Result<(), Error> {
    let dir = resolve_dir(dir);
    let project = Project::open(&dir).ok();
    if json || watch.active() || record.is_some() {
        if !extra.is_empty() {
            return Err(Error::MonitorExtraArgs);
        }
        observe_board(
            project.as_ref(),
            &dir,
            port,
            baud,
            watch,
            record.map(Path::new),
            json,
        )?;
        return Ok(());
    }
    tools::ensure(&[Tool::Espflash])?;
    let elf = project.as_ref().and_then(Project::release_binary);
    let defmt = project.as_ref().is_some_and(|project| project.defmt);
    let interactive = std::io::stdin().is_terminal();
    let hint = if interactive {
        " (Ctrl+R resets, Ctrl+C exits)"
    } else {
        ""
    };
    step(&format!("monitoring{}{hint}", where_at(port, baud)));
    espflash::monitor(port, baud, elf.as_deref(), defmt, interactive, extra)
}

pub fn print(json: bool) -> impl FnMut(&Event) -> Result<(), Error> {
    move |event| {
        if json {
            emit(event);
        } else {
            print_event(event);
        }
        Ok(())
    }
}

pub fn observe_board(
    project: Option<&Project>,
    dir: &Path,
    port: Option<&str>,
    baud: Option<u32>,
    watch: &Watch,
    record: Option<&Path>,
    json: bool,
) -> Result<Event, Error> {
    let port = if let Some(port) = port {
        port.to_string()
    } else {
        tools::ensure(&[Tool::Espflash])?;
        espflash::pick_port(Some(dir))?
    };
    let baud = monitor::baud_or_default(baud);
    step(
        format!(
            "monitoring{} {}",
            where_at(Some(&port), Some(baud)),
            watch.describe()
        )
        .trim_end(),
    );
    if let Some(record) = record {
        step(&format!("recording to {}", record.display()));
    }
    let session = watch::open_board(project, &port, Some(baud), record)?;
    watch::observe(session, watch, &mut print(json))
}

fn where_at(port: Option<&str>, baud: Option<u32>) -> String {
    let port = port.map_or_else(String::new, |p| format!(" {p}"));
    let baud = baud.map_or_else(String::new, |b| format!(" at {b} baud"));
    format!("{port}{baud}")
}
