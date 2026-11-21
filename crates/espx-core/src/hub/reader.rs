use super::ring::Ring;
use super::Backend;
use super::Since;
use crate::board::BoardId;
use crate::decode::Decoder;
use crate::error::Error;
use crate::event::Event;
use crate::monitor::{Link, Recorder};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub type Recording = Arc<Mutex<Option<PathBuf>>>;
pub type Current = Arc<Mutex<Decoding>>;

pub const RECONNECT: Duration = Duration::from_secs(10);
const SETTLE: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Decoding {
    pub elf: Option<PathBuf>,
    pub defmt: bool,
    pub root: Option<PathBuf>,
}

impl Decoding {
    fn decoder(&self, out: &mut Vec<Event>) -> Decoder {
        Decoder::new(self.elf.as_deref(), self.defmt, self.root.as_deref(), out)
    }
}

pub enum Command {
    Write(Vec<u8>, Sender<Result<(), Error>>),
    Reset(Sender<Result<(), Error>>),
    Release(Sender<()>),
    Reacquire(Option<Decoding>, Sender<Result<(), Error>>),
    Adopt(Decoding, Sender<()>),
    Record(Option<Recorder>, Since, Sender<Result<(), Error>>),
}

struct Waiter {
    reply: Sender<Result<(), Error>>,
    reset: bool,
    settled: Option<Instant>,
    give_up: Instant,
}

pub struct Reader {
    pub board: BoardId,
    pub path: String,
    pub baud: u32,
    pub backend: Arc<dyn Backend>,
    pub ring: Arc<Ring>,
    pub decoding: Current,
    pub recorder: Option<Recorder>,
    pub recording: Recording,
    pub commands: Receiver<Command>,
    pub stop: Arc<AtomicBool>,
    pub started: Option<std::sync::mpsc::Sender<()>>,
}

struct Live {
    link: Option<Box<dyn Link>>,
    released: bool,
    waiter: Option<Waiter>,
    decoder: Decoder,
    out: Vec<Event>,
}

