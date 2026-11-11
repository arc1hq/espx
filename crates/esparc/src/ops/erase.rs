use crate::output::{ok, step};
use esparc_core::error::Error;
use esparc_core::espflash;
use esparc_core::exec::Sink;
use esparc_core::tools::{self, Tool};

pub fn run(port: Option<&str>) -> Result<(), Error> {
    tools::ensure(&[Tool::Espflash])?;
    step("erasing flash");
    espflash::erase_flash(port, Sink::Inherit)?;
    ok("flash erased");
    Ok(())
}
