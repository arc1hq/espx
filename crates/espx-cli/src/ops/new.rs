use crate::output::{ok, step};
use espx_core::error::Error;
use espx_core::exec::Sink;
use espx_core::paths::resolve_dir;
use espx_core::scaffold::{self, NewProject};
use std::io::IsTerminal;

pub fn run(
    name: &str,
    chip: Option<&str>,
    board: Option<&str>,
    dir: &str,
    port: Option<&str>,
    options: &[String],
    interactive: bool,
) -> Result<(), Error> {
    if interactive && !std::io::stdin().is_terminal() {
        return Err(Error::NotATty("espx new -i"));
    }
    let target = scaffold::resolve(chip, board)?;
    let directory = resolve_dir(dir);
    step(&format!(
        "creating {name} for the {} with esp-generate",
        target.chip.name
    ));
    let project = scaffold::create(
        target,
        &NewProject {
            name,
            dir: &directory,
            port,
            options,
            interactive,
        },
        Sink::Inherit,
    )?;
    ok(&format!("created {}", project.display()));
    ok(&format!("next: cd {name} && espx run"));
    Ok(())
}