impl Reader {
    pub fn run(mut self, link: Box<dyn Link>, reset: bool) {
        let mut out = Vec::new();
        let decoder = self.decoder(&mut out);
        let mut live = Live {
            link: Some(link),
            released: false,
            waiter: None,
            decoder,
            out,
        };
        if reset {
            self.reset(&mut live, true);
        }
        self.publish(&mut live.out);
        if let Some(started) = self.started.take() {
            let _ = started.send(());
        }
        let mut buf = [0u8; 4096];
        while !self.stop.load(Ordering::SeqCst) {
            while let Ok(command) = self.commands.try_recv() {
                self.handle(command, &mut live);
            }
            if let Some(link) = live.link.as_mut() {
                match link.read(&mut buf) {
                    Ok(0) => live.decoder.tick(&mut live.out),
                    Ok(n) => {
                        self.record(&Event::bytes(&buf[..n]), &mut live.out);
                        live.decoder.feed(&buf[..n], &mut live.out);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                        live.decoder.tick(&mut live.out);
                    }
                    Err(_) => {
                        live.link = None;
                        live.decoder.tick(&mut live.out);
                        live.out.push(Event::Detached {
                            path: self.path.clone(),
                        });
                    }
                }
            } else if live.released || !self.reconnect(&mut live) {
                match self.commands.recv_timeout(RETRY) {
                    Ok(command) => self.handle(command, &mut live),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            self.answer(&mut live);
            self.publish(&mut live.out);
        }
        live.decoder.tick(&mut live.out);
        self.publish(&mut live.out);
    }

    fn handle(&mut self, command: Command, live: &mut Live) {
        match command {
            Command::Write(data, reply) => {
                let result = match live.link.as_mut() {
                    Some(link) => link.write(&data).map_err(|e| self.unreachable(&e)),
                    None => Err(self.disconnected()),
                };
                let _ = reply.send(result);
            }
            Command::Reset(reply) => {
                if live.link.is_none() {
                    let _ = reply.send(Err(self.disconnected()));
                    return;
                }
                self.reset(live, false);
                live.waiter = Some(Waiter {
                    reply,
                    reset: false,
                    settled: Some(Instant::now() + SETTLE),
                    give_up: Instant::now() + RECONNECT,
                });
            }
            Command::Release(reply) => {
                live.decoder.tick(&mut live.out);
                live.link = None;
                live.released = true;
                let _ = reply.send(());
            }
            Command::Record(recorder, since, reply) => {
                let _ = reply.send(self.start_recording(recorder, since, live));
            }
            Command::Adopt(offered, reply) => {
                if self.decoding().elf.is_none() && offered.elf.is_some() {
                    live.decoder.tick(&mut live.out);
                    self.set_decoding(offered);
                    live.decoder = self.decoder(&mut live.out);
                }
                let _ = reply.send(());
            }
            Command::Reacquire(decoding, reply) => {
                if let Some(decoding) = decoding {
                    self.set_decoding(decoding);
                }
                live.decoder = self.decoder(&mut live.out);
                live.released = false;
                live.waiter = Some(Waiter {
                    reply,
                    reset: true,
                    settled: None,
                    give_up: Instant::now() + RECONNECT,
                });
            }
        }
    }

    fn decoding(&self) -> Decoding {
        self.decoding
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_decoding(&self, decoding: Decoding) {
        *self.decoding.lock().unwrap_or_else(PoisonError::into_inner) = decoding;
    }

    fn decoder(&self, out: &mut Vec<Event>) -> Decoder {
        self.decoding().decoder(out)
    }

    fn reconnect(&mut self, live: &mut Live) -> bool {
        let Ok(ports) = self.backend.ports() else {
            return false;
        };
        let Some(port) = ports.iter().find(|port| BoardId::of(port) == self.board) else {
            return false;
        };
        let Ok(link) = self.backend.open(&port.path, self.baud) else {
            return false;
        };
        self.path.clone_from(&port.path);
        live.link = Some(link);
        live.out.push(Event::Reconnected {
            path: self.path.clone(),
        });
        if let Some(waiter) = live.waiter.as_mut().filter(|waiter| waiter.reset) {
            waiter.reset = false;
            waiter.settled = Some(Instant::now() + SETTLE);
            self.reset(live, true);
        }
        true
    }

    fn reset(&mut self, live: &mut Live, clear: bool) {
        let Some(link) = live.link.as_mut() else {
            return;
        };
        if clear {
            link.clear();
        }
        live.decoder.tick(&mut live.out);
        match link.reset() {
            Ok(()) => live.out.push(Event::Reset),
            Err(e) => live.out.push(Event::Warning {
                message: format!("could not reset the board on {}: {e}", self.path),
            }),
        }
    }

    fn answer(&self, live: &mut Live) {
        let now = Instant::now();
        let Some(waiter) = live.waiter.as_ref() else {
            return;
        };
        let result = if live.link.is_some() && waiter.settled.is_some_and(|at| now >= at) {
            Ok(())
        } else if live.link.is_none() && now >= waiter.give_up {
            Err(Error::BoardGone {
                board: self.board.to_string(),
                after: format!("{}s", RECONNECT.as_secs()),
            })
        } else {
            return;
        };
        if let Some(waiter) = live.waiter.take() {
            let _ = waiter.reply.send(result);
        }
    }

    fn set_recorder(&mut self, recorder: Option<Recorder>) {
        *self
            .recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = recorder
            .as_ref()
            .map(|recorder| recorder.path().to_path_buf());
        self.recorder = recorder;
    }

    fn start_recording(
        &mut self,
        recorder: Option<Recorder>,
        since: Since,
        live: &mut Live,
    ) -> Result<(), Error> {
        let Some(mut recorder) = recorder else {
            self.set_recorder(None);
            return Ok(());
        };
        if since == Since::Boot {
            self.publish(&mut live.out);
            for item in self.ring.since_boot() {
                recorder.write_at(item.ts, &item.event)?;
            }
        }
        self.set_recorder(Some(recorder));
        Ok(())
    }

    fn record(&mut self, event: &Event, out: &mut Vec<Event>) {
        let Some(recorder) = self.recorder.as_mut() else {
            return;
        };
        if let Err(e) = recorder.write(event) {
            self.set_recorder(None);
            out.push(Event::Warning {
                message: format!("stopped recording: {e}"),
            });
        }
    }

    fn publish(&mut self, out: &mut Vec<Event>) {
        for event in std::mem::take(out) {
            let mut warnings = Vec::new();
            self.record(&event, &mut warnings);
            self.ring.push(event);
            for warning in warnings {
                self.ring.push(warning);
            }
        }
    }

    fn unreachable(&self, e: &std::io::Error) -> Error {
        Error::BoardUnreachable {
            port: Some(self.path.clone()),
            detail: e.to_string(),
        }
    }

    fn disconnected(&self) -> Error {
        Error::BoardUnreachable {
            port: Some(self.path.clone()),
            detail: "the board is not connected right now".to_string(),
        }
    }
}
