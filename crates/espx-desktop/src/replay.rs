use crate::console::{Console, Entry};
use crate::live::Now;
use crate::stream;
use espx_core::event::Stamped;
use espx_core::hub::Sequenced;
use espx_core::monitor::{self, Speed};
use espx_core::recording::{self, Details, Opened};
use gpui::{AppContext, Context, Entity, Task};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;

pub const SPEEDS: [u32; 4] = [1, 2, 5, 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReplayId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Playback {
    Loading,
    Shown,
    Playing,
    Paused,
    Finished,
    Failed(String),
}

impl Playback {
    pub fn active(&self) -> bool {
        match self {
            Playback::Loading | Playback::Playing => true,
            Playback::Shown | Playback::Paused | Playback::Finished | Playback::Failed(_) => false,
        }
    }
}

enum Update {
    Entries {
        entries: Vec<Entry>,
        position: usize,
    },
    Ended,
}

pub struct Replay {
    pub id: ReplayId,
    pub path: PathBuf,
    pub details: Details,
    pub managed: bool,
    pub state: Playback,
    pub speed: u32,
    pub position: usize,
    pub cursor: Option<usize>,
    pub opened: Option<Arc<Opened>>,
    pub console: Entity<Console>,
    play_on_load: bool,
    shown_before: Vec<u64>,
    base: u64,
    cancel: Arc<AtomicBool>,
    pump: Option<Task<gpui::Result<()>>>,
    loading: Option<Task<gpui::Result<()>>>,
}

impl Replay {
    pub fn new(
        id: ReplayId,
        path: PathBuf,
        details: Details,
        managed: bool,
        cx: &mut Context<Replay>,
    ) -> Replay {
        let target = path.clone();
        let read = cx
            .background_executor()
            .spawn(async move { recording::open(&target) });
        let loading = cx.spawn(async move |this, cx| {
            let opened = read.await;
            this.update(cx, |replay, cx| match opened {
                Ok(opened) => replay.loaded(opened, cx),
                Err(error) => {
                    replay.state = Playback::Failed(crate::wording::error(&error));
                    cx.notify();
                }
            })
        });
        Replay {
            id,
            path,
            details,
            managed,
            state: Playback::Loading,
            speed: 1,
            position: 0,
            cursor: None,
            opened: None,
            console: cx.new(|_| Console::unbounded()),
            play_on_load: false,
            shown_before: Vec::new(),
            base: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            pump: None,
            loading: Some(loading),
        }
    }

    fn loaded(&mut self, opened: Opened, cx: &mut Context<Replay>) {
        let mut shown = 0;
        self.shown_before = opened
            .events
            .iter()
            .map(|stamped| {
                let before = shown;
                if Entry::shows(&stamped.event) {
                    shown += 1;
                }
                before
            })
            .collect();
        self.opened = Some(Arc::new(opened));
        self.loading = None;
        if std::mem::take(&mut self.play_on_load) {
            self.play(cx);
        } else {
            self.show_all(cx);
        }
    }

    pub fn play_when_loaded(&mut self, cx: &mut Context<Replay>) {
        self.play_on_load = true;
        cx.notify();
    }

    pub fn title(&self, now: &Now) -> String {
        title(
            self.details.name.as_deref(),
            self.started(),
            &self.path,
            now,
        )
    }

    pub fn started(&self) -> Option<u64> {
        self.opened
            .as_ref()
            .and_then(|opened| opened.summary.started)
            .or_else(|| started_of(&self.path))
    }

    pub fn len(&self) -> usize {
        self.opened.as_ref().map_or(0, |opened| opened.events.len())
    }

    pub fn sequence_of(&self, index: usize) -> Option<u64> {
        self.shown_before.get(index).map(|shown| self.base + shown)
    }

    pub fn elapsed(&self) -> u64 {
        let Some(opened) = self.opened.as_ref() else {
            return 0;
        };
        let start = opened.summary.started.unwrap_or_default();
        self.position
            .checked_sub(1)
            .and_then(|last| opened.events.get(last))
            .map_or(0, |stamped| stamped.ts.saturating_sub(start))
    }

    pub fn fraction(&self) -> f32 {
        let total = self
            .opened
            .as_ref()
            .map_or(0, |opened| opened.summary.duration_ms());
        if total == 0 {
            return if self.position >= self.len() { 1. } else { 0. };
        }
        (self.elapsed() as f32 / total as f32).clamp(0., 1.)
    }

    fn fraction_of(&self, index: usize) -> f32 {
        let Some(opened) = self.opened.as_ref() else {
            return 0.;
        };
        let total = opened.summary.duration_ms();
        let start = opened.summary.started.unwrap_or_default();
        match opened.events.get(index) {
            Some(stamped) if total > 0 => {
                (stamped.ts.saturating_sub(start) as f32 / total as f32).clamp(0., 1.)
            }
            Some(_) => 0.,
            None => 1.,
        }
    }

    fn index_at(&self, fraction: f32) -> usize {
        let Some(opened) = self.opened.as_ref() else {
            return 0;
        };
        let start = opened.summary.started.unwrap_or_default();
        let target = start + espx_desktop::ui::part_of(opened.summary.duration_ms(), fraction);
        opened.events.partition_point(|stamped| stamped.ts < target)
    }

    pub fn cursor_ms(&self) -> u64 {
        let Some(opened) = self.opened.as_ref() else {
            return 0;
        };
        let start = opened.summary.started.unwrap_or_default();
        self.cursor
            .and_then(|at| opened.events.get(at))
            .map_or(0, |stamped| stamped.ts.saturating_sub(start))
    }

    pub fn playhead(&self) -> Option<f32> {
        match self.state {
            Playback::Playing | Playback::Paused => Some(self.fraction()),
            Playback::Shown => Some(self.cursor.map_or(1., |at| self.fraction_of(at))),
            Playback::Finished => Some(1.),
            Playback::Loading | Playback::Failed(_) => None,
        }
    }

    pub fn scrub(&mut self, fraction: f32, cx: &mut Context<Replay>) -> Option<u64> {
        let opened = self.opened.clone()?;
        let index = self.index_at(fraction).min(opened.events.len());
        match self.state {
            Playback::Playing | Playback::Paused => {
                let playing = self.state == Playback::Playing;
                self.cancel.store(true, Ordering::SeqCst);
                self.pump = None;
                if index < self.position {
                    self.restart(cx);
                    self.deliver(&opened.events[..index], 0, cx);
                } else {
                    let from = self.position;
                    self.deliver(&opened.events[from..index], from, cx);
                }
                if playing {
                    self.spawn(index, cx);
                }
                cx.notify();
                None
            }
            Playback::Shown | Playback::Finished => {
                self.cursor = (index < opened.events.len()).then_some(index);
                self.state = Playback::Shown;
                cx.notify();
                self.sequence_of(index.min(opened.events.len().saturating_sub(1)))
            }
            Playback::Loading | Playback::Failed(_) => None,
        }
    }

    fn restart(&mut self, cx: &mut Context<Replay>) {
        self.cancel.store(true, Ordering::SeqCst);
        self.pump = None;
        let started = self.started().unwrap_or_default();
        self.console
            .update(cx, |console, cx| console.restart_at(started, cx));
        self.base = self.console.read(cx).first();
        self.position = 0;
    }

    pub fn show_all(&mut self, cx: &mut Context<Replay>) {
        let Some(opened) = self.opened.clone() else {
            return;
        };
        if self.position == 0 || self.state == Playback::Shown {
            self.restart(cx);
            self.deliver(&opened.events, 0, cx);
        } else {
            self.cursor = Some(self.position).filter(|at| *at < opened.events.len());
            self.cancel.store(true, Ordering::SeqCst);
            self.pump = None;
            let from = self.position;
            self.deliver(&opened.events[from..], from, cx);
        }
        self.state = Playback::Shown;
        cx.notify();
    }

    fn deliver(&mut self, events: &[Stamped], from: usize, cx: &mut Context<Replay>) {
        let entries = entries(events.iter().cloned(), from);
        self.position = from + events.len();
        self.console
            .update(cx, |console, cx| console.extend(entries, cx));
    }

    pub fn play(&mut self, cx: &mut Context<Replay>) {
        let from = match self.state {
            Playback::Shown => self.cursor.take(),
            Playback::Loading
            | Playback::Playing
            | Playback::Paused
            | Playback::Finished
            | Playback::Failed(_) => None,
        };
        self.cursor = None;
        self.restart(cx);
        if let (Some(from), Some(opened)) = (from, self.opened.clone()) {
            self.deliver(&opened.events[..from.min(opened.events.len())], 0, cx);
            self.spawn(self.position, cx);
        } else {
            self.spawn(0, cx);
        }
    }

    pub fn pause(&mut self, cx: &mut Context<Replay>) {
        if self.state == Playback::Playing {
            self.cancel.store(true, Ordering::SeqCst);
            self.pump = None;
            self.state = Playback::Paused;
            cx.notify();
        }
    }

    pub fn resume(&mut self, cx: &mut Context<Replay>) {
        if self.state == Playback::Paused {
            self.spawn(self.position, cx);
        }
    }

    pub fn set_speed(&mut self, speed: u32, cx: &mut Context<Replay>) {
        if self.speed == speed {
            return;
        }
        self.speed = speed;
        if self.state == Playback::Playing {
            self.cancel.store(true, Ordering::SeqCst);
            self.pump = None;
            self.spawn(self.position, cx);
        }
        cx.notify();
    }

    pub fn seek(&mut self, index: usize, cx: &mut Context<Replay>) -> Option<u64> {
        let opened = self.opened.clone()?;
        let index = index.min(opened.events.len());
        if index >= self.position && matches!(self.state, Playback::Playing | Playback::Paused) {
            let playing = self.state == Playback::Playing;
            let after = (index + 1).min(opened.events.len());
            self.cancel.store(true, Ordering::SeqCst);
            self.pump = None;
            let from = self.position;
            self.deliver(&opened.events[from..after], from, cx);
            if playing {
                self.spawn(self.position, cx);
            }
            cx.notify();
        } else if matches!(self.state, Playback::Shown | Playback::Finished) {
            self.cursor = Some(index);
            self.state = Playback::Shown;
            cx.notify();
        }
        self.sequence_of(index)
    }

    fn spawn(&mut self, from: usize, cx: &mut Context<Replay>) {
        let Some(opened) = self.opened.clone() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        let speed = Speed::Times(self.speed);
        let spawned = thread::Builder::new()
            .name("espx-replay".to_string())
            .spawn(move || play(&opened, from, speed, &cancel, &sender));
        if let Err(error) = spawned {
            self.state = Playback::Failed(format!("Could not play the recording: {error}"));
            cx.notify();
            return;
        }
        self.state = Playback::Playing;
        self.pump = Some(stream::pump(receiver, cx, Replay::apply));
        cx.notify();
    }

    fn apply(&mut self, updates: Vec<Update>, cx: &mut Context<Replay>) {
        let mut shown = Vec::new();
        let mut ended = false;
        for update in updates {
            match update {
                Update::Entries { entries, position } => {
                    shown.extend(entries);
                    self.position = position;
                }
                Update::Ended => ended = true,
            }
        }
        self.console
            .update(cx, |console, cx| console.extend(shown, cx));
        if ended && self.state == Playback::Playing {
            self.state = Playback::Finished;
        }
        cx.notify();
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn entries(events: impl Iterator<Item = Stamped>, from: usize) -> Vec<Entry> {
    events
        .enumerate()
        .filter_map(|(offset, stamped)| {
            Entry::of(Sequenced {
                seq: (from + offset) as u64,
                ts: stamped.ts,
                event: stamped.event,
            })
        })
        .collect()
}

fn play(opened: &Opened, from: usize, speed: Speed, cancel: &AtomicBool, updates: &Sender<Update>) {
    let mut position = from;
    let events = opened.events.get(from..).unwrap_or_default();
    monitor::play_at(events.iter().cloned(), speed, cancel, |stamped| {
        let seq = position as u64;
        position += 1;
        let entries = Entry::of(Sequenced {
            seq,
            ts: stamped.ts,
            event: stamped.event,
        })
        .into_iter()
        .collect();
        updates.send(Update::Entries { entries, position }).is_ok()
    });
    if !cancel.load(Ordering::SeqCst) {
        updates.send(Update::Ended).ok();
    }
}

pub fn started_of(path: &Path) -> Option<u64> {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.parse().ok())
}

pub fn title(name: Option<&str>, started: Option<u64>, path: &Path, now: &Now) -> String {
    if let Some(name) = name {
        return name.to_string();
    }
    match started {
        Some(ts) => format!("Recording from {}", now.day_and_time(ts)),
        None => path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        ),
    }
}
