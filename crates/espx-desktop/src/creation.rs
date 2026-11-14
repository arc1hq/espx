use espx_core::backtrace::without_ansi;
use espx_core::boards::Board;
use espx_core::chips::Chip;
use espx_core::exec::Sink;
use espx_core::scaffold::{self, NewProject};
use espx_core::Error;
use gpui::{Context, EventEmitter, Task};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

const PUMP: Duration = Duration::from_millis(80);

pub struct TemplateOption {
    pub title: &'static str,
    pub description: &'static str,
    pub options: &'static [&'static str],
    pub default: bool,
}

pub const TEMPLATE: [TemplateOption; 4] = [
    TemplateOption {
        title: "Panic backtraces",
        description: "esp-backtrace prints a panic with its frames, so espx can point at the line.",
        options: &["esp-backtrace"],
        default: true,
    },
    TemplateOption {
        title: "defmt logging",
        description: "Compact log frames decoded on the host instead of text lines.",
        options: &["defmt"],
        default: false,
    },
    TemplateOption {
        title: "Embassy",
        description: "Async tasks on the embassy executor. Turns on esp-hal's unstable features.",
        options: &["unstable-hal", "embassy"],
        default: false,
    },
    TemplateOption {
        title: "Heap allocation",
        description: "A global allocator from esp-alloc, for Vec, String and Box.",
        options: &["alloc"],
        default: false,
    },
];

pub fn options(chosen: &[bool]) -> Vec<String> {
    let mut options: Vec<String> = Vec::new();
    for (template, _) in TEMPLATE.iter().zip(chosen).filter(|(_, chosen)| **chosen) {
        for option in template.options {
            if !options.iter().any(|known| known == option) {
                options.push((*option).to_string());
            }
        }
    }
    options
}

#[derive(Clone, Debug)]
pub struct ProjectRequest {
    pub name: String,
    pub location: PathBuf,
    pub chip: &'static Chip,
    pub board: Option<&'static Board>,
    pub bind: Option<String>,
    pub options: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Checking,
    Generating,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Creating {
        name: String,
        step: Step,
        line: Option<String>,
    },
    Failed {
        message: String,
    },
}

impl Phase {
    pub fn busy(&self) -> bool {
        match self {
            Phase::Creating { .. } => true,
            Phase::Idle | Phase::Failed { .. } => false,
        }
    }
}

pub enum CreationEvent {
    Created(PathBuf),
}

enum Update {
    Step(Step),
    Line(String),
}

pub struct Creation {
    pub phase: Phase,
    cancel: Arc<AtomicBool>,
    work: Option<Task<gpui::Result<()>>>,
    pump: Option<Task<gpui::Result<()>>>,
}

impl EventEmitter<CreationEvent> for Creation {}

impl Drop for Creation {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn run(
    request: &ProjectRequest,
    updates: &mpsc::Sender<Update>,
    cancel: &AtomicBool,
) -> Result<PathBuf, Error> {
    scaffold::check_name(&request.name)?;
    scaffold::check_location(&request.location, &request.name)?;
    let target = scaffold::resolve(Some(request.chip.id), request.board.map(|board| board.id))?;
    updates.send(Update::Step(Step::Generating)).ok();
    let mut on_line = |line: String| {
        let line = without_ansi(&line).trim().to_string();
        if !line.is_empty() {
            updates.send(Update::Line(line)).ok();
        }
    };
    scaffold::create(
        target,
        &NewProject {
            name: &request.name,
            dir: &request.location,
            port: None,
            board_id: request.bind.as_deref(),
            options: &request.options,
            interactive: false,
        },
        Sink::Cancellable(&mut on_line, cancel),
    )
}

impl Creation {
    pub fn new() -> Creation {
        Creation {
            phase: Phase::Idle,
            cancel: Arc::new(AtomicBool::new(false)),
            work: None,
            pump: None,
        }
    }

    pub fn start(&mut self, request: ProjectRequest, cx: &mut Context<Creation>) {
        if self.phase.busy() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        self.phase = Phase::Creating {
            name: request.name.clone(),
            step: Step::Checking,
            line: None,
        };
        cx.notify();
        let (updates, received) = mpsc::channel::<Update>();
        let done = cx
            .background_executor()
            .spawn(async move { run(&request, &updates, &cancel) });
        self.pump = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(PUMP).await;
            let mut pending = Vec::new();
            let finished = loop {
                match received.try_recv() {
                    Ok(update) => pending.push(update),
                    Err(mpsc::TryRecvError::Empty) => break false,
                    Err(mpsc::TryRecvError::Disconnected) => break true,
                }
            };
            if !pending.is_empty() {
                this.update(cx, |creation, cx| creation.apply(pending, cx))?;
            }
            if finished {
                return Ok(());
            }
        }));
        self.work = Some(cx.spawn(async move |this, cx| {
            let result = done.await;
            this.update(cx, |creation, cx| creation.finish(result, cx))
        }));
    }

    pub fn cancel(&mut self, cx: &mut Context<Creation>) {
        if self.phase.busy() {
            self.cancel.store(true, Ordering::SeqCst);
            cx.notify();
        }
    }

    pub fn cancelling(&self) -> bool {
        self.phase.busy() && self.cancel.load(Ordering::SeqCst)
    }

    pub fn clear_failure(&mut self, cx: &mut Context<Creation>) {
        if matches!(self.phase, Phase::Failed { .. }) {
            self.phase = Phase::Idle;
            cx.notify();
        }
    }

    fn apply(&mut self, updates: Vec<Update>, cx: &mut Context<Creation>) {
        let Phase::Creating { step, line, .. } = &mut self.phase else {
            return;
        };
        for update in updates {
            match update {
                Update::Step(next) => *step = next,
                Update::Line(text) => *line = Some(text),
            }
        }
        cx.notify();
    }

    fn finish(&mut self, result: Result<PathBuf, Error>, cx: &mut Context<Creation>) {
        self.phase = match result {
            Ok(path) => {
                cx.emit(CreationEvent::Created(path));
                Phase::Idle
            }
            Err(Error::Interrupted) => Phase::Idle,
            Err(error) => Phase::Failed {
                message: crate::wording::error(&error),
            },
        };
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_templates_become_esp_generate_options_once_each() {
        assert!(options(&[false, false, false, false]).is_empty());
        assert_eq!(
            options(&[true, true, false, false]),
            ["esp-backtrace", "defmt"]
        );
        assert_eq!(
            options(&[false, false, true, true]),
            ["unstable-hal", "embassy", "alloc"]
        );
        assert_eq!(options(&[true]), ["esp-backtrace"]);
    }

    #[test]
    fn the_defaults_match_what_a_new_project_should_have() {
        let defaults: Vec<bool> = TEMPLATE.iter().map(|template| template.default).collect();
        assert_eq!(options(&defaults), ["esp-backtrace"]);
    }
}
