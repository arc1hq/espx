use super::monitor::{self, Watch};
use crate::output::step;
use esparc_core::error::Error;
use esparc_core::monitor as core_monitor;
use std::path::Path;

pub fn run(path: &str, fast: bool, watch: &Watch) -> Result<(), Error> {
    let pace = if fast { " flat out" } else { "" };
    step(format!("replaying {path}{pace} {}", watch.describe()).trim_end());
    let session = core_monitor::replay(Path::new(path), fast)?;
    monitor::observe(session, watch, &mut monitor::print(watch.json))?;
    Ok(())
}
