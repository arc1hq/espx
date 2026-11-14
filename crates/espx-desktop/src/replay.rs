use crate::console::{Console, Entry};
use crate::stream;
use espx_core::event::Event;
use espx_core::hub::Sequenced;
use espx_core::monitor;
use gpui::{AppContext, Context, Entity, Task};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReplayId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Playback {
    Loading,
    Playing { fast: bool },
    Finished,
    Stopped,
    Failed(String),
}

impl Playback {
    pub fn active(&self) -> bool {
        match self {
            Playback::Loading | Playback::Playing { .. } => true,
            Playback::Finished | Playback::Stopped | Playback::Failed(_) => false,
        }
    }
}

enum Update {
    Loaded { recorded_at: u64, events: usize },
    Entry(Entry),
    Ended(Option<String>),
}

pub struct Replay {
    pub id: ReplayId,
    pub path: PathBuf,
    pub state: Playback,
    pub recorded_at: Option<u64>,
    pub events: usize,
    pub console: Entity<Console>,
    cancel: Arc<AtomicBool>,
    pump: Option<Task<gpui::Result<()>>>,
}

impl Replay {
    pub fn new(id: ReplayId, path: PathBuf, cx: &mut Context<Replay>) -> Replay {
        Replay {
            id,
            path,
            state: Playback::Stopped,
            recorded_at: None,
            events: 0,
            console: cx.new(|_| Console::new()),
            cancel: Arc::new(AtomicBool::new(false)),
            pump: None,
        }
    }

    pub fn title(&self) -> String {
        title(&self.path)
    }

    pub fn play(&mut self, fast: bool, cx: &mut Context<Replay>) {
        self.cancel.store(true, Ordering::SeqCst);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        self.state = Playback::Loading;
        let (sender, receiver) = mpsc::channel();
        let path = self.path.clone();
        let spawned = thread::Builder::new()
            .name("espx-replay".to_string())
            .spawn(move || play(&path, fast, &cancel, &sender));
        if let Err(error) = spawned {
            self.state = Playback::Failed(format!("Could not play the recording: {error}"));
            cx.notify();
            return;
        }
        self.pump = Some(stream::pump(receiver, cx, move |replay, updates, cx| {
            replay.apply(fast, updates, cx);
        }));
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Replay>) {
        if self.state.active() {
            self.cancel.store(true, Ordering::SeqCst);
            self.state = Playback::Stopped;
            cx.notify();
        }
    }

    fn apply(&mut self, fast: bool, updates: Vec<Update>, cx: &mut Context<Replay>) {
        let mut entries = Vec::new();
        let mut changed = false;
        for update in updates {
            match update {
                Update::Loaded {
                    recorded_at,
                    events,
                } => {
                    self.recorded_at = Some(recorded_at);
                    self.events = events;
                    self.state = Playback::Playing { fast };
                    self.console
                        .update(cx, |console, cx| console.restart_at(recorded_at, cx));
                    changed = true;
                }
                Update::Entry(entry) => entries.push(entry),
                Update::Ended(error) => {
                    if self.state.active() {
                        self.state = error.map_or(Playback::Finished, Playback::Failed);
                    }
                    changed = true;
                }
            }
        }
        self.console
            .update(cx, |console, cx| console.extend(entries, cx));
        if changed {
            cx.notify();
        }
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

pub fn title(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn play(path: &Path, fast: bool, cancel: &AtomicBool, updates: &Sender<Update>) {
    let recorded = match monitor::read_recording(path) {
        Ok(recorded) => recorded,
        Err(error) => {
            updates
                .send(Update::Ended(Some(crate::wording::error(&error))))
                .ok();
            return;
        }
    };
    let events = recorded
        .iter()
        .filter(|stamped| !matches!(stamped.event, Event::Bytes { .. }))
        .count();
    let recorded_at = recorded.first().map_or(0, |stamped| stamped.ts);
    updates
        .send(Update::Loaded {
            recorded_at,
            events,
        })
        .ok();
    let mut seq = 0;
    monitor::play(recorded, fast, cancel, |stamped| {
        seq += 1;
        let item = Sequenced {
            seq,
            ts: stamped.ts,
            event: stamped.event,
        };
        match Entry::of(item) {
            Some(entry) => updates.send(Update::Entry(entry)).is_ok(),
            None => true,
        }
    });
    updates.send(Update::Ended(None)).ok();
}
