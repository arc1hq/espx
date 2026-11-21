use espx_core::board::BoardId;
use espx_core::cargo::Project;
use espx_core::error::Error;
use espx_core::espflash::Port;
use espx_core::event::{unhex, Event, Stamped};
use espx_core::hub::{Backend, FlashOptions, System};
use espx_core::monitor::{self, Link};
use espx_core::probe::Probe;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub const PREFIX: &str = "replay:";
const MAX_GAP: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_millis(100);

pub fn port_path(file: &Path) -> String {
    format!("{PREFIX}{}", file.display())
}

pub fn is_replay(path: &str) -> bool {
    path.starts_with(PREFIX)
}

fn port(file: &Path) -> Port {
    Port {
        path: port_path(file),
        usb: None,
        description: "recording".to_string(),
        board_id: None,
        warning: None,
    }
}

#[derive(Default)]
pub struct Recordings {
    files: Mutex<Vec<PathBuf>>,
}

impl Recordings {
    pub fn add(&self, file: &Path) -> Result<Port, Error> {
        Replay::load(file)?;
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if !files.iter().any(|known| known == file) {
            files.push(file.to_path_buf());
        }
        Ok(port(file))
    }

    fn ports(&self) -> Vec<Port> {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|file| port(file))
            .collect()
    }
}

impl Backend for Recordings {
    fn ports(&self) -> Result<Vec<Port>, Error> {
        let mut ports = System.ports().unwrap_or_default();
        ports.extend(Recordings::ports(self));
        Ok(ports)
    }

    fn open(&self, path: &str, baud: u32) -> Result<Box<dyn Link>, Error> {
        match path.strip_prefix(PREFIX) {
            Some(file) => Ok(Box::new(Replay::load(Path::new(file))?)),
            None => System.open(path, baud),
        }
    }

    fn flash(
        &self,
        path: &str,
        project: &Project,
        options: &FlashOptions,
        line: &mut dyn FnMut(String),
    ) -> Result<(), Error> {
        if is_replay(path) {
            return Err(Error::CommandFailed(format!(
                "{path} is a recording; it can be read, written and reset, not flashed"
            )));
        }
        System.flash(path, project, options, line)
    }

    fn probe(&self, port: &Port, board: &BoardId, chip: &str) -> Result<Box<dyn Probe>, Error> {
        if is_replay(&port.path) {
            return Err(Error::CommandFailed(format!(
                "{} is a recording; it has no memory to read",
                port.path
            )));
        }
        System.probe(port, board, chip)
    }
}

struct Replay {
    chunks: Vec<(Duration, Vec<u8>)>,
    next: usize,
    started: Instant,
    pending: Vec<u8>,
}

impl Replay {
    fn load(file: &Path) -> Result<Replay, Error> {
        let mut offset = Duration::ZERO;
        let mut previous: Option<u64> = None;
        let mut chunks = Vec::new();
        for Stamped { ts, event } in monitor::read_recording(file)? {
            let Event::Bytes { hex } = event else {
                continue;
            };
            if let Some(previous) = previous {
                offset += Duration::from_millis(ts.saturating_sub(previous)).min(MAX_GAP);
            }
            previous = Some(ts);
            if let Some(bytes) = unhex(&hex) {
                chunks.push((offset, bytes));
            }
        }
        if chunks.is_empty() {
            return Err(Error::Recording {
                path: file.display().to_string(),
                detail: "it holds no bytes to replay; record it with `espx monitor --record`"
                    .to_string(),
            });
        }
        Ok(Replay {
            chunks,
            next: 0,
            started: Instant::now(),
            pending: Vec::new(),
        })
    }

    fn idle(wait: Duration) -> io::Result<usize> {
        thread::sleep(wait.min(IDLE));
        Err(io::Error::new(io::ErrorKind::TimedOut, "replay idle"))
    }
}

impl Link for Replay {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pending.is_empty() {
            let Some((at, bytes)) = self.chunks.get(self.next) else {
                return Replay::idle(IDLE);
            };
            let due = self.started + *at;
            let now = Instant::now();
            if now < due {
                let wait = due - now;
                if wait >= IDLE {
                    return Replay::idle(IDLE);
                }
                thread::sleep(wait);
            }
            self.pending.clone_from(bytes);
            self.next += 1;
        }
        let n = self.pending.len().min(buf.len());
        buf[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }

    fn write(&mut self, _data: &[u8]) -> io::Result<()> {
        Ok(())
    }

    fn reset(&mut self) -> io::Result<()> {
        self.next = 0;
        self.started = Instant::now();
        self.pending.clear();
        Ok(())
    }

    fn clear(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/recording-c6-hello.jsonl"
    );

    fn drain(link: &mut dyn Link) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf = [0u8; 64];
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match link.read(&mut buf) {
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(_) if String::from_utf8_lossy(&out).contains("Hello world!") => break,
                Err(_) => {}
            }
        }
        out
    }

    #[test]
    fn a_recording_plays_its_bytes_and_starts_over_on_reset() {
        let recordings = Recordings::default();
        let port = recordings.add(Path::new(HELLO)).unwrap();
        assert!(is_replay(&port.path));
        assert!(Backend::ports(&recordings)
            .unwrap()
            .iter()
            .any(|p| p.path == port.path));
        let mut link = recordings.open(&port.path, 115_200).unwrap();
        let first = drain(link.as_mut());
        assert!(String::from_utf8_lossy(&first).contains("Hello world!"));
        link.write(b"help\n").unwrap();
        link.reset().unwrap();
        assert_eq!(drain(link.as_mut()), first);
        assert!(recordings
            .add(Path::new("/no/such/recording.jsonl"))
            .is_err());
    }

    #[test]
    fn only_a_gap_as_long_as_the_read_timeout_reads_as_idle() {
        let mut link = Replay {
            chunks: vec![
                (Duration::ZERO, b"====".to_vec()),
                (Duration::from_millis(30), b" PANIC ".to_vec()),
                (Duration::from_millis(60), b"====\n".to_vec()),
                (Duration::from_millis(300), b"later\n".to_vec()),
            ],
            next: 0,
            started: Instant::now(),
            pending: Vec::new(),
        };
        let mut buf = [0u8; 64];
        let mut reads = Vec::new();
        while reads.len() < 6 {
            reads.push(match link.read(&mut buf) {
                Ok(n) => String::from_utf8_lossy(&buf[..n]).into_owned(),
                Err(e) => {
                    assert_eq!(e.kind(), io::ErrorKind::TimedOut);
                    "idle".to_string()
                }
            });
            if reads.last().is_some_and(|read| read == "later\n") {
                break;
            }
        }
        let first_idle = reads.iter().position(|read| read == "idle");
        assert_eq!(&reads[..3], ["====", " PANIC ", "====\n"], "{reads:?}");
        assert_eq!(first_idle, Some(3), "{reads:?}");
        assert_eq!(
            reads.last().map(String::as_str),
            Some("later\n"),
            "{reads:?}"
        );
    }
}
