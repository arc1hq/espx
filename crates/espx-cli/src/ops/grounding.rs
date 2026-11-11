use crate::output;
use espx_core::paths::resolve_dir;
use espx_core::{boards, cargo::Project, deps, examples, Error};

pub fn boards(json: bool) {
    if json {
        output::print_json(&boards::BOARDS);
    } else {
        output::print_boards(boards::BOARDS);
    }
}
pub fn board(id: &str, json: bool) -> Result<(), Error> {
    let board = boards::find(id)?;
    if json {
        output::print_json(board);
    } else {
        output::print_board(board);
    }
    Ok(())
}
pub fn deps(dir: &str, json: bool) -> Result<(), Error> {
    let deps = deps::read(&Project::open(&resolve_dir(dir))?)?;
    if json {
        output::print_json(&deps);
    } else {
        output::print_deps(&deps);
    }
    Ok(())
}
pub fn examples(dir: &str, name: Option<&str>) -> Result<(), Error> {
    output::print_source(&examples::read(&Project::open(&resolve_dir(dir))?, name)?);
    Ok(())
}
