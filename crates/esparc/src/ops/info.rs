use crate::output;
use esparc_core::error::Error;
use esparc_core::espflash;
use esparc_core::tools::{self, Tool};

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
