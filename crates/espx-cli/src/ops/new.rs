use crate::output::{ok, step};
use espx_core::error::Error;
use espx_core::exec::Sink;
use espx_core::paths::resolve_dir;
use espx_core::scaffold::{self, NewProject};
use std::io::IsTerminal;

#[derive(Clone, Copy)]
pub struct Args<'a> {
    pub name: &'a str,
    pub chip: Option<&'a str>,
    pub board: Option<&'a str>,
    pub dir: &'a str,
    pub port: Option<&'a str>,
    pub board_id: Option<&'a str>,
    pub options: &'a [String],
    pub interactive: bool,
}

pub fn run(args: &Args) -> Result<(), Error> {
    let Args {
        name,
        chip,
        board,
        dir,
        port,
        board_id,
        options,
        interactive,
    } = *args;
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
            board_id,
            options,
            interactive,
        },
        Sink::Inherit,
    )?;
    ok(&format!("created {}", project.display()));
    if let Some(id) = board_id {
        ok(&format!("bound to board {id} in espx.toml"));
    }
    ok("wrote AGENTS.md: the espx loop, the board's pins and the esp-hal version for coding agents");
    ok(&format!("next: cd {name} && espx run"));
    Ok(())
}
