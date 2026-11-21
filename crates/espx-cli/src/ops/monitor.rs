use crate::output::{self, emit, print_event, step, warn};
use espx_core::board::BoardId;
use espx_core::cargo::Project;
use espx_core::config::{self, BoardTarget};
use espx_core::error::Error;
use espx_core::espflash;
use espx_core::event::Event;
use espx_core::hub::{Handle, MonitorOptions};
use espx_core::monitor;
use espx_core::paths::resolve_dir;
use espx_core::tools::{self, Tool};
use espx_core::watch::{self, Watch};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Args<'a> {
    pub dir: &'a str,
    pub port: Option<&'a str>,
    pub baud: Option<u32>,
    pub watch: &'a Watch,
    pub json: bool,
    pub record: Option<&'a str>,
    pub input: bool,
    pub extra: &'a [String],
}

pub fn run(args: &Args) -> Result<(), Error> {
    let dir = resolve_dir(args.dir);
    let project = Project::open(&dir).ok();
    let target = config::resolve_board(Some(&dir), args.port)?;
    let flagged = args.json || args.watch.active() || args.record.is_some() || args.input;
    let terminal = output::stdin_is_terminal();
    let hub = Handle::connect(CLIENT);
    let served = hub.is_remote() && args.extra.is_empty();
    if flagged || served || (!terminal && args.extra.is_empty()) {
        if !args.extra.is_empty() {
            return Err(Error::MonitorExtraArgs);
        }
        let hub = Arc::new(hub);
        let _server = hub.serve(CLIENT).ok();
        through(&hub);
        let board = BoardId(target.id.clone());
        let baud = monitor::baud_or_default(args.baud);
        announce(&target, baud, args.watch);
        if let Some(record) = args.record {
            step(&format!("recording to {record}"));
        }
        let options = MonitorOptions {
            baud: Some(baud),
            record: args.record.map(PathBuf::from),
            ..MonitorOptions::for_project(project.as_ref())
        };
        let session = watch::open_board(&hub, &board, options)?;
        if args.input {
            forward_input(&hub, board);
        }
        watch::observe(session, args.watch, &mut print(args.json))?;
        return Ok(());
    }
    tools::ensure(&[Tool::Espflash])?;
    let elf = project.as_ref().and_then(Project::release_binary);
    let defmt = project.as_ref().is_some_and(|project| project.defmt);
    let hint = if terminal {
        " (Ctrl+R resets, Ctrl+C exits)"
    } else {
        ""
    };
    step(&format!("monitoring{}{hint}", where_at(&target, args.baud)));
    super::flash::outside(&hub, Some(&target), None, |port| {
        espflash::monitor(port, args.baud, elf.as_deref(), defmt, terminal, args.extra)
    })
}

const CLIENT: &str = "espx monitor";

pub fn through(hub: &Handle) {
    if let Some(server) = hub.server() {
        step(&format!("{server} holds the boards; going through it"));
    }
}

fn forward_input(hub: &Arc<Handle>, board: BoardId) {
    let hub = Arc::clone(hub);
    std::thread::spawn(move || {
        output::forward_stdin(|line| {
            if let Err(e) = hub.write(&board, format!("{line}\n").as_bytes()) {
                warn(&format!("not sent: {e}"));
            }
            true
        });
    });
}

pub fn print(json: bool) -> impl FnMut(&Event) -> Result<(), Error> {
    move |event| {
        if json {
            emit(event);
        } else {
            print_event(event);
        }
        Ok(())
    }
}

pub fn target(dir: &Path, port: Option<&str>) -> Result<BoardTarget, Error> {
    config::resolve_board(Some(dir), port)
}

pub fn announce(target: &BoardTarget, baud: u32, watch: &Watch) {
    step(
        format!(
            "monitoring{} {}",
            where_at(target, Some(baud)),
            watch.describe()
        )
        .trim_end(),
    );
}

fn where_at(target: &BoardTarget, baud: Option<u32>) -> String {
    let name = target
        .name
        .as_ref()
        .map_or_else(String::new, |name| format!(" ({name})"));
    let baud = baud.map_or_else(String::new, |b| format!(" at {b} baud"));
    format!(" {}{name}{baud}", target.port)
}
