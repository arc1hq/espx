use crate::settings::ActiveSettings;
use espx_core::backtrace::without_ansi;
use espx_core::board::BoardId;
use espx_core::cargo::{self, Diagnostic, Project};
use espx_core::config::{self, ProjectConfig};
use espx_core::event::{now_ms, Event, Frame};
use espx_core::exec::Sink;
use espx_core::hub::{Filter, FlashOptions, Hub, MonitorOptions};
use espx_core::recover;
use espx_core::size::Size;
use espx_core::tools::{self, Tool};
use espx_core::Error;
use gpui::{Context, Task};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const HOLDER: &str = "espx desktop";
const READ_WAIT: Duration = Duration::from_millis(200);
const READ_BATCH: usize = 400;
const PUMP: Duration = Duration::from_millis(50);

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
        hint: Option<String>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Build,
    Flash,
    Stop,
    Failure,
}

#[derive(Clone, Debug)]
pub enum Entry {
    Device {
        ts: u64,
        event: Event,
    },
    Note {
        ts: u64,
        note: Note,
        text: String,
        detail: Option<String>,
    },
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
    Phase(Phase),
    Entry(Entry),
    Problem(Problem),
}

pub struct RunSession {
    pub phase: Phase,
    pub output: VecDeque<Entry>,
    pub problems: Vec<Problem>,
    pub revision: u64,
    pub started: u64,
    cancel: Arc<AtomicBool>,
    pump: Option<Task<gpui::Result<()>>>,
}

impl RunSession {
    pub fn new() -> RunSession {
        RunSession {
            phase: Phase::Idle,
            output: VecDeque::new(),
            problems: Vec::new(),
            revision: 0,
            started: now_ms(),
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
        if options.clear_output || self.output.is_empty() {
            self.output.clear();
            self.started = now_ms();
        }
        self.revision += 1;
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
                hint: None,
            };
            return;
        }
        self.pump = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(PUMP).await;
            let mut updates = Vec::new();
            let finished = loop {
                match receiver.try_recv() {
                    Ok(update) => updates.push(update),
                    Err(mpsc::TryRecvError::Empty) => break false,
                    Err(mpsc::TryRecvError::Disconnected) => break true,
                }
            };
            if !updates.is_empty() {
                this.update(cx, |session, cx| {
                    let limit = cx.settings().output.max_lines;
                    for update in updates {
                        session.apply(update, limit);
                    }
                    cx.notify();
                })?;
            }
            if finished {
                return Ok(());
            }
        }));
    }

    pub fn stop(&mut self, cx: &mut Context<RunSession>) {
        self.cancel.store(true, Ordering::SeqCst);
        cx.notify();
    }

    pub fn clear_output(&mut self, cx: &mut Context<RunSession>) {
        self.output.clear();
        self.started = now_ms();
        self.revision += 1;
        cx.notify();
    }

    pub fn errors(&self) -> usize {
        self.problems
            .iter()
            .filter(|problem| problem.is_error())
            .count()
    }

    fn apply(&mut self, update: Update, limit: usize) {
        match update {
            Update::Phase(phase) => self.phase = phase,
            Update::Entry(entry) => {
                while self.output.len() >= limit.max(1) {
                    self.output.pop_front();
                }
                self.output.push_back(entry);
                self.revision += 1;
            }
            Update::Problem(problem) => self.problems.push(problem),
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
    send(
        updates,
        Update::Entry(Entry::Note {
            ts: now_ms(),
            note,
            text: text.into(),
            detail,
        }),
    );
}

fn work(
    project: &Project,
    hub: &Arc<Hub>,
    baud: u32,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
) {
    let mut lines = Vec::new();
    match run(project, hub, baud, cancel, updates, &mut lines) {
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
            let hint = recover::diagnose(&error, &lines, false).map(|human| human.message);
            note(updates, Note::Failure, error.to_string(), hint.clone());
            send(
                updates,
                Update::Phase(Phase::Failed {
                    message: error.to_string(),
                    hint,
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
    lines: &mut Vec<String>,
) -> Result<(), Error> {
    tools::ensure(&[Tool::CargoEspflash])?;
    let target = config::resolve_board(Some(&project.dir), None)?;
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
    let session = hub.attach(
        &board,
        MonitorOptions {
            baud: Some(monitor_baud),
            reset: false,
            ..MonitorOptions::default()
        },
    )?;
    let flashed = hub.end(session).and_then(|from| {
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
        .map(|()| from)
    });
    let mut cursor = match flashed {
        Ok(from) => from,
        Err(error) => {
            hub.detach(session);
            return Err(error);
        }
    };
    send(
        updates,
        Update::Phase(Phase::Running {
            board: label,
            since: now_ms(),
        }),
    );
    loop {
        if cancel.load(Ordering::SeqCst) {
            hub.detach(session);
            return Err(Error::Interrupted);
        }
        let batch = match hub.read(session, cursor, READ_BATCH, READ_WAIT, &Filter::default()) {
            Ok(batch) => batch,
            Err(Error::SessionClosed(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        cursor = batch.next;
        for item in batch.events {
            forward(item.ts, item.event, updates);
        }
    }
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

fn forward(ts: u64, event: Event, updates: &Sender<Update>) {
    match event {
        Event::Bytes { .. } | Event::Flashing { .. } => {}
        Event::Flashed { bytes, ms } => note(
            updates,
            Note::Flash,
            "Flashed",
            Some(format!("{} in {:.1} s", kilobytes(bytes), seconds(ms))),
        ),
        Event::Panic {
            ref message,
            ref frames,
        } => {
            send(updates, crash(message.clone(), frames));
            send(updates, Update::Entry(Entry::Device { ts, event }));
        }
        Event::Exception {
            ref kind,
            ref frames,
            ..
        } => {
            send(updates, crash(format!("Exception: {kind}"), frames));
            send(updates, Update::Entry(Entry::Device { ts, event }));
        }
        Event::Line {
            text,
            level,
            module,
            location,
        } => send(
            updates,
            Update::Entry(Entry::Device {
                ts,
                event: Event::Line {
                    text: without_ansi(&text),
                    level,
                    module,
                    location,
                },
            }),
        ),
        other => send(updates, Update::Entry(Entry::Device { ts, event: other })),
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

pub fn kilobytes(bytes: u64) -> String {
    let kib = bytes.div_ceil(1024);
    if kib >= 1024 {
        format!("{:.1} MB", kib as f64 / 1024.)
    } else {
        format!("{kib} KB")
    }
}

fn seconds(ms: u64) -> f64 {
    ms as f64 / 1000.
}
