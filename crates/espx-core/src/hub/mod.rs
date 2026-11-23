mod handle;
mod probing;
mod reader;
mod remote;
mod ring;
mod serve;
mod share;
mod socket;
pub mod wire;

#[cfg(test)]
mod tests;

pub use handle::Handle;
pub use probing::{EXCLUSIVE_WAIT, IDLE, PROBE_WAIT};
pub use reader::{Decoding, RECONNECT};
pub use remote::Remote;
pub use ring::{Batch, Cursor, Filter, Limits, Ring, Sequenced, SessionId, LIMITS};
pub use serve::{serve, Server};
pub use share::Attachment;
pub use wire::Attached;

use crate::board::{self, BoardId};
use crate::cargo::{self, Project};
use crate::error::Error;
use crate::espflash::{self, FlashLine, FlashOutput, Port};
use crate::event::Event;
use crate::lease::Leases;
use crate::monitor::{self, Link, Recorder, Session};
use crate::probe::{self, Probe, Span};
use probing::{Gate, Turn};
use reader::{Command, Current, Reader, Recording};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const HOLDER: &str = "espx";

pub trait Backend: Send + Sync {
    fn ports(&self) -> Result<Vec<Port>, Error>;
    fn open(&self, path: &str, baud: u32) -> Result<Box<dyn Link>, Error>;
    fn flash(
        &self,
        path: &str,
        project: &Project,
        options: &FlashOptions,
        line: &mut dyn FnMut(String),
    ) -> Result<(), Error>;
    fn probe(&self, port: &Port, board: &BoardId, chip: &str) -> Result<Box<dyn Probe>, Error>;
}

pub struct System;

impl Backend for System {
    fn ports(&self) -> Result<Vec<Port>, Error> {
        board::ports(true)
    }

    fn open(&self, path: &str, baud: u32) -> Result<Box<dyn Link>, Error> {
        monitor::open_port(path, baud)
    }

    fn flash(
        &self,
        path: &str,
        project: &Project,
        options: &FlashOptions,
        line: &mut dyn FnMut(String),
    ) -> Result<(), Error> {
        cargo::flash_logged(project, path, options.baud, &options.extra, line)
    }

