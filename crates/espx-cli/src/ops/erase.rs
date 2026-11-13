use super::monitor;
use crate::output::{ok, step};
use espx_core::board::BoardId;
use espx_core::config;
use espx_core::error::Error;
use espx_core::espflash;
use espx_core::exec::Sink;
use espx_core::hub::Handle;
use espx_core::tools::{self, Tool};

pub fn run(port: Option<&str>) -> Result<(), Error> {
    tools::ensure(&[Tool::Espflash])?;
    let hub = Handle::connect("espx erase");
    step("erasing flash");
    if hub.is_remote() {
        let target = config::resolve_board(None, port)?;
        monitor::through(&hub);
        hub.borrow(&BoardId(target.id), None, |port| {
            espflash::erase_flash(Some(&port.path), Sink::Inherit)
        })?;
    } else {
        espflash::erase_flash(port, Sink::Inherit)?;
    }
    ok("flash erased");
    Ok(())
}
