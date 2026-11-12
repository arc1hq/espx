use crate::output;
use espx_core::env;
use espx_core::error::Error;

pub fn run() -> Result<(), Error> {
    for line in env::shell_lines()? {
        output::line(&line);
    }
    Ok(())
}
