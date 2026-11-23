#![expect(clippy::disallowed_methods)]

use crate::error::Error;
use crate::event::{Event, Stamped};
use serialport::SerialPort;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEFAULT_BAUD: u32 = 115_200;
pub const READ_TIMEOUT: Duration = Duration::from_millis(100);
const OPEN_ATTEMPTS: u32 = 20;
const RETRY: Duration = Duration::from_millis(100);
const RESET_HOLD: Duration = Duration::from_millis(100);
const LINES_SETTLE: Duration = Duration::from_millis(10);

pub struct Session {
    pub events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), Error>>>,
}

impl Session {
    pub fn spawn(
        run: impl FnOnce(Sender<Event>, Arc<AtomicBool>) -> Result<(), Error> + Send + 'static,
    ) -> Session {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let flag = Arc::clone(&stop);
        let thread = thread::spawn(move || run(tx, flag));
        Session {
            events: rx,
            stop,
            thread: Some(thread),
        }
    }

    pub fn stop(mut self) -> Result<(), Error> {
        self.stop.store(true, Ordering::SeqCst);
        self.join()
    }

    pub fn finish(mut self) -> Result<(), Error> {
        self.join()
    }

    fn join(&mut self) -> Result<(), Error> {
        self.thread.take().map_or(Ok(()), |thread| {
            thread.join().unwrap_or(Err(Error::Interrupted))
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.join();
    }
}

pub fn baud_or_default(baud: Option<u32>) -> u32 {
    baud.or_else(|| {
        std::env::var("MONITOR_BAUD")
            .ok()
            .and_then(|text| text.replace('_', "").parse().ok())
    })
    .unwrap_or(DEFAULT_BAUD)
}

pub trait Link: Send {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, data: &[u8]) -> io::Result<()>;
    fn reset(&mut self) -> io::Result<()>;
    fn clear(&mut self);
}

struct Serial(Box<dyn SerialPort>);

impl Link for Serial {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.write_all(data)?;
        self.0.flush()
    }

    fn reset(&mut self) -> io::Result<()> {
        reset_board(self.0.as_mut()).map_err(io::Error::from)
    }

    fn clear(&mut self) {
        let _ = self.0.clear(serialport::ClearBuffer::Input);
    }
}

pub fn open_port(path: &str, baud: u32) -> Result<Box<dyn Link>, Error> {
    let mut last = None;
    for _ in 0..OPEN_ATTEMPTS {
        match try_open(path, baud) {
            Ok(port) => return Ok(Box::new(Serial(port))),
            Err(e) if e.kind() == serialport::ErrorKind::NoDevice && !held(&e) => {
                last = Some(e);
                break;
            }
            Err(e) => last = Some(e),
        }
        thread::sleep(RETRY);
    }
    Err(Error::BoardUnreachable {
        port: Some(path.to_string()),
        detail: last.map_or_else(|| "could not open the port".to_string(), |e| e.description),
    })
}

fn held(error: &serialport::Error) -> bool {
    cfg!(windows) && error.description.contains("denied")
}

pub fn try_open_port(path: &str, baud: u32) -> Option<Box<dyn Link>> {
    try_open(path, baud)
        .ok()
        .map(|port| Box::new(Serial(port)) as Box<dyn Link>)
}

fn try_open(path: &str, baud: u32) -> serialport::Result<Box<dyn SerialPort>> {
    serialport::new(path, baud).timeout(READ_TIMEOUT).open()
}

fn reset_board(port: &mut dyn SerialPort) -> serialport::Result<()> {
    port.write_data_terminal_ready(false)?;
    request_to_send(port, false)?;
    thread::sleep(LINES_SETTLE);
    request_to_send(port, true)?;
    thread::sleep(RESET_HOLD);
    request_to_send(port, false)
}

fn request_to_send(port: &mut dyn SerialPort, level: bool) -> serialport::Result<()> {
    port.write_request_to_send(level)?;
    if cfg!(windows) {
        port.write_data_terminal_ready(false)?;
    }
    Ok(())
}

pub struct Recorder {
    path: PathBuf,
    file: BufWriter<File>,
}

