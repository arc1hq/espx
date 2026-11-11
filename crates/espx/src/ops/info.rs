use crate::output;
use espx_core::error::Error;
use espx_core::espflash;
use espx_core::tools::{self, Tool};

pub fn run(port: Option<&str>, json: bool) -> Result<(), Error> {
    tools::ensure(&[Tool::Espflash])?;
    let info = espflash::board_info(port)?;
    if json {
        output::print_json(&info);
    } else {
        output::print_board_info(port, &info);
    }
    Ok(())
}
