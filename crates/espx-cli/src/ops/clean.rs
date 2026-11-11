use crate::output::{ok, step};
use espx_core::cargo::{self, Project};
use espx_core::error::Error;
use espx_core::exec::Sink;
use espx_core::paths::resolve_dir;

pub fn run(dir: &str) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    step(&format!("cleaning {} (cargo clean)", project.name));
    cargo::clean(&project, Sink::Inherit)?;
    ok("build artifacts removed");
    Ok(())
}