    fn probe(&self, port: &Port, board: &BoardId, chip: &str) -> Result<Box<dyn Probe>, Error> {
        Ok(Box::new(probe::Session::open(port, board.as_str(), chip)?))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct MonitorOptions {
    pub baud: Option<u32>,
    pub decoding: Decoding,
    pub record: Option<PathBuf>,
    pub reset: bool,
}

impl MonitorOptions {
    pub fn for_project(project: Option<&Project>) -> MonitorOptions {
        MonitorOptions {
            baud: None,
            decoding: decoding(project),
            record: None,
            reset: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct FlashOptions {
    pub baud: Option<u32>,
    pub extra: Vec<String>,
    pub holder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct BoardState {
    pub id: BoardId,
    pub port: Port,
    pub connected: bool,
    pub lease: Option<String>,
    pub session: Option<SessionId>,
}

pub fn decoding(project: Option<&Project>) -> Decoding {
    Decoding {
        elf: project.and_then(Project::release_binary),
        defmt: project.is_some_and(|project| project.defmt),
        root: project.map(|project| project.dir.clone()),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Since {
    #[default]
    Now,
    Boot,
}

struct Open {
    session: SessionId,
    recording: Recording,
    decoding: Current,
    commands: Sender<Command>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Open {
    fn close(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Slot {
    port: Port,
    ring: Arc<Ring>,
    open: Option<Open>,
}

pub struct Hub {
    backend: Arc<dyn Backend>,
    limits: Limits,
    slots: Mutex<HashMap<BoardId, Slot>>,
    attaching: Mutex<()>,
    shares: Mutex<HashMap<SessionId, usize>>,
    leases: Leases,
    gate: Gate,
    next: AtomicU64,
}

impl Default for Hub {
    fn default() -> Hub {
        Hub::new()
    }
}

struct Held<'a> {
    leases: &'a Leases,
    board: BoardId,
    holder: String,
    acquired: bool,
    _turn: Turn<'a>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if self.acquired {
            let _ = self.leases.release(&self.board, &self.holder);
        }
    }
}

impl Hub {
    pub fn new() -> Hub {
        Hub::with_backend(Arc::new(System), LIMITS).probe_locks(crate::paths::probe_locks())
    }

    pub fn with_backend(backend: Arc<dyn Backend>, limits: Limits) -> Hub {
        Hub {
            backend,
            limits,
            slots: Mutex::new(HashMap::new()),
            attaching: Mutex::new(()),
            shares: Mutex::new(HashMap::new()),
            leases: Leases::default(),
            gate: Gate::new(None),
            next: AtomicU64::new(1),
        }
    }

    #[must_use]
    pub fn probe_locks(mut self, dir: PathBuf) -> Hub {
        self.gate = Gate::new(Some(dir));
        self
    }

    #[must_use]
    pub fn sessions_from(self, first: u64) -> Hub {
        self.next.store(first.max(1), Ordering::SeqCst);
        self
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<BoardId, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn known(&self, wanted: &BoardId) -> Option<(BoardId, Port)> {
        let slots = self.slots();
        slots
            .get_key_value(wanted)
            .or_else(|| {
                slots
                    .iter()
                    .find(|(_, slot)| slot.port.path == wanted.as_str())
            })
            .map(|(id, slot)| (id.clone(), slot.port.clone()))
    }

    fn resolve(&self, wanted: &BoardId) -> Result<(BoardId, Port), Error> {
        if let Some(known) = self.known(wanted) {
            return Ok(known);
        }
        let ports = self.backend.ports()?;
        board::find(&ports, wanted.as_str())
            .map(|port| (BoardId::of(port), port.clone()))
            .ok_or_else(|| Error::BoardNotAttached(wanted.to_string()))
    }

    fn ring(&self, id: &BoardId, port: &Port) -> Arc<Ring> {
        let mut slots = self.slots();
        let slot = slots.entry(id.clone()).or_insert_with(|| Slot {
            port: port.clone(),
            ring: Arc::new(Ring::new(self.limits)),
            open: None,
        });
        slot.port = port.clone();
        Arc::clone(&slot.ring)
    }

    fn commands(&self, id: &BoardId) -> Option<Sender<Command>> {
        self.slots()
            .get(id)
            .and_then(|slot| slot.open.as_ref())
            .map(|open| open.commands.clone())
    }

    fn exclusive(&self, id: &BoardId, holder: Option<&str>) -> Result<Held<'_>, Error> {
        let holder = holder.unwrap_or(HOLDER);
        let acquired = self.leases.acquire(id, holder)?;
        let turn = match self.gate.exclusive(id, holder) {
            Ok(turn) => turn,
            Err(e) => {
                if acquired {
                    let _ = self.leases.release(id, holder);
                }
                return Err(e);
            }
        };
        Ok(Held {
            leases: &self.leases,
            board: id.clone(),
            holder: holder.to_string(),
            acquired,
            _turn: turn,
        })
    }

    pub fn probe(
        &self,
        board: &BoardId,
        chip: &str,
        spans: &[Span],
        holder: Option<&str>,
    ) -> Result<Vec<Vec<u8>>, Error> {
        probe::check(chip, spans)?;
        let (id, port) = self.resolve(board)?;
        let holder = holder.unwrap_or(HOLDER);
        let _turn = self.gate.probe(&id, holder, || self.leases.holder(&id))?;
        let slot = self.gate.session(&id);
        let mut session = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if session.open.as_ref().is_some_and(|open| open.chip != chip) {
            session.close();
        }
        if session.open.is_none() {
            let file = self.gate.session_lock(&id)?;
            let probe = self.backend.probe(&port, &id, chip)?;
            Gate::opened(Gate::open(chip, probe, file), &slot, &mut session);
        }
        let Some(open) = session.open.as_mut() else {
            return Err(Error::ProbeFailed {
                detail: "the probe session closed".to_string(),
            });
        };
        match open.probe.read(spans) {
            Ok(data) => {
                open.last = Instant::now();
                Ok(data)
            }
            Err(e) => {
                session.close();
                Err(e)
            }
        }
    }

    pub fn probing(&self, board: &BoardId) -> bool {
        let id = self
            .known(board)
            .map_or_else(|| board.clone(), |(id, _)| id);
        self.gate.is_open(&id)
    }

    pub fn boards(&self) -> Vec<BoardState> {
        let ports = self.backend.ports().unwrap_or_default();
        let slots = self.slots();
        let state = |id: BoardId, port: Port, connected: bool| BoardState {
            lease: self.leases.holder(&id),
            session: slots
                .get(&id)
                .and_then(|slot| slot.open.as_ref())
                .map(|open| open.session),
            id,
            port,
            connected,
        };
        let mut boards: Vec<BoardState> = ports
            .iter()
            .filter(|port| board::is_dev_board(port) || slots.contains_key(&BoardId::of(port)))
            .map(|port| state(BoardId::of(port), port.clone(), true))
            .collect();
        for (id, slot) in slots.iter() {
            if slot.open.is_some() && !boards.iter().any(|board| &board.id == id) {
                boards.push(state(id.clone(), slot.port.clone(), false));
            }
        }
        boards
    }

    pub fn attach(&self, board: &BoardId, options: MonitorOptions) -> Result<SessionId, Error> {
        self.open(board, options).map(|attached| attached.session)
    }

    fn open(&self, board: &BoardId, options: MonitorOptions) -> Result<Attached, Error> {
        let _attaching = self
            .attaching
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (id, port) = self.resolve(board)?;
        let joined = self.slots().get(&id).and_then(|slot| {
            let open = slot.open.as_ref()?;
            Some((
                open.session,
                slot.ring.end(),
                open.commands.clone(),
                Arc::clone(&open.decoding),
            ))
        });
        if let Some((session, start, commands, current)) = joined {
            return Ok(Attached {
                session,
                joined: true,
                start,
                decoding: adopt(&commands, &current, options.decoding),
            });
        }
        let _turn = if options.reset {
            Some(self.gate.exclusive(&id, HOLDER)?)
        } else {
            None
        };
        let baud = monitor::baud_or_default(options.baud);
        let link = self.backend.open(&port.path, baud)?;
        let recorder = options
            .record
            .as_deref()
            .map(Recorder::create)
            .transpose()?;
        let recording: Recording = Arc::new(Mutex::new(options.record.clone()));
        let current: Current = Arc::new(Mutex::new(options.decoding.clone()));
        let ring = self.ring(&id, &port);
        let start = ring.end();
        let session = SessionId(self.next.fetch_add(1, Ordering::SeqCst));
        ring.open(session);
        let (commands, receiver) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (started, ready) = mpsc::channel();
        let reader = Reader {
            board: id.clone(),
            path: port.path.clone(),
            baud,
            backend: Arc::clone(&self.backend),
            ring,
            decoding: Arc::clone(&current),
            recorder,
            recording: Arc::clone(&recording),
            commands: receiver,
            stop: Arc::clone(&stop),
            started: Some(started),
        };
        let reset = options.reset;
        let thread = std::thread::spawn(move || reader.run(link, reset));
        if let Some(slot) = self.slots().get_mut(&id) {
            slot.open = Some(Open {
                session,
                recording,
                decoding: current,
                commands,
                stop,
                thread: Some(thread),
            });
        }
        let _ = ready.recv_timeout(RECONNECT);
        Ok(Attached {
            session,
            joined: false,
            start,
            decoding: options.decoding,
        })
    }

    fn session_ring(&self, session: SessionId) -> Result<Arc<Ring>, Error> {
        self.slots()
            .values()
            .find(|slot| {
                slot.open
                    .as_ref()
                    .is_some_and(|open| open.session == session)
            })
            .map(|slot| Arc::clone(&slot.ring))
            .ok_or(Error::SessionClosed(session.0))
    }

    pub fn read(
        &self,
        session: SessionId,
        cursor: Cursor,
        max: usize,
        wait: Duration,
        filter: &Filter,
    ) -> Result<Batch, Error> {
        self.session_ring(session)?
            .read(session, cursor, max, wait, filter)
    }

    pub fn end(&self, session: SessionId) -> Result<Cursor, Error> {
        Ok(self.session_ring(session)?.end())
    }

    pub fn write(&self, board: &BoardId, data: &[u8]) -> Result<(), Error> {
        let (id, _) = self.resolve(board)?;
        let commands = self
            .commands(&id)
            .ok_or_else(|| Error::NotAttached(id.to_string()))?;
        ask(&commands, |reply| Command::Write(data.to_vec(), reply))
    }

    pub fn record(&self, board: &BoardId, path: Option<&Path>) -> Result<(), Error> {
        self.record_since(board, path, Since::Now)
    }

    pub fn record_since(
        &self,
        board: &BoardId,
        path: Option<&Path>,
        since: Since,
    ) -> Result<(), Error> {
        let (id, _) = self.resolve(board)?;
        let commands = self
            .commands(&id)
            .ok_or_else(|| Error::NotAttached(id.to_string()))?;
        let recorder = path.map(monitor::Recorder::create).transpose()?;
        ask(&commands, |reply| Command::Record(recorder, since, reply))
    }

    pub fn recording(&self, board: &BoardId) -> Option<PathBuf> {
        let (id, _) = self.known(board)?;
        let recording = Arc::clone(&self.slots().get(&id)?.open.as_ref()?.recording);
        let path = recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        path
    }

    pub fn reset(&self, board: &BoardId, holder: Option<&str>) -> Result<(), Error> {
        let (id, port) = self.resolve(board)?;
        let _held = self.exclusive(&id, holder)?;
        if let Some(commands) = self.commands(&id) {
            return ask(&commands, Command::Reset);
        }
        let mut link = self
            .backend
            .open(&port.path, monitor::baud_or_default(None))?;
        link.reset().map_err(|e| Error::BoardUnreachable {
            port: Some(port.path.clone()),
            detail: e.to_string(),
        })?;
        self.ring(&id, &port).push(Event::Reset);
        Ok(())
    }

    pub fn flash(
        &self,
        board: &BoardId,
        project: &Project,
        mut options: FlashOptions,
        sink: &mut dyn FnMut(FlashOutput),
    ) -> Result<(), Error> {
        let (id, port) = self.resolve(board)?;
        let holder = options.holder.take();
        let _held = self.exclusive(&id, holder.as_deref())?;
        let ring = self.ring(&id, &port);
        let commands = self.commands(&id);
        if let Some(commands) = &commands {
            let (reply, answer) = mpsc::channel();
            if commands.send(Command::Release(reply)).is_ok() {
                let _ = answer.recv();
            }
        }
        let mut started: Option<Instant> = None;
        let mut size = None;
        let begin = |started: &mut Option<Instant>| {
            if started.is_none() {
                *started = Some(Instant::now());
                ring.push(Event::Flashing {
                    percent: 0,
                    offset: None,
                });
            }
        };
        let mut progress = espflash::FlashProgress::default();
        let flashed = self
            .backend
            .flash(&port.path, project, &options, &mut |line| {
                match progress.line(&line) {
                    Some(FlashLine::Debug) => return,
                    Some(FlashLine::Written(written)) => {
                        begin(&mut started);
                        ring.push(Event::Flashing {
                            percent: written.percent(),
                            offset: Some(written.offset),
                        });
                        sink(FlashOutput::Written(written));
                        return;
                    }
                    Some(FlashLine::Size(bytes)) => {
                        size = Some(bytes);
                        begin(&mut started);
                    }
                    None => {}
                }
                sink(FlashOutput::Line(&line));
            });
        if flashed.is_ok() {
            begin(&mut started);
            ring.push(Event::Flashing {
                percent: 100,
                offset: None,
            });
            let elapsed = started.map_or(Duration::ZERO, |at| at.elapsed());
            ring.push(Event::Flashed {
                bytes: size.unwrap_or_default(),
                ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            });
        }
        let back = match &commands {
            Some(commands) => ask(commands, |reply| {
                Command::Reacquire(Some(decoding(Some(project))), reply)
            }),
            None => Ok(()),
        };
        flashed.and(back)
    }

    pub fn borrow<T>(
        &self,
        board: &BoardId,
        holder: Option<&str>,
        work: impl FnOnce(&Port) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (id, port) = self.resolve(board)?;
        let _held = self.exclusive(&id, holder)?;
        let commands = self.commands(&id);
        if let Some(commands) = &commands {
            let (reply, answer) = mpsc::channel();
            if commands.send(Command::Release(reply)).is_ok() {
                let _ = answer.recv();
            }
        }
        let result = work(&port);
        let back = match &commands {
            Some(commands) => ask(commands, |reply| Command::Reacquire(None, reply)),
            None => Ok(()),
        };
        result.and_then(|value| back.map(|()| value))
    }

    pub fn detach(&self, session: SessionId) {
        let open = self.slots().values_mut().find_map(|slot| {
            if slot
                .open
                .as_ref()
                .is_some_and(|open| open.session == session)
            {
                slot.ring.close();
                slot.open.take()
            } else {
                None
            }
        });
        if let Some(open) = open {
            open.close();
        }
    }

    pub fn holder(&self, board: &BoardId) -> Option<String> {
        let id = self
            .known(board)
            .map_or_else(|| board.clone(), |(id, _)| id);
        self.leases.holder(&id)
    }

    pub fn last_boot(&self, board: &BoardId) -> Option<Sequenced> {
        let ring = self
            .known(board)
            .and_then(|(id, _)| self.slots().get(&id).map(|slot| Arc::clone(&slot.ring)))?;
        ring.last_boot()
    }

    pub fn lease(&self, board: &BoardId, holder: &str) -> Result<(), Error> {
        let (id, _) = self.resolve(board)?;
        let _turn = self.gate.exclusive(&id, holder)?;
        self.leases.acquire(&id, holder).map(|_| ())
    }

    pub fn release(&self, board: &BoardId, holder: &str) -> Result<(), Error> {
        let id = self
            .known(board)
            .map_or_else(|| board.clone(), |(id, _)| id);
        self.leases.release(&id, holder)
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.gate.close_all();
        let open: Vec<Open> = self
            .slots()
            .values_mut()
            .filter_map(|slot| {
                slot.ring.close();
                slot.open.take()
            })
            .collect();
        for open in open {
            open.close();
        }
    }
}

fn adopt(commands: &Sender<Command>, current: &Current, offered: Decoding) -> Decoding {
    if offered.elf.is_some() {
        let (reply, answer) = mpsc::channel();
        if commands.send(Command::Adopt(offered, reply)).is_ok() {
            let _ = answer.recv();
        }
    }
    current
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn ask(
    commands: &Sender<Command>,
    command: impl FnOnce(Sender<Result<(), Error>>) -> Command,
) -> Result<(), Error> {
    let (reply, answer) = mpsc::channel();
    commands
        .send(command(reply))
        .map_err(|_| Error::Interrupted)?;
    answer.recv().unwrap_or(Err(Error::Interrupted))
}

pub fn stream(hub: &Arc<Handle>, session: SessionId, from: Cursor) -> Session {
    let hub = Arc::clone(hub);
    Session::spawn(move |tx, stop| {
        let mut cursor = from;
        let all = Filter::default();
        while !stop.load(Ordering::SeqCst) {
            let batch = match hub.read(session, cursor, 512, Duration::from_millis(100), &all) {
                Ok(batch) => batch,
                Err(Error::SessionClosed(_)) => return Ok(()),
                Err(e) => return Err(e),
            };
            if batch.dropped > 0 {
                let warning = Event::Warning {
                    message: format!(
                        "{} events were dropped because this reader fell behind",
                        batch.dropped
                    ),
                };
                if tx.send(warning).is_err() {
                    return Ok(());
                }
            }
            for item in batch.events {
                if tx.send(item.event).is_err() {
                    return Ok(());
                }
            }
            cursor = batch.next;
        }
        Ok(())
    })
}
