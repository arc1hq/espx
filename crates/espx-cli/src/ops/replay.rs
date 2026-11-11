use super::monitor::print;
use crate::output::step;
use espx_core::error::Error;
use espx_core::monitor;
use espx_core::watch::{self, Watch};
use std::path::Path;

pub fn run(path: &str, fast: bool, watch: &Watch, json: bool) -> Result<(), Error> {
    let pace = if fast { " flat out" } else { "" };
    step(format!("replaying {path}{pace} {}", watch.describe()).trim_end());
    let session = monitor::replay(Path::new(path), fast)?;
    watch::observe(session, watch, &mut print(json))?;
    Ok(())
}
