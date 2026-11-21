use crate::session::HOLDER;
use crate::stream;
use crate::wording;
use espx_core::board::BoardId;
use espx_core::chips::Chip;
use espx_core::error::ErrorCode;
use espx_core::footprint::Footprint;
use espx_core::gpio::{self, GpioMap, PinState};
use espx_core::hub::Hub;
use espx_core::peek::{self, Plan, Target, ValueKind};
use espx_core::probe;
use gpui::{Context, Task};
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub const HISTORY: usize = 240;
pub const SHOWN: f64 = 60.;
const IDLE_POLL: Duration = Duration::from_millis(100);
const SLICE: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rate {
    Off,
    One,
    Four,
}

impl Rate {
    pub const ALL: [Rate; 3] = [Rate::Off, Rate::One, Rate::Four];

    pub fn label(self) -> &'static str {
        match self {
            Rate::Off => "Off",
            Rate::One => "1 Hz",
            Rate::Four => "4 Hz",
        }
    }

    pub fn every(self) -> Option<Duration> {
        match self {
            Rate::Off => None,
            Rate::One => Some(Duration::from_secs(1)),
            Rate::Four => Some(Duration::from_millis(250)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Watching {
    Stopped,
    Live,
    Paused(String),
    Failed { code: ErrorCode, message: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Read,
    Missing,
    Skipped,
}

#[derive(Clone, Debug)]
pub struct Watch {
    pub id: u64,
    pub target: Target,
    pub kind: ValueKind,
    pub expanded: bool,
    pub placement: Placement,
    pub bytes: Option<Vec<u8>>,
    pub changed: bool,
    pub history: VecDeque<(f64, f64)>,
    pub context: Option<(u64, Vec<u8>)>,
    pub context_changed: Vec<usize>,
}

impl Watch {
    pub fn value(&self) -> Option<String> {
        self.bytes
            .as_ref()
            .map(|bytes| self.kind.decode(bytes).text)
    }

    pub fn points(&self) -> Vec<(f64, f64)> {
        let last = self.history.back().map_or(0., |(at, _)| *at);
        self.history
            .iter()
            .copied()
            .filter(|(at, _)| *at >= last - SHOWN)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Value(u64),
    Context(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Hidden,
    Values,
    Pins,
}

#[derive(Default)]
struct Request {
    generation: u64,
    chip: &'static str,
    plan: Plan,
    every: Option<Duration>,
}

enum Update {
    Read {
        generation: u64,
        at: Instant,
        reads: Vec<Vec<u8>>,
    },
    Paused(String),
    Resumed,
    Failed {
        code: ErrorCode,
        message: String,
    },
}

pub struct Watcher {
    pub board: BoardId,
    pub chip: &'static Chip,
    pub rate: Rate,
    pub state: Watching,
    pub watches: Vec<Watch>,
    pub pins: Vec<PinState>,
    pub pins_changed: BTreeSet<u8>,
    pub sha256: Option<String>,
    pending: Option<Footprint>,
    shown: Shown,
    active: bool,
    hub: Arc<Hub>,
    parts: Vec<Part>,
    generation: u64,
    request: Arc<Mutex<Request>>,
    cancel: Arc<AtomicBool>,
    running: bool,
    started: Instant,
    next_id: u64,
    pump: Option<Task<gpui::Result<()>>>,
}

impl Watcher {
    pub fn new(board: BoardId, chip: &'static Chip, hub: Arc<Hub>) -> Watcher {
        Watcher {
            board,
            chip,
            rate: Rate::One,
            state: Watching::Stopped,
            watches: Vec::new(),
            pins: Vec::new(),
            pins_changed: BTreeSet::new(),
            sha256: None,
            pending: None,
            shown: Shown::Hidden,
            active: false,
            hub,
            parts: Vec::new(),
            generation: 0,
            request: Arc::new(Mutex::new(Request {
                chip: chip.id,
                ..Request::default()
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            running: false,
            started: Instant::now(),
            next_id: 0,
            pump: None,
        }
    }

    pub fn supported(&self) -> bool {
        probe::chip(self.chip.id).is_ok()
    }

    pub fn reads_pins(&self) -> bool {
        gpio::map(self.chip.id).is_some()
    }

    pub fn set_chip(&mut self, chip: &'static Chip, cx: &mut Context<Watcher>) {
        if self.chip.id == chip.id {
            return;
        }
        self.chip = chip;
        self.pins.clear();
        self.pins_changed.clear();
        self.reset_values();
        self.replan(cx);
    }

    pub fn show(&mut self, shown: Shown, cx: &mut Context<Watcher>) {
        if self.shown == shown {
            return;
        }
        if (self.shown == Shown::Pins) != (shown == Shown::Pins) {
            self.pins.clear();
            self.pins_changed.clear();
        }
        self.shown = shown;
        self.replan(cx);
    }

    fn pin_map(&self) -> Option<&'static GpioMap> {
        gpio::map(self.chip.id).filter(|_| self.shown == Shown::Pins)
    }

    pub fn set_rate(&mut self, rate: Rate, cx: &mut Context<Watcher>) {
        self.rate = rate;
        self.replan(cx);
    }

    pub fn retry(&mut self, cx: &mut Context<Watcher>) {
        if matches!(self.state, Watching::Failed { .. }) {
            self.state = Watching::Stopped;
            self.replan(cx);
        }
    }

    pub fn watching(&self, target: &Target) -> bool {
        self.watches.iter().any(|watch| {
            watch.target.address == target.address && watch.target.mangled == target.mangled
        })
    }

    pub fn add(&mut self, target: Target, cx: &mut Context<Watcher>) {
        if self.watching(&target) {
            return;
        }
        self.next_id += 1;
        let kind = ValueKind::guess(target.size);
        self.watches.push(Watch {
            id: self.next_id,
            target,
            kind,
            expanded: false,
            placement: Placement::Read,
            bytes: None,
            changed: false,
            history: VecDeque::new(),
            context: None,
            context_changed: Vec::new(),
        });
        self.replan(cx);
    }

    pub fn remove(&mut self, id: u64, cx: &mut Context<Watcher>) {
        self.watches.retain(|watch| watch.id != id);
        self.replan(cx);
    }

    pub fn set_kind(&mut self, id: u64, kind: ValueKind, cx: &mut Context<Watcher>) {
        if let Some(watch) = self.watches.iter_mut().find(|watch| watch.id == id) {
            watch.kind = kind;
            watch.history.clear();
            cx.notify();
        }
    }

    pub fn toggle(&mut self, id: u64, cx: &mut Context<Watcher>) {
        if let Some(watch) = self.watches.iter_mut().find(|watch| watch.id == id) {
            watch.expanded = !watch.expanded;
            watch.context = None;
            watch.context_changed.clear();
        }
        self.replan(cx);
    }

    pub fn resolve(&mut self, footprint: &Footprint, cx: &mut Context<Watcher>) {
        let known = self
            .pending
            .as_ref()
            .map_or(self.sha256.as_deref(), |pending| {
                Some(pending.sha256.as_str())
            });
        if known == Some(footprint.sha256.as_str()) {
            return;
        }
        if self.sha256.is_none() {
            self.sha256 = Some(footprint.sha256.clone());
            return;
        }
        self.pending = Some(footprint.clone());
        if !self.active {
            self.follow_build();
        }
        cx.notify();
    }

    pub fn waits_for_flash(&self) -> bool {
        self.pending.is_some()
    }

    fn follow_build(&mut self) {
        let Some(footprint) = self.pending.take() else {
            return;
        };
        self.sha256 = Some(footprint.sha256.clone());
        for watch in &mut self.watches {
            match watch.target.again(&footprint) {
                Some(target) => {
                    if target.address != watch.target.address || target.size != watch.target.size {
                        watch.history.clear();
                        watch.bytes = None;
                        watch.context = None;
                    }
                    watch.target = target;
                    watch.placement = Placement::Read;
                }
                None => watch.placement = Placement::Missing,
            }
        }
    }

    fn reset_values(&mut self) {
        for watch in &mut self.watches {
            watch.bytes = None;
            watch.history.clear();
            watch.context = None;
            watch.changed = false;
        }
    }

    fn wanted(&mut self) -> Vec<(u64, u64)> {
        self.parts.clear();
        let mut wanted = Vec::new();
        for watch in self
            .watches
            .iter()
            .filter(|watch| watch.placement != Placement::Missing)
        {
            wanted.push((watch.target.address, watch.target.size));
            self.parts.push(Part::Value(watch.id));
            if watch.expanded {
                wanted.push(peek::around(
                    self.chip.id,
                    watch.target.address,
                    watch.target.size,
                ));
                self.parts.push(Part::Context(watch.id));
            }
        }
        wanted
    }

    fn replan(&mut self, cx: &mut Context<Watcher>) {
        let wanted = self.wanted();
        let map = self.pin_map();
        let plan = peek::plan(self.chip.id, &wanted, map);
        for watch in &mut self.watches {
            let index = self
                .parts
                .iter()
                .position(|part| *part == Part::Value(watch.id));
            if watch.placement != Placement::Missing {
                watch.placement = if index.is_some_and(|index| plan.placed(index)) {
                    Placement::Read
                } else {
                    Placement::Skipped
                };
            }
        }
        let every = self
            .rate
            .every()
            .filter(|_| self.shown != Shown::Hidden && self.supported() && !plan.is_empty());
        self.generation += 1;
        {
            let mut request = self.request.lock().unwrap_or_else(PoisonError::into_inner);
            request.generation = self.generation;
            request.chip = self.chip.id;
            request.plan = plan;
            request.every = every;
        }
        if every.is_some() && !self.active && self.pending.is_some() {
            self.follow_build();
            return self.replan(cx);
        }
        self.active = every.is_some();
        let failed = matches!(self.state, Watching::Failed { .. });
        if self.active && !self.running && !failed {
            self.start(cx);
        }
        if !self.active && !failed {
            self.state = Watching::Stopped;
        }
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Watcher>) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        let hub = Arc::clone(&self.hub);
        let board = self.board.clone();
        let request = Arc::clone(&self.request);
        let spawned = thread::Builder::new()
            .name(format!("espx-watch-{board}"))
            .spawn(move || work(&hub, &board, &request, &cancel, &sender));
        if let Err(error) = spawned {
            self.state = Watching::Failed {
                code: ErrorCode::Spawn,
                message: format!("Could not start reading the board: {error}"),
            };
            return;
        }
        self.running = true;
        self.state = Watching::Live;
        self.pump = Some(stream::pump(receiver, cx, Watcher::apply));
    }

    fn apply(&mut self, updates: Vec<Update>, cx: &mut Context<Watcher>) {
        for update in updates {
            match update {
                Update::Read {
                    generation,
                    at,
                    reads,
                } => {
                    if generation == self.generation {
                        self.take(at, &reads);
                    }
                }
                Update::Paused(holder) if self.active => self.state = Watching::Paused(holder),
                Update::Resumed if self.active => {
                    self.state = Watching::Live;
                    if self.pending.is_some() {
                        self.follow_build();
                        self.replan(cx);
                    }
                }
                Update::Paused(_) | Update::Resumed => {}
                Update::Failed { code, message } => {
                    self.running = false;
                    self.pump = None;
                    self.state = Watching::Failed { code, message };
                }
            }
        }
        cx.notify();
    }

    fn take(&mut self, at: Instant, reads: &[Vec<u8>]) {
        let plan = self
            .request
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .plan
            .clone();
        self.state = Watching::Live;
        let seconds = at.duration_since(self.started).as_secs_f64();
        for (index, part) in self.parts.iter().enumerate() {
            let Some(bytes) = plan.value(reads, index) else {
                continue;
            };
            let (Part::Value(id) | Part::Context(id)) = *part;
            let Some(watch) = self.watches.iter_mut().find(|watch| watch.id == id) else {
                continue;
            };
            match part {
                Part::Value(_) => {
                    watch.changed = watch.bytes.as_deref().is_some_and(|before| before != bytes);
                    watch.bytes = Some(bytes.to_vec());
                    if let Some(number) = watch.kind.decode(bytes).number {
                        watch.history.push_back((seconds, number));
                        while watch.history.len() > HISTORY {
                            watch.history.pop_front();
                        }
                    }
                }
                Part::Context(_) => {
                    let base =
                        peek::around(self.chip.id, watch.target.address, watch.target.size).0;
                    watch.context_changed = match &watch.context {
                        Some((known, before)) if *known == base => before
                            .iter()
                            .zip(bytes)
                            .enumerate()
                            .filter(|(_, (old, new))| old != new)
                            .map(|(offset, _)| offset)
                            .collect(),
                        _ => Vec::new(),
                    };
                    watch.context = Some((base, bytes.to_vec()));
                }
            }
        }
        if let Some(map) = self.pin_map() {
            let pins = map.pins(&plan.words(reads));
            self.pins_changed = if self.pins.is_empty() {
                BTreeSet::new()
            } else {
                peek::changed(&self.pins, &pins)
                    .iter()
                    .map(|pin| pin.gpio)
                    .collect()
            };
            self.pins = pins;
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn work(
    hub: &Hub,
    board: &BoardId,
    request: &Mutex<Request>,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
) {
    let mut paused = false;
    let mut answered = false;
    let mut retried = false;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let (generation, chip, plan, every) = {
            let request = request.lock().unwrap_or_else(PoisonError::into_inner);
            (
                request.generation,
                request.chip,
                request.plan.clone(),
                request.every,
            )
        };
        let Some(every) = every else {
            thread::sleep(IDLE_POLL);
            continue;
        };
        let started = Instant::now();
        match hub.probe(board, chip, &plan.spans, Some(HOLDER)) {
            Ok(reads) => {
                answered = true;
                if paused {
                    paused = false;
                    updates.send(Update::Resumed).ok();
                }
                updates
                    .send(Update::Read {
                        generation,
                        at: started,
                        reads,
                    })
                    .ok();
            }
            Err(error) => {
                if let Some(holder) = error.leased_by() {
                    if !paused {
                        paused = true;
                        updates.send(Update::Paused(holder)).ok();
                    }
                } else if error.code() == ErrorCode::ProbeTimeout && !answered && !retried {
                    retried = true;
                    continue;
                } else {
                    updates
                        .send(Update::Failed {
                            code: error.code(),
                            message: wording::error(&error),
                        })
                        .ok();
                    return;
                }
            }
        }
        while started.elapsed() < every {
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let changed = request
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .generation
                != generation;
            if changed {
                break;
            }
            thread::sleep(SLICE.min(every.saturating_sub(started.elapsed())));
        }
    }
}
