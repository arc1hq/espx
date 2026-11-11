use crate::output::{ok, step};
use espx_core::error::Error;
use espx_core::espflash;
use espx_core::exec::Sink;
use espx_core::tools::{self, Tool};

pub fn run(port: Option<&str>) -> Result<(), Error> {
    tools::ensure(&[Tool::Espflash])?;
    step("erasing flash");
    espflash::erase_flash(port, Sink::Inherit)?;
    ok("flash erased");
    Ok(())
}
