use crate::output;
use espx_core::cargo::Project;
use espx_core::footprint::{self, Query};
use espx_core::paths::resolve_dir;
use espx_core::Error;

pub fn size(dir: &str, query: &Query, json: bool) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    let narrowed = footprint::of_project(&project)?.narrow(query)?;
    if json {
        output::print_json(&narrowed);
    } else {
        output::print_footprint(&project, &narrowed, query);
    }
    Ok(())
}
