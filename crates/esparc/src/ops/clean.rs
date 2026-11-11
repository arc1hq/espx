use super::resolve_dir;
use crate::output::{ok, step};
use esparc_core::cargo::{self, Project};
use esparc_core::error::Error;
use esparc_core::exec::Sink;

pub fn run(dir: &str) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    step(&format!("cleaning {} (cargo clean)", project.name));
    cargo::clean(&project, Sink::Inherit)?;
    ok("build artifacts removed");
    Ok(())
}
