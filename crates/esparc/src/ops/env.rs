use esparc_core::env;
use esparc_core::error::Error;

pub fn run() -> Result<(), Error> {
    for line in env::shell_lines()? {
        println!("{line}");
    }
    Ok(())
}
