use crate::output::{emit, ok, print_event, step};
use espx_core::cargo::{self, Project};
use espx_core::error::Error;
use espx_core::event::Event;
use espx_core::exec::Sink;
use espx_core::paths::resolve_dir;
use std::io::IsTerminal;

pub fn run(dir: &str, json: bool, extra: &[String]) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    step(&format!(
        "building {} (cargo build --release)",
        project.describe()
    ));
    checked(&project, json, extra)?;
    if json {
        emit(&Event::Done);
    } else {
        ok("build complete");
    }
    Ok(())
}

pub fn checked(project: &Project, json: bool, extra: &[String]) -> Result<(), Error> {
    let color = !json && std::io::stderr().is_terminal();
    cargo::build(project, extra, color, None, sink(json), &mut |event| {
        if json {
            emit(event);
        } else {
            print_event(event);
        }
    })?;
    Ok(())
}

pub fn sink(json: bool) -> Sink<'static> {
    if json {
        Sink::Stderr
    } else {
        Sink::Inherit
    }
}
