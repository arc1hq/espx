use crate::console::{kilobytes, Console, Entry, Note};
use crate::stream;
use espx_core::board::BoardId;
use espx_core::cargo::{self, Diagnostic, Project};
use espx_core::config::{self, ProjectConfig};
use espx_core::event::{now_ms, Event, Frame};
use espx_core::exec::Sink;
use espx_core::hub::{FlashOptions, Hub, MonitorOptions, Sequenced};
use espx_core::recover::{self, NeedsHuman};
use espx_core::size::Size;
use espx_core::tools::{self, Tool};
use espx_core::Error;
use gpui::{AppContext, Context, Entity, Task};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

pub const HOLDER: &str = "espx desktop";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Building {
        crates: usize,
        current: String,
    },
    Flashing {
        board: String,
    },
    Running {
        board: String,
        since: u64,
    },
    Stopped,
    Failed {
        message: String,
        needs: Option<NeedsHuman>,
    },
}

impl Phase {
    pub fn busy(&self) -> bool {
        match self {
            Phase::Building { .. } | Phase::Flashing { .. } | Phase::Running { .. } => true,
            Phase::Idle | Phase::Stopped | Phase::Failed { .. } => false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Problem {
    Diagnostic(Diagnostic),
    Crash {
        message: String,
        place: Option<String>,
    },
}

impl Problem {
    pub fn is_error(&self) -> bool {
        match self {
            Problem::Diagnostic(diagnostic) => diagnostic.level == "error",
            Problem::Crash { .. } => true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RunOptions {
    pub clear_output: bool,
    pub monitor_baud: u32,
}

enum Update {
    Board(String),
    Phase(Phase),
    Entry(Entry),
    Problem(Problem),
}

pub struct RunSession {
    pub phase: Phase,
    pub board: Option<String>,
    pub console: Entity<Console>,
    pub problems: Vec<Problem>,
    cancel: Arc<AtomicBool>,
    pump: Option<Task<gpui::Result<()>>>,
}

impl RunSession {
    pub fn new(cx: &mut Context<RunSession>) -> RunSession {
        RunSession {
            phase: Phase::Idle,
            board: None,
            console: cx.new(|_| Console::new()),
            problems: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            pump: None,
        }
    }

    pub fn start(
        &mut self,
        project: Project,
        hub: Arc<Hub>,
        options: RunOptions,
        cx: &mut Context<RunSession>,
    ) {
        self.cancel.store(true, Ordering::SeqCst);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        self.problems.clear();
        if options.clear_output || self.console.read(cx).is_empty() {
            self.console.update(cx, Console::clear);
        }
        self.phase = Phase::Building {
            crates: 0,
            current: "Starting cargo".to_string(),
        };
        cx.notify();
        let (sender, receiver) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name(format!("espx-run-{}", project.name))
            .spawn(move || work(&project, &hub, options.monitor_baud, &cancel, &sender));
        if let Err(error) = spawned {
            self.phase = Phase::Failed {
                message: format!("Could not start the run: {error}"),
                needs: None,
            };
            return;
        }
        self.pump = Some(stream::pump(receiver, cx, RunSession::apply));
    }

    pub fn stop(&mut self, cx: &mut Context<RunSession>) {
        self.cancel.store(true, Ordering::SeqCst);
        cx.notify();
    }

    pub fn needs(&self) -> Option<&NeedsHuman> {
        match &self.phase {
            Phase::Failed { needs, .. } => needs.as_ref(),
            Phase::Idle
            | Phase::Building { .. }
            | Phase::Flashing { .. }
            | Phase::Running { .. }
            | Phase::Stopped => None,
        }
    }

    pub fn resolve_need(&mut self, cx: &mut Context<RunSession>) {
        if let Phase::Failed { needs, .. } = &mut self.phase {
            if needs.take().is_some() {
                cx.notify();
            }
        }
    }

    pub fn errors(&self) -> usize {
        self.problems
            .iter()
            .filter(|problem| problem.is_error())
            .count()
    }

    fn apply(&mut self, updates: Vec<Update>, cx: &mut Context<RunSession>) {
        let mut entries = Vec::new();
        let mut changed = false;
        for update in updates {
            match update {
                Update::Board(board) => {
                    self.board = Some(board);
                    changed = true;
                }
                Update::Phase(phase) => {
                    self.phase = phase;
                    changed = true;
                }
                Update::Entry(entry) => entries.push(entry),
                Update::Problem(problem) => {
                    self.problems.push(problem);
                    changed = true;
                }
            }
        }
        let first_output = !entries.is_empty() && self.console.read(cx).is_empty();
        self.console
            .update(cx, |console, cx| console.extend(entries, cx));
        if changed || first_output {
            cx.notify();
        }
    }
}

impl Drop for RunSession {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn send(updates: &Sender<Update>, update: Update) {
    updates.send(update).ok();
}

fn note(updates: &Sender<Update>, note: Note, text: impl Into<String>, detail: Option<String>) {
    send(updates, Update::Entry(Entry::note(note, text, detail)));
}

fn work(
    project: &Project,
    hub: &Arc<Hub>,
    baud: u32,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
) {
    let mut needs = None;
    match run(project, hub, baud, cancel, updates, &mut needs) {
        Ok(()) | Err(Error::Interrupted) => {
            note(
                updates,
                Note::Stop,
                "Stopped watching. The board keeps running its firmware.",
                None,
            );
            send(updates, Update::Phase(Phase::Stopped));
        }
        Err(error) => {
            let needs = needs.or_else(|| recover::diagnose(&error, &[], false));
            let hint = needs.as_ref().map(|needs| needs.message.clone());
            note(updates, Note::Failure, error.to_string(), hint);
            send(
                updates,
                Update::Phase(Phase::Failed {
                    message: error.to_string(),
                    needs,
                }),
            );
        }
    }
}

fn run(
    project: &Project,
    hub: &Arc<Hub>,
    monitor_baud: u32,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
    needs: &mut Option<NeedsHuman>,
) -> Result<(), Error> {
    tools::ensure(&[Tool::CargoEspflash])?;
    let target = config::resolve_board(Some(&project.dir), None)?;
    send(updates, Update::Board(target.id.clone()));
    let label = target.name.clone().unwrap_or_else(|| target.port.clone());
    let board = BoardId(target.id.clone());
    let baud = ProjectConfig::load(&project.dir)?.baud();
    build(project, cancel, updates)?;
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Interrupted);
    }
    send(
        updates,
        Update::Phase(Phase::Flashing {
            board: label.clone(),
        }),
    );
    let attachment = hub.share(
        &board,
        MonitorOptions {
            baud: Some(monitor_baud),
            reset: false,
            ..MonitorOptions::default()
        },
    )?;
    let session = attachment.session();
    let mut cursor = hub.end(session)?;
    let flashed = recover::flash_with_retry(
        baud,
        || {
            if cancel.load(Ordering::SeqCst) {
                return false;
            }
            note(
                updates,
                Note::Failure,
                "The bootloader did not answer; trying again at 115200 baud",
                None,
            );
            true
        },
        |baud, lines| {
            hub.flash(
                &board,
                project,
                FlashOptions {
                    baud,
                    extra: Vec::new(),
                    holder: Some(HOLDER.to_string()),
                },
                &mut |line| lines.push(line.to_string()),
            )
        },
    );
    *needs = flashed.needs_human();
    flashed.result?;
    send(
        updates,
        Update::Phase(Phase::Running {
            board: label,
            since: now_ms(),
        }),
    );
    stream::follow(hub, session, &mut cursor, cancel, |item| {
        forward(item, updates);
    })
}

fn build(project: &Project, cancel: &AtomicBool, updates: &Sender<Update>) -> Result<(), Error> {
    let started = Instant::now();
    let mut crates = 0;
    let mut warnings = 0;
    let size = cargo::build(
        project,
        &[],
        false,
        Sink::Cancellable(
            &mut |line| {
                if let Some(rest) = line.trim_start().strip_prefix("Compiling ") {
                    crates += 1;
                    let current = rest.split(' ').next().unwrap_or(rest).to_string();
                    send(updates, Update::Phase(Phase::Building { crates, current }));
                }
            },
            cancel,
        ),
        &mut |event| match event {
            Event::Diagnostic(diagnostic) if !diagnostic.is_summary() => {
                if diagnostic.level == "warning" {
                    warnings += 1;
                }
                send(
                    updates,
                    Update::Problem(Problem::Diagnostic(diagnostic.clone())),
                );
            }
            Event::Warning { message } => note(updates, Note::Failure, message.clone(), None),
            _ => {}
        },
    )?;
    let seconds = started.elapsed().as_secs_f32();
    let text = match warnings {
        0 => format!("Built in {seconds:.1} s"),
        1 => format!("Built in {seconds:.1} s, 1 warning"),
        count => format!("Built in {seconds:.1} s, {count} warnings"),
    };
    note(updates, Note::Build, text, size.as_ref().map(describe_size));
    Ok(())
}

fn forward(item: Sequenced, updates: &Sender<Update>) {
    match &item.event {
        Event::Panic { message, frames } => send(updates, crash(message.clone(), frames)),
        Event::Exception { kind, frames, .. } => {
            send(updates, crash(format!("Exception: {kind}"), frames));
        }
        _ => {}
    }
    if let Some(entry) = Entry::of(item) {
        send(updates, Update::Entry(entry));
    }
}

fn crash(message: String, frames: &[Frame]) -> Update {
    let place = frames.iter().find_map(|frame| {
        let file = frame.file.as_deref()?;
        Some(match frame.line {
            Some(line) => format!("{file}:{line}"),
            None => file.to_string(),
        })
    });
    Update::Problem(Problem::Crash { message, place })
}

fn describe_size(size: &Size) -> String {
    match size.app_partition {
        Some(partition) => format!("{} of {}", kilobytes(size.flash), kilobytes(partition)),
        None => kilobytes(size.flash),
    }
}
