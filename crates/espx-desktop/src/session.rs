use crate::console::{Console, Entry, Note};
use crate::stream;
use crate::wording;
use espx_core::board::BoardId;
use espx_core::cargo::{self, Diagnostic, Project};
use espx_core::config::{self, ProjectConfig};
use espx_core::espflash::{self, FlashOutput};
use espx_core::event::{now_ms, Event, Frame};
use espx_core::exec::Sink;
use espx_core::hub::{FlashOptions, Hub, MonitorOptions, Sequenced};
use espx_core::recover::{self, HumanAction, NeedsHuman};
use espx_core::size::Size;
use espx_core::tools::{self, Tool};
use espx_core::Error;
use espx_desktop::ui::bytes_text;
use gpui::{AppContext, Context, Entity, Task};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

pub const HOLDER: &str = "espx desktop";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Run,
    Build,
    Flash,
    Clean,
}

impl Mode {
    pub fn verb(self) -> &'static str {
        match self {
            Mode::Run => "Run",
            Mode::Build => "Build",
            Mode::Flash => "Flash",
            Mode::Clean => "Clean",
        }
    }

    fn stopped(self) -> &'static str {
        match self {
            Mode::Run => "Stopped watching. The board keeps running its firmware.",
            Mode::Build => "Build stopped.",
            Mode::Flash => "Stopped before flashing.",
            Mode::Clean => "Clean stopped.",
        }
    }

    pub fn doing(self) -> &'static str {
        match self {
            Mode::Run => "Running",
            Mode::Build => "Building",
            Mode::Flash => "Flashing",
            Mode::Clean => "Cleaning",
        }
    }

    fn touches_board(self) -> bool {
        match self {
            Mode::Run | Mode::Flash => true,
            Mode::Build | Mode::Clean => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Building {
        crates: usize,
        current: String,
    },
    Flashing,
    Running {
        since: u64,
    },
    Cleaning,
    Done {
        summary: String,
    },
    Stopped,
    BoardBack,
    Failed {
        message: String,
        needs: Option<NeedsHuman>,
    },
}

impl Phase {
    pub fn busy(&self) -> bool {
        match self {
            Phase::Building { .. } | Phase::Flashing | Phase::Running { .. } | Phase::Cleaning => {
                true
            }
            Phase::Idle
            | Phase::Done { .. }
            | Phase::Stopped
            | Phase::BoardBack
            | Phase::Failed { .. } => false,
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

#[derive(Clone, Debug)]
pub struct RunOptions {
    pub clear_output: bool,
    pub monitor_baud: u32,
    pub flash_sizes: HashMap<String, u64>,
}

enum Update {
    Board(String),
    BoardFlash(u64),
    Phase(Phase),
    Entry(Entry),
    Problem(Problem),
}

pub struct RunSession {
    pub mode: Mode,
    pub phase: Phase,
    pub board: Option<String>,
    pub board_flash: Option<u64>,
    pub console: Entity<Console>,
    pub problems: Vec<Problem>,
    cancel: Arc<AtomicBool>,
    pump: Option<Task<gpui::Result<()>>>,
}

impl RunSession {
    pub fn new(cx: &mut Context<RunSession>) -> RunSession {
        RunSession {
            mode: Mode::Run,
            phase: Phase::Idle,
            board: None,
            board_flash: None,
            console: cx.new(|_| Console::new()),
            problems: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            pump: None,
        }
    }

    pub fn start(
        &mut self,
        mode: Mode,
        project: Project,
        hub: Arc<Hub>,
        options: RunOptions,
        cx: &mut Context<RunSession>,
    ) {
        self.cancel.store(true, Ordering::SeqCst);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        if mode != Mode::Clean {
            self.problems.clear();
        }
        if options.clear_output || self.console.read(cx).is_empty() {
            self.console.update(cx, Console::clear);
        }
        self.mode = mode;
        self.phase = match mode {
            Mode::Clean => Phase::Cleaning,
            Mode::Run | Mode::Build | Mode::Flash => Phase::Building {
                crates: 0,
                current: "Starting cargo".to_string(),
            },
        };
        cx.notify();
        let (sender, receiver) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name(format!(
                "espx-{}-{}",
                mode.verb().to_lowercase(),
                project.name
            ))
            .spawn(move || work(mode, &project, &hub, &options, &cancel, &sender));
        if let Err(error) = spawned {
            self.phase = Phase::Failed {
                message: format!("Could not start: {error}"),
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
            | Phase::Flashing
            | Phase::Running { .. }
            | Phase::Cleaning
            | Phase::Done { .. }
            | Phase::Stopped
            | Phase::BoardBack => None,
        }
    }

    pub fn board_back(&mut self, cx: &mut Context<RunSession>) {
        if let Phase::Failed {
            needs: Some(needs), ..
        } = &self.phase
        {
            if needs.action == HumanAction::Replug {
                self.phase = Phase::BoardBack;
                cx.notify();
            }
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
                    if self.board.as_deref() != Some(board.as_str()) {
                        self.board_flash = None;
                    }
                    self.board = Some(board);
                    changed = true;
                }
                Update::BoardFlash(size) => {
                    self.board_flash = Some(size);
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
    mode: Mode,
    project: &Project,
    hub: &Arc<Hub>,
    options: &RunOptions,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
) {
    let mut needs = None;
    let known = |board: &str| {
        options
            .flash_sizes
            .get(&board.to_ascii_lowercase())
            .copied()
    };
    let result = match mode {
        Mode::Run => run(
            project,
            hub,
            options.monitor_baud,
            &known,
            cancel,
            updates,
            &mut needs,
        )
        .map(|()| None),
        Mode::Build => {
            let board = config::resolve_board(Some(&project.dir), None).ok();
            build(
                project,
                board.and_then(|board| known(&board.id)),
                cancel,
                updates,
            )
            .map(Some)
        }
        Mode::Flash => flash_only(project, hub, &known, cancel, updates, &mut needs).map(Some),
        Mode::Clean => clean(project, cancel, updates).map(Some),
    };
    match result {
        Ok(Some(summary)) => send(updates, Update::Phase(Phase::Done { summary })),
        Ok(None) | Err(Error::Interrupted) => {
            note(updates, Note::Stop, mode.stopped(), None);
            send(updates, Update::Phase(Phase::Stopped));
        }
        Err(error) => {
            let needs = needs.or_else(|| {
                mode.touches_board()
                    .then(|| recover::diagnose(&error, &[], false))
                    .flatten()
            });
            let message = needs.as_ref().map_or_else(
                || wording::error(&error),
                |needs| wording::not_flashed(needs.action).to_string(),
            );
            let hint = needs
                .as_ref()
                .map(|needs| wording::need(needs.action).to_string());
            note(updates, Note::Failure, message.clone(), hint);
            send(updates, Update::Phase(Phase::Failed { message, needs }));
        }
    }
}

struct Target {
    board: BoardId,
    baud: Option<u32>,
}

fn target(project: &Project, updates: &Sender<Update>) -> Result<Target, Error> {
    tools::ensure(&[Tool::CargoEspflash])?;
    let target = config::resolve_board(Some(&project.dir), None)?;
    send(updates, Update::Board(target.id.clone()));
    Ok(Target {
        board: BoardId(target.id),
        baud: ProjectConfig::load(&project.dir)?.baud(),
    })
}

fn flash(
    project: &Project,
    hub: &Hub,
    target: &Target,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
    needs: &mut Option<NeedsHuman>,
) -> Result<Vec<String>, Error> {
    let flashed = recover::flash_with_retry(
        target.baud,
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
                &target.board,
                project,
                FlashOptions {
                    baud,
                    extra: Vec::new(),
                    holder: Some(HOLDER.to_string()),
                },
                &mut |output| {
                    if let FlashOutput::Line(line) = output {
                        lines.push(line.to_string());
                    }
                },
            )
        },
    );
    *needs = flashed.needs_human();
    if let Some(size) = flashed.board_flash(&project.dir, &[]) {
        send(updates, Update::BoardFlash(size));
    }
    flashed.result.map(|()| flashed.lines)
}

fn flashing(cancel: &AtomicBool, updates: &Sender<Update>) -> Result<(), Error> {
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Interrupted);
    }
    send(updates, Update::Phase(Phase::Flashing));
    Ok(())
}

fn run(
    project: &Project,
    hub: &Arc<Hub>,
    monitor_baud: u32,
    known: &dyn Fn(&str) -> Option<u64>,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
    needs: &mut Option<NeedsHuman>,
) -> Result<(), Error> {
    let target = target(project, updates)?;
    build(project, known(&target.board.0), cancel, updates)?;
    flashing(cancel, updates)?;
    let attachment = hub.share(
        &target.board,
        MonitorOptions {
            baud: Some(monitor_baud),
            reset: false,
            ..MonitorOptions::default()
        },
    )?;
    let session = attachment.session();
    let mut cursor = hub.end(session)?;
    flash(project, hub, &target, cancel, updates, needs)?;
    send(updates, Update::Phase(Phase::Running { since: now_ms() }));
    stream::follow(hub, session, &mut cursor, cancel, |item| {
        forward(item, updates);
    })
}

fn flash_only(
    project: &Project,
    hub: &Hub,
    known: &dyn Fn(&str) -> Option<u64>,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
    needs: &mut Option<NeedsHuman>,
) -> Result<String, Error> {
    let target = target(project, updates)?;
    build(project, known(&target.board.0), cancel, updates)?;
    flashing(cancel, updates)?;
    let started = Instant::now();
    let lines = flash(project, hub, &target, cancel, updates, needs)?;
    let bytes = lines.iter().find_map(|line| espflash::flash_size(line));
    let seconds = started.elapsed().as_secs_f32();
    let detail = match bytes {
        Some(bytes) => format!("{} in {seconds:.1} s", bytes_text(bytes)),
        None => format!("in {seconds:.1} s"),
    };
    let summary = format!("Flashed {detail}");
    note(updates, Note::Flash, "Flashed", Some(detail));
    Ok(summary)
}

fn clean(
    project: &Project,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
) -> Result<String, Error> {
    let mut removed = None;
    cargo::clean(
        project,
        Sink::Cancellable(
            &mut |line| {
                let line = line.trim();
                if line.starts_with("Removed") {
                    removed = Some(line.to_string());
                }
            },
            cancel,
        ),
    )?;
    note(updates, Note::Clean, "Cleaned", removed);
    Ok("Build artifacts removed".to_string())
}

fn build(
    project: &Project,
    board_flash: Option<u64>,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
) -> Result<String, Error> {
    let started = Instant::now();
    let mut crates = 0;
    let mut warnings = 0;
    let size = cargo::build(
        project,
        &[],
        false,
        board_flash,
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
    let detail = size.as_ref().map(describe_size);
    note(updates, Note::Build, text.clone(), detail.clone());
    Ok(match detail {
        Some(detail) => format!("{text} · {detail}"),
        None => text,
    })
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
    match size.partition() {
        Some(partition) => wording::partition_size(size.flash, partition),
        None => bytes_text(size.flash),
    }
}
