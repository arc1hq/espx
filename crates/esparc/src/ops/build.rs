use super::resolve_dir;
use crate::output::{emit, ok, step};
use esparc_core::cargo::{self, Project};
use esparc_core::error::Error;
use esparc_core::event::Event;
use esparc_core::exec::Sink;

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