impl Recorder {
    pub fn create(path: &Path) -> Result<Recorder, Error> {
        let failed = |source| Error::WriteFailed {
            path: path.display().to_string(),
            source,
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        let file = File::create(path).map_err(|source| Error::WriteFailed {
            path: path.display().to_string(),
            source,
        })?;
        Ok(Recorder {
            path: path.to_path_buf(),
            file: BufWriter::new(file),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(&mut self, event: &Event) -> Result<(), Error> {
        self.write_stamped(&event.stamped())
    }

    pub fn write_at(&mut self, ts: u64, event: &Event) -> Result<(), Error> {
        self.write_stamped(&Stamped {
            ts,
            event: event.clone(),
        })
    }

    fn write_stamped(&mut self, stamped: &Stamped) -> Result<(), Error> {
        let text =
            serde_json::to_string(stamped).map_err(|e| Error::CommandFailed(e.to_string()))?;
        self.file
            .write_all(text.as_bytes())
            .and_then(|()| self.file.write_all(b"\n"))
            .and_then(|()| self.file.flush())
            .map_err(|source| Error::WriteFailed {
                path: self.path.display().to_string(),
                source,
            })
    }
}

pub fn read_recording(path: &Path) -> Result<Vec<Stamped>, Error> {
    let text = std::fs::read_to_string(path).map_err(|e| Error::Recording {
        path: path.display().to_string(),
        detail: e.to_string(),
    })?;
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| {
            serde_json::from_str(line).map_err(|e| Error::Recording {
                path: path.display().to_string(),
                detail: format!("line {}: {e}", i + 1),
            })
        })
        .collect()
}

pub fn replay(path: &Path, fast: bool) -> Result<Session, Error> {
    let recorded = read_recording(path)?;
    Ok(Session::spawn(move |tx, flag| {
        play(recorded, fast, &flag, |stamped| {
            tx.send(stamped.event).is_ok()
        });
        Ok(())
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    Times(u32),
    Instant,
}

pub fn play(
    recorded: Vec<Stamped>,
    fast: bool,
    stop: &AtomicBool,
    each: impl FnMut(Stamped) -> bool,
) {
    let speed = if fast {
        Speed::Instant
    } else {
        Speed::Times(1)
    };
    play_at(recorded, speed, stop, each);
}

pub fn play_at(
    recorded: impl IntoIterator<Item = Stamped>,
    speed: Speed,
    stop: &AtomicBool,
    mut each: impl FnMut(Stamped) -> bool,
) {
    let mut previous: Option<u64> = None;
    let started = Instant::now();
    let mut offset = Duration::ZERO;
    for stamped in recorded {
        if matches!(stamped.event, Event::Bytes { .. }) {
            continue;
        }
        if let (Speed::Times(times), Some(previous)) = (speed, previous) {
            offset += Duration::from_millis(stamped.ts.saturating_sub(previous)) / times.max(1);
            loop {
                let left = offset.saturating_sub(started.elapsed());
                if left.is_zero() {
                    break;
                }
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                thread::sleep(left.min(Duration::from_millis(50)));
            }
        }
        previous = Some(stamped.ts);
        if stop.load(Ordering::SeqCst) || !each(stamped) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDING: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/recording-c6-hello.jsonl"
    );

    #[test]
    fn a_missing_port_is_unreachable_not_a_panic() {
        let error = open_port("/dev/espx-no-such-port", DEFAULT_BAUD)
            .err()
            .unwrap();
        assert!(try_open_port("/dev/espx-no-such-port", DEFAULT_BAUD).is_none());
        assert!(
            matches!(&error, Error::BoardUnreachable { port: Some(p), .. } if p == "/dev/espx-no-such-port"),
            "{error}"
        );
    }

    #[test]
    fn the_baud_falls_back_to_the_environment_then_115200() {
        assert_eq!(baud_or_default(Some(9600)), 9600);
        assert_eq!(baud_or_default(None), DEFAULT_BAUD);
    }

    #[test]
    fn a_recording_replays_its_decoded_events_and_skips_the_bytes() {
        let recorded = read_recording(Path::new(RECORDING)).unwrap();
        assert!(recorded
            .iter()
            .any(|s| matches!(s.event, Event::Bytes { .. })));
        let session = replay(Path::new(RECORDING), true).unwrap();
        let events: Vec<Event> = session.events.iter().collect();
        session.finish().unwrap();
        assert!(!events.iter().any(|e| matches!(e, Event::Bytes { .. })));
        assert_eq!(events.first(), Some(&Event::Reset));
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::Line { text, .. } if text.contains("Hello world!"))));
    }

    #[test]
    fn a_faster_speed_divides_the_gaps() {
        let recorded = vec![
            Stamped {
                ts: 1000,
                event: Event::line("first"),
            },
            Stamped {
                ts: 1400,
                event: Event::line("second"),
            },
        ];
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let mut seen = 0;
        play_at(recorded.clone(), Speed::Times(4), &stop, |_| {
            seen += 1;
            true
        });
        let quick = started.elapsed();
        assert_eq!(seen, 2);
        assert!(quick >= Duration::from_millis(100), "{quick:?}");
        assert!(quick < Duration::from_millis(350), "{quick:?}");
        let started = Instant::now();
        play_at(recorded, Speed::Instant, &stop, |_| true);
        assert!(started.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn replay_honours_timestamps_and_stops_when_asked() {
        let dir = std::env::temp_dir().join(format!("espx-replay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("slow.jsonl");
        std::fs::write(
            &path,
            "{\"ts\":1000,\"event\":\"line\",\"text\":\"first\"}\n\
             {\"ts\":1150,\"event\":\"line\",\"text\":\"second\"}\n\
             {\"ts\":61150,\"event\":\"line\",\"text\":\"much later\"}\n",
        )
        .unwrap();
        let started = Instant::now();
        let session = replay(&path, false).unwrap();
        let first = session.events.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = session.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(first, Event::Line { text, .. } if text == "first"));
        assert!(matches!(second, Event::Line { text, .. } if text == "second"));
        assert!(started.elapsed() >= Duration::from_millis(150));
        assert!(session
            .events
            .recv_timeout(Duration::from_millis(300))
            .is_err());
        session.stop().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));

        let bad = dir.join("bad.jsonl");
        std::fs::write(&bad, "{\"ts\":1}\n").unwrap();
        assert!(matches!(
            replay(&bad, true),
            Err(Error::Recording { detail, .. }) if detail.starts_with("line 1")
        ));
        assert!(matches!(
            replay(&dir.join("missing.jsonl"), true),
            Err(Error::Recording { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
