use crate::output::{emit, ok, step};
use espx_core::cargo::{self, Project};
use espx_core::error::Error;
use espx_core::event::Event;
use espx_core::exec::Sink;
use espx_core::paths::resolve_dir;

pub fn run(dir: &str, json: bool, extra: &[String]) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    step(&format!(
        "building {} (cargo build --release)",
        project.describe()
    ));
    cargo::build(&project, extra, sink(json))?;
    if json {
        emit(&Event::Done);
    } else {
        ok("build complete");
    }
    Ok(())
}

pub fn sink(json: bool) -> Sink<'static> {
    if json {
        Sink::Stderr
    } else {
        Sink::Inherit
    }
}
