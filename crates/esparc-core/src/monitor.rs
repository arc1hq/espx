use crate::decode::Decoder;
use crate::error::Error;
use crate::event::{Event, Stamped};
use serialport::SerialPort;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEFAULT_BAUD: u32 = 115_200;
const READ_TIMEOUT: Duration = Duration::from_millis(100);
const OPEN_ATTEMPTS: u32 = 20;
const RETRY: Duration = Duration::from_millis(100);
const RESET_HOLD: Duration = Duration::from_millis(100);

pub struct Options<'a> {
    pub port: &'a str,
    pub baud: Option<u32>,
    pub elf: Option<&'a Path>,
    pub defmt: bool,
    pub root: Option<&'a Path>,
    pub record: Option<&'a Path>,
    pub reset: bool,
}

pub struct Session {
    pub events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), Error>>>,
}

impl Session {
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

pub fn open(options: &Options) -> Result<Session, Error> {
    let baud = baud_or_default(options.baud);
    let port = open_port(options.port, baud)?;
    let recorder = options.record.map(Recorder::create).transpose()?;
    let mut out = Vec::new();
    let decoder = Decoder::new(options.elf, options.defmt, options.root, &mut out);
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let reader = Reader {
        path: options.port.to_string(),
        baud,
        reset: options.reset,
        decoder,
        recorder,
        tx,
        stop: Arc::clone(&stop),
    };
    let thread = thread::spawn(move || reader.run(port, out));
    Ok(Session {
        events: rx,
        stop,
        thread: Some(thread),
    })
}

fn open_port(path: &str, baud: u32) -> Result<Box<dyn SerialPort>, Error> {
    let mut last = None;
    for _ in 0..OPEN_ATTEMPTS {
        match try_open(path, baud) {
            Ok(port) => return Ok(port),
            Err(e) if e.kind() == serialport::ErrorKind::NoDevice => {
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

fn try_open(path: &str, baud: u32) -> serialport::Result<Box<dyn SerialPort>> {
    serialport::new(path, baud).timeout(READ_TIMEOUT).open()
}

fn reset_board(port: &mut dyn SerialPort) -> serialport::Result<()> {
    let _ = port.clear(serialport::ClearBuffer::Input);
    port.write_data_terminal_ready(false)?;
    thread::sleep(RESET_HOLD);
    port.write_request_to_send(true)?;
    port.write_data_terminal_ready(false)?;
    port.write_request_to_send(true)?;
    thread::sleep(RESET_HOLD);
    port.write_request_to_send(false)
}

struct Reader {
    path: String,
    baud: u32,
    reset: bool,
    decoder: Decoder,
    recorder: Option<Recorder>,
    tx: Sender<Event>,
    stop: Arc<AtomicBool>,
}

impl Reader {
    fn run(mut self, mut port: Box<dyn SerialPort>, mut out: Vec<Event>) -> Result<(), Error> {
        if self.reset {
            reset_board(port.as_mut()).map_err(|e| Error::BoardUnreachable {
                port: Some(self.path.clone()),
                detail: e.description,
            })?;
            out.push(Event::Reset);
        }
        if !self.drain(&mut out)? {
            return Ok(());
        }
        let mut buf = [0u8; 4096];
        while !self.stop.load(Ordering::SeqCst) {
            match port.read(&mut buf) {
                Ok(0) => self.decoder.tick(&mut out),
                Ok(n) => {
                    if let Some(recorder) = self.recorder.as_mut() {
                        recorder.write(&Event::bytes(&buf[..n]))?;
                    }
                    self.decoder.feed(&buf[..n], &mut out);
                }
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                    self.decoder.tick(&mut out);
                }
                Err(_) => {
                    drop(port);
                    self.decoder.tick(&mut out);
                    if !self.drain(&mut out)? {
                        return Ok(());
                    }
                    let Some(reopened) = self.reopen() else {
                        return Ok(());
                    };
                    port = reopened;
                    out.push(Event::Reset);
                }
            }
            if !self.drain(&mut out)? {
                return Ok(());
            }
        }
        self.decoder.tick(&mut out);
        self.drain(&mut out)?;
        Ok(())
    }

    fn reopen(&self) -> Option<Box<dyn SerialPort>> {
        while !self.stop.load(Ordering::SeqCst) {
            if let Ok(port) = try_open(&self.path, self.baud) {
                return Some(port);
            }
            thread::sleep(RETRY);
        }
        None
    }

    fn drain(&mut self, out: &mut Vec<Event>) -> Result<bool, Error> {
        for event in out.drain(..) {
            if let Some(recorder) = self.recorder.as_mut() {
                recorder.write(&event)?;
            }
            if self.tx.send(event).is_err() {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

struct Recorder {
    path: PathBuf,
    file: BufWriter<File>,
}

impl Recorder {
    fn create(path: &Path) -> Result<Recorder, Error> {
        let file = File::create(path).map_err(|source| Error::WriteFailed {
            path: path.display().to_string(),
            source,
        })?;
        Ok(Recorder {
            path: path.to_path_buf(),
            file: BufWriter::new(file),
        })
    }

    fn write(&mut self, event: &Event) -> Result<(), Error> {
        let text = serde_json::to_string(&event.stamped())
            .map_err(|e| Error::CommandFailed(e.to_string()))?;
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
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let flag = Arc::clone(&stop);
    let thread = thread::spawn(move || {
        let mut previous: Option<u64> = None;
        let started = Instant::now();
        let mut offset = Duration::ZERO;
        for Stamped { ts, event } in recorded {
            if matches!(event, Event::Bytes { .. }) {
                continue;
            }
            if !fast {
                if let Some(previous) = previous {
                    offset += Duration::from_millis(ts.saturating_sub(previous));
                    loop {
                        let left = offset.saturating_sub(started.elapsed());
                        if left.is_zero() {
                            break;
                        }
                        if flag.load(Ordering::SeqCst) {
                            return Ok(());
                        }
                        thread::sleep(left.min(Duration::from_millis(50)));
                    }
                }
            }
            previous = Some(ts);
            if flag.load(Ordering::SeqCst) || tx.send(event).is_err() {
                return Ok(());
            }
        }
        Ok(())
    });
    Ok(Session {
        events: rx,
        stop,
        thread: Some(thread),
    })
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
        let error = open(&Options {
            port: "/dev/esparc-no-such-port",
            baud: None,
            elf: None,
            defmt: false,
            root: None,
            record: None,
            reset: true,
        })
        .err()
        .unwrap();
        assert!(
            matches!(&error, Error::BoardUnreachable { port: Some(p), .. } if p == "/dev/esparc-no-such-port"),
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
    fn replay_honours_timestamps_and_stops_when_asked() {
        let dir = std::env::temp_dir().join(format!("esparc-replay-{}", std::process::id()));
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
