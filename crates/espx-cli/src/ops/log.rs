use crate::output;
use espx_core::audit;
use espx_core::error::Error;

pub fn run(json: bool, tail: Option<usize>) -> Result<(), Error> {
    let entries = audit::read(tail)?;
    if json {
        output::print_json(&entries);
    } else {
        output::print_log(&entries);
    }
    Ok(())
}
