mod cli;
mod ops;
mod output;

use clap::Parser;
use cli::{AgentAction, BoardsAction, Cli, Command, MemoryAction};
use espx_core::uninstall;
use espx_core::watch::Watch;
use espx_core::Error;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();

    let announce_updates = !matches!(
        cli.command,
        Command::Update { .. } | Command::Doctor { .. } | Command::Mcp { .. }
    );

    let result = run(cli.command);
    if announce_updates {
        ops::update::announce();
    }

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Error::Interrupted) => ExitCode::from(130),
        Err(e @ Error::Timeout { .. }) => {
            output::error(&e);
            ExitCode::from(124)
        }
        Err(e) => {
            output::error(&e);
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<(), Error> {
    match command {
        Command::New {
            name,
            chip,
            board,
            dir,
            port,
            board_id,
            options,
            interactive,
        } => ops::new::run(&ops::new::Args {
            name: &name,
            chip: chip.as_deref(),
            board: board.as_deref(),
            dir: &dir,
            port: port.as_deref(),
            board_id: board_id.as_deref(),
            options: &options,
            interactive,
        }),
        Command::Build { dir, json, extra } => ops::build::run(&dir, json, &extra),
        Command::Flash {
            dir,
            port,
            baud,
            monitor,
            interactive,
            json,
            extra,
        } => ops::flash::run(
            &dir,
            port.as_deref(),
            baud,
            monitor,
            interactive,
            json,
            &extra,
        ),
        Command::Run {
            dir,
            port,
            until,
            expect,
            reject,
            timeout,
            json,
            extra,
        } => {
            let watch = script(until, expect, &reject, timeout.as_deref())?;
            ops::run::run(&dir, port.as_deref(), &watch, json, &extra)
        }
        Command::Monitor {
            dir,
            port,
            baud,
            until,
            expect,
            reject,
            timeout,
            json,
            record,
            input,
            extra,
        } => {
            let watch = script(until, expect, &reject, timeout.as_deref())?;
            ops::monitor::run(&ops::monitor::Args {
                dir: &dir,
                port: port.as_deref(),
                baud,
                watch: &watch,
                json,
                record: record.as_deref(),
                input,
                extra: &extra,
            })
        }
        Command::Replay {
            path,
            fast,
            until,
            expect,
            reject,
            timeout,
            json,
        } => {
            let watch = script(until, expect, &reject, timeout.as_deref())?;
            ops::replay::run(&path, fast, &watch, json)
        }
        Command::Erase { port } => ops::erase::run(port.as_deref()),
        Command::Clean { dir } => ops::clean::run(&dir),
        Command::Info { port, json } => ops::info::run(port.as_deref(), json),
        other => run_tooling(other),
    }
}

fn script(
    until: Option<String>,
    mut expect: Vec<String>,
    reject: &[String],
    timeout: Option<&str>,
) -> Result<Watch, Error> {
    expect.extend(until);
    Watch::script(&expect, reject, timeout)
}

fn memory(action: MemoryAction) -> Result<(), Error> {
    match action {
        MemoryAction::Size {
            dir,
            region,
            krate,
            top,
            json,
        } => ops::memory::size(
            &dir,
            &espx_core::footprint::Query {
                region,
                section: None,
                krate,
                top: Some(top),
            },
            json,
        ),
        MemoryAction::Partitions { dir, port, json } => {
            ops::memory::partitions(&dir, port.as_deref(), json)
        }
        MemoryAction::Firmware { dir, port, json } => {
            ops::memory::firmware(&dir, port.as_deref(), json)
        }
        MemoryAction::Dump {
            address,
            length,
            output,
            dir,
            port,
        } => ops::memory::dump(&dir, port.as_deref(), address, length, output.as_deref()),
        MemoryAction::Peek {
            what,
            kind,
            length,
            watch,
            rate,
            chip,
            dir,
            port,
            json,
        } => ops::memory::peek(
            &ops::memory::Live {
                dir: &dir,
                port: port.as_deref(),
                chip: chip.as_deref(),
                watch,
                rate,
                json,
            },
            &what,
            kind,
            length,
        ),
        MemoryAction::Pins {
            watch,
            rate,
            chip,
            dir,
            port,
            json,
        } => ops::memory::pins(&ops::memory::Live {
            dir: &dir,
            port: port.as_deref(),
            chip: chip.as_deref(),
            watch,
            rate,
            json,
        }),
    }
}

fn run_tooling(command: Command) -> Result<(), Error> {
    match command {
        Command::Devices {
            all,
            probe,
            watch,
            json,
        } => {
            if watch {
                ops::devices::watch(json)
            } else {
                ops::devices::run(all, probe, json)
            }
        }
        Command::Chips { json } => {
            if json {
                output::print_json(&espx_core::chips::CHIPS);
            } else {
                output::print_chips(&espx_core::chips::CHIPS);
            }
            Ok(())
        }
        Command::Boards {
            action: Some(BoardsAction::Name { board, name }),
            ..
        } => ops::boards::name(&board, &name),
        Command::Boards { json, action: None } => {
            ops::grounding::boards(json);
            Ok(())
        }
        Command::Log { json, tail } => ops::log::run(json, tail),
        Command::Agent {
            dir,
            json,
            action: None,
        } => ops::agent::show(&dir, json),
        Command::Agent {
            dir,
            json,
            action:
                Some(AgentAction::Set {
                    boards,
                    no_boards,
                    bound_board,
                    flash,
                    erase,
                }),
        } => ops::agent::set(
            &dir,
            json,
            &ops::agent::change(boards, no_boards, bound_board, flash, erase),
        ),
        Command::Agent {
            dir,
            json,
            action: Some(AgentAction::Allow { action, board }),
        } => ops::agent::allow(&dir, json, action, board.as_deref()),
        Command::Board { id, json } => ops::grounding::board(&id, json),
        Command::Deps { dir, json } => ops::grounding::deps(&dir, json),
        Command::Memory { action } => memory(action),
        Command::Doctor { json } => {
            ops::doctor::run(json);
            Ok(())
        }
        Command::Update {
            check,
            force,
            quiet,
        } => ops::update::run(check, force, quiet),
        Command::Setup { chip, shell, probe } => ops::setup::run(chip.as_deref(), shell, probe),
        Command::Uninstall {
            home,
            xtensa,
            targets,
            probe,
            shell,
            binary,
            all,
            interactive,
        } => {
            let selected = uninstall::select(all, [xtensa, targets, probe, shell, home, binary]);
            ops::uninstall::run(&selected, interactive)
        }
        Command::Env => ops::env::run(),
        Command::Context { dir, board, json } => ops::mcp::context(&dir, board.as_deref(), json),
        Command::Mcp { action: None } => espx_mcp::run(),
        Command::Mcp {
            action: Some(cli::McpAction::Install { client, print }),
        } => ops::mcp::install(client, print),
        Command::New { .. }
        | Command::Build { .. }
        | Command::Flash { .. }
        | Command::Run { .. }
        | Command::Monitor { .. }
        | Command::Replay { .. }
        | Command::Erase { .. }
        | Command::Clean { .. }
        | Command::Info { .. } => Ok(()),
    }
}
