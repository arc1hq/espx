use super::monitor;
use crate::output;
use espx_core::board::BoardId;
use espx_core::config;
use espx_core::error::Error;
use espx_core::espflash;
use espx_core::hub::Handle;
use espx_core::tools::{self, Tool};

pub fn run(port: Option<&str>, json: bool) -> Result<(), Error> {
    tools::ensure(&[Tool::Espflash])?;
    let hub = Handle::connect("espx info");
    let info = if hub.is_remote() {
        let target = config::resolve_board(None, port)?;
        monitor::through(&hub);
        hub.borrow(&BoardId(target.id), None, |port| {
            espflash::board_info(Some(&port.path))
        })?
    } else {
        espflash::board_info(port)?
    };
    if json {
        output::print_json(&info);
    } else {
        output::print_board_info(port, &info);
    }
    Ok(())
}
