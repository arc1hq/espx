use super::*;
use crate::espflash::{FlashOutput, Usb};
use crate::event::{unhex, Stamped};
use regex_lite::Regex;
use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;

const RECORDING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/recording-c6-hello.jsonl"
);
const C6: &str = "58:8C:81:53:AD:2C";
const PATH: &str = "/dev/cu.usbmodem2101";
const WAIT: Duration = Duration::from_secs(10);

fn boot_bytes() -> Vec<Vec<u8>> {
    monitor::read_recording(Path::new(RECORDING))
        .unwrap()
        .into_iter()
        .filter_map(|Stamped { event, .. }| match event {
            Event::Bytes { hex } => unhex(&hex),
            _ => None,
        })
        .collect()
}

fn c6_port(path: &str) -> Port {
    let mut usb = Usb::ids(0x303A, 0x1001);
    usb.serial_number = Some(C6.to_string());
    Port {
        path: path.to_string(),
        usb: Some(usb),
        description: "Espressif USB JTAG/serial debug unit".to_string(),
        board_id: None,
        warning: None,
    }
}

#[derive(Default)]
struct Board {
    present: Option<String>,
    generation: u64,
    bauds: Vec<u32>,
    written: Vec<u8>,
    opens: usize,
}

#[derive(Default)]
struct Probes {
    log: Vec<&'static str>,
    open: bool,
    reading: bool,
    opens: usize,
    reads: u32,
    read_delay: Duration,
    flash_delay: Duration,
}

impl Probes {
    fn touch(&mut self, what: &'static str) {
        if self.open || self.reading {
            self.log.push("overlap");
        }
        self.log.push(what);
    }
}

struct Fake {
    board: Arc<Mutex<Board>>,
    boot: Vec<Vec<u8>>,
    resets: Arc<AtomicUsize>,
    gone_after_flash: Duration,
    flash_fails: bool,
    probes: Arc<Mutex<Probes>>,
}

struct FakeProbe {
    probes: Arc<Mutex<Probes>>,
}

impl Probe for FakeProbe {
    fn read(&mut self, spans: &[Span]) -> Result<Vec<Vec<u8>>, Error> {
        let delay = {
            let mut probes = self.probes.lock().unwrap();
            if probes.reading {
                probes.log.push("overlap");
            }
            probes.reading = true;
            probes.log.push("read");
            probes.read_delay
        };
        std::thread::sleep(delay);
        let mut probes = self.probes.lock().unwrap();
        probes.reading = false;
        probes.log.push("read done");
        probes.reads += 1;
        let count = probes.reads;
        Ok(spans
            .iter()
            .map(|span| {
                let mut bytes = vec![0; usize::try_from(span.length).unwrap()];
                bytes[..4].copy_from_slice(&count.to_le_bytes());
                bytes
            })
            .collect())
    }

    fn close(&mut self) {
        let mut probes = self.probes.lock().unwrap();
        probes.open = false;
        probes.log.push("close");
    }
}

impl Fake {
    fn new() -> Arc<Fake> {
        Arc::new(Fake {
            board: Arc::new(Mutex::new(Board {
                present: Some(PATH.to_string()),
                ..Board::default()
            })),
            boot: boot_bytes(),
            resets: Arc::new(AtomicUsize::new(0)),
            gone_after_flash: Duration::from_millis(300),
            flash_fails: false,
            probes: Arc::new(Mutex::new(Probes::default())),
        })
    }

    fn probes(&self) -> MutexGuard<'_, Probes> {
        self.probes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn unplug(&self) {
        let mut board = self.lock();
        board.present = None;
        board.generation += 1;
    }

    fn plug(&self, path: &str) {
        self.lock().present = Some(path.to_string());
    }

    fn replug_after(self: &Arc<Self>, gone: Duration, path: &str) {
        self.unplug();
        let fake = Arc::clone(self);
        let path = path.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(gone);
            fake.plug(&path);
        });
    }
}

struct FakeLink {
    board: Arc<Mutex<Board>>,
    generation: u64,
    pending: VecDeque<Vec<u8>>,
    boot: Vec<Vec<u8>>,
    resets: Arc<AtomicUsize>,
    probes: Arc<Mutex<Probes>>,
}

impl FakeLink {
    fn alive(&self) -> bool {
        self.board
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .generation
            == self.generation
    }
}

impl Link for FakeLink {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.alive() {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        if let Some(chunk) = self.pending.pop_front() {
            buf[..chunk.len()].copy_from_slice(&chunk);
            return Ok(chunk.len());
        }
        std::thread::sleep(Duration::from_millis(5));
        Err(io::Error::from(io::ErrorKind::TimedOut))
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        if !self.alive() {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        self.board
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .written
            .extend_from_slice(data);
        Ok(())
    }

    fn reset(&mut self) -> io::Result<()> {
        self.probes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .touch("reset");
        self.resets.fetch_add(1, Ordering::SeqCst);
        self.pending = self.boot.iter().cloned().collect();
        Ok(())
    }

    fn clear(&mut self) {
        self.pending.clear();
    }
}

impl Backend for Fake {
    fn ports(&self) -> Result<Vec<Port>, Error> {
        Ok(self
            .lock()
            .present
            .iter()
            .map(|path| c6_port(path))
            .collect())
    }

    fn open(&self, path: &str, baud: u32) -> Result<Box<dyn Link>, Error> {
        let mut board = self.lock();
        if board.present.as_deref() != Some(path) {
            return Err(Error::BoardUnreachable {
                port: Some(path.to_string()),
                detail: "not connected".to_string(),
            });
        }
        board.bauds.push(baud);
        board.opens += 1;
        Ok(Box::new(FakeLink {
            board: Arc::clone(&self.board),
            generation: board.generation,
            pending: self.boot.iter().cloned().collect(),
            boot: self.boot.clone(),
            resets: Arc::clone(&self.resets),
            probes: Arc::clone(&self.probes),
        }))
    }

    fn probe(&self, port: &Port, board: &BoardId, chip: &str) -> Result<Box<dyn Probe>, Error> {
        assert_eq!(
            (port.path.as_str(), board.as_str(), chip),
            (PATH, C6, "esp32c6")
        );
        let mut probes = self.probes();
        probes.touch("open");
        probes.open = true;
        probes.opens += 1;
        Ok(Box::new(FakeProbe {
            probes: Arc::clone(&self.probes),
        }))
    }

    fn flash(
        &self,
        path: &str,
        _project: &Project,
        _options: &FlashOptions,
        line: &mut dyn FnMut(String),
    ) -> Result<(), Error> {
        assert!(
            self.lock().opens > 0 || self.lock().present.is_some(),
            "flashing a missing board"
        );
        let delay = {
            let mut probes = self.probes();
            probes.touch("flash");
            probes.flash_delay
        };
        std::thread::sleep(delay);
        line("App/part. size:    41,232/4,128,768 bytes, 1.00%".to_string());
        line(format!("{COMMAND} FlashDeflBegin {{ size: a110, blocks: 02, block_size: 4000, offset: 10000, supports_encryption: false }}"));
        for sequence in 0..2 {
            line(format!("{COMMAND} FlashDeflData {{ data: [78, da, ec], pad_to: 00, pad_byte: ff, sequence: {sequence:02x} }}"));
        }
        if self.flash_fails {
            return Err(Error::CommandFailed(
                "cargo espflash flash failed".to_string(),
            ));
        }
        line(format!(
            "{COMMAND} FlashMd5 {{ offset: 10000, size: a110 }}"
        ));
        line("[INFO ] Flashing has completed!".to_string());
        let mut board = self.lock();
        board.present = None;
        board.generation += 1;
        drop(board);
        let board = Arc::clone(&self.board);
        let path = path.to_string();
        let gone = self.gone_after_flash;
        std::thread::spawn(move || {
            std::thread::sleep(gone);
            board.lock().unwrap_or_else(PoisonError::into_inner).present = Some(path);
        });
        Ok(())
    }
}

const COMMAND: &str = "[2026-11-13T10:00:01Z DEBUG] Writing command:";

fn hub(fake: &Arc<Fake>, limits: Limits) -> Arc<Hub> {
    Arc::new(Hub::with_backend(
        Arc::clone(fake) as Arc<dyn Backend>,
        limits,
    ))
}

fn project() -> Project {
    Project {
        dir: std::env::temp_dir(),
        name: "hello".to_string(),
        channel: None,
        target: None,
        chip: None,
        defmt: false,
    }
}

fn options(baud: Option<u32>) -> MonitorOptions {
    MonitorOptions {
        baud,
        reset: true,
        ..MonitorOptions::default()
    }
}

fn until(
    hub: &Hub,
    session: SessionId,
    cursor: &mut Cursor,
    done: impl Fn(&[Event]) -> bool,
) -> Vec<Event> {
    let started = Instant::now();
    let mut seen = Vec::new();
    while !done(&seen) {
        assert!(started.elapsed() < WAIT, "gave up waiting; saw {seen:?}");
        let batch = hub
            .read(
                session,
                *cursor,
                64,
                Duration::from_millis(200),
                &Filter::default(),
            )
            .unwrap();
        assert_eq!(batch.dropped, 0);
        *cursor = batch.next;
        seen.extend(batch.events.into_iter().map(|item| item.event));
    }
    seen
}

fn hellos(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, Event::Line { text, .. } if text.contains("Hello world!")))
        .count()
}

fn position(events: &[Event], wanted: impl Fn(&Event) -> bool) -> usize {
    events
        .iter()
        .position(wanted)
        .unwrap_or_else(|| panic!("not found in {events:?}"))
}

#[test]
fn several_readers_see_the_same_sequence_with_their_own_cursors() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    assert_eq!(
        hub.attach(&BoardId::from(PATH), options(None)).unwrap(),
        session
    );

    let readers: Vec<_> = (0..3)
        .map(|_| {
            let hub = Arc::clone(&hub);
            std::thread::spawn(move || {
                let mut cursor = Cursor::START;
                let mut seqs = Vec::new();
                let started = Instant::now();
                let said_hello = |seqs: &Vec<(u64, Event)>| {
                    seqs.iter()
                        .any(|(_, e)| hellos(std::slice::from_ref(e)) == 1)
                };
                while !said_hello(&seqs) && started.elapsed() < WAIT {
                    let batch = hub
                        .read(
                            session,
                            cursor,
                            7,
                            Duration::from_millis(200),
                            &Filter::default(),
                        )
                        .unwrap();
                    cursor = batch.next;
                    seqs.extend(batch.events.into_iter().map(|item| (item.seq, item.event)));
                }
                seqs
            })
        })
        .collect();
    let results: Vec<_> = readers.into_iter().map(|r| r.join().unwrap()).collect();
    let common = results.iter().map(Vec::len).min().unwrap();
    assert!(common >= 34, "{common}");
    assert_eq!(results[0][..common], results[1][..common]);
    assert_eq!(results[1][..common], results[2][..common]);
    assert_eq!(results[0][0], (0, Event::Reset));
    assert!(results[0].windows(2).all(|w| w[1].0 == w[0].0 + 1));
    assert!(
        hellos(
            &results[0]
                .iter()
                .map(|(_, e)| e.clone())
                .collect::<Vec<_>>()
        ) > 0
    );

    let state = hub.boards();
    assert_eq!(state.len(), 1);
    assert_eq!(state[0].id.as_str(), C6);
    assert_eq!(state[0].session, Some(session));
    assert!(state[0].connected);
    assert_eq!(fake.resets.load(Ordering::SeqCst), 1);

    hub.detach(session);
    assert!(matches!(
        hub.read(
            session,
            Cursor::START,
            1,
            Duration::ZERO,
            &Filter::default()
        ),
        Err(Error::SessionClosed(_))
    ));
    assert_eq!(hub.boards()[0].session, None);
    let again = hub.attach(&board, options(None)).unwrap();
    assert_ne!(again, session);
}

#[test]
fn the_board_resetting_itself_is_a_detach_and_a_reconnect() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(Some(460_800))).unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);

    fake.replug_after(Duration::from_millis(200), "/dev/cu.usbmodem2102");
    let seen = until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    let detached = position(
        &seen,
        |e| matches!(e, Event::Detached { path } if path == PATH),
    );
    let back = position(
        &seen,
        |e| matches!(e, Event::Reconnected { path } if path == "/dev/cu.usbmodem2102"),
    );
    assert!(detached < back);
    assert_eq!(fake.lock().bauds, [460_800, 460_800]);
    assert_eq!(hub.boards()[0].port.path, "/dev/cu.usbmodem2102");

    let since_boot = hub
        .read(
            session,
            Cursor::START,
            1000,
            Duration::ZERO,
            &Filter {
                since_boot: true,
                ..Filter::default()
            },
        )
        .unwrap();
    assert!(matches!(
        since_boot.events[0].event,
        Event::Reconnected { .. }
    ));

    hub.write(&board, b"ping\n").unwrap();
    assert_eq!(fake.lock().written, b"ping\n");
}

#[test]
fn a_flash_in_the_middle_pauses_flashes_and_reconnects() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    let mut first = Cursor::START;
    until(&hub, session, &mut first, |seen| hellos(seen) >= 1);
    let mut second = first;

    let mut lines = Vec::new();
    let mut written = Vec::new();
    hub.flash(
        &board,
        &project(),
        FlashOptions::default(),
        &mut |output| match output {
            FlashOutput::Line(line) => lines.push(line.to_string()),
            FlashOutput::Written(segment) => written.push((segment.done, segment.total)),
        },
    )
    .unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(!lines.iter().any(|line| line.contains("DEBUG")));
    assert_eq!(written, [(0, 2), (1, 2), (2, 2)]);

    let seen = until(&hub, session, &mut first, |seen| hellos(seen) >= 1);
    let at = |percent, offset| Event::Flashing { percent, offset };
    let flashing = position(&seen, |e| *e == at(0, None));
    let half = position(&seen, |e| *e == at(50, Some(0x10000)));
    let done = position(&seen, |e| *e == at(100, Some(0x10000)));
    let ends = position(&seen, |e| *e == at(100, None));
    assert_eq!(
        seen.iter()
            .filter(|e| matches!(e, Event::Flashing { .. }))
            .count(),
        5
    );
    assert!(done < ends);
    let flashed = position(
        &seen,
        |e| matches!(e, Event::Flashed { bytes, .. } if *bytes == 41_232),
    );
    let back = position(&seen, |e| matches!(e, Event::Reconnected { .. }));
    let reset = back + position(&seen[back..], |e| *e == Event::Reset);
    let hello = reset + position(&seen[reset..], |e| hellos(std::slice::from_ref(e)) == 1);
    assert!(flashing < half && half < done && done < flashed && flashed < back);
    assert!(back < reset && reset < hello);
    assert!(!seen.iter().any(|e| matches!(e, Event::Detached { .. })));
    assert_eq!(fake.resets.load(Ordering::SeqCst), 2);

    let other = until(&hub, session, &mut second, |seen| hellos(seen) >= 1);
    assert_eq!(other, seen[..other.len()]);

    assert_eq!(hub.boards()[0].lease, None);
    hub.lease(&board, "agent").unwrap();
    assert!(matches!(
        hub.flash(&board, &project(), FlashOptions::default(), &mut |_| {}),
        Err(Error::BoardLeased { holder, .. }) if holder == "agent"
    ));
    assert!(matches!(
        hub.reset(&board, None),
        Err(Error::BoardLeased { .. })
    ));
    hub.reset(&board, Some("agent")).unwrap();
    assert_eq!(hub.boards()[0].lease.as_deref(), Some("agent"));
    hub.flash(
        &board,
        &project(),
        FlashOptions {
            holder: Some("agent".to_string()),
            ..FlashOptions::default()
        },
        &mut |_| {},
    )
    .unwrap();
    assert!(hub.release(&board, "someone").is_err());
    hub.release(&board, "agent").unwrap();
    hub.reset(&board, None).unwrap();
    assert_eq!(hub.boards()[0].lease, None);
}

#[test]
fn borrowing_the_port_pauses_the_session_and_brings_it_back_at_boot() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    let path = hub
        .borrow(&board, Some("agent"), |port| Ok(port.path.clone()))
        .unwrap();
    assert_eq!(path, PATH);
    let seen = until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    assert!(seen.contains(&Event::Reset));
    assert_eq!(hub.boards()[0].lease, None);
    hub.lease(&board, "other").unwrap();
    assert!(matches!(
        hub.borrow(&board, Some("agent"), |_| Ok(())),
        Err(Error::BoardLeased { .. })
    ));
    let failed: Result<(), Error> = hub.borrow(&board, Some("other"), |_| {
        Err(Error::CommandFailed("x".into()))
    });
    assert!(matches!(failed, Err(Error::CommandFailed(_))));
}

#[test]
fn shared_attachments_keep_one_session_until_the_last_one_drops() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let run = hub.share(&board, options(None)).unwrap();
    assert!(!run.joined());
    let monitor = hub.share(&BoardId::from(PATH), options(None)).unwrap();
    assert!(monitor.joined());
    assert_eq!(monitor.session(), run.session());
    assert_eq!(fake.lock().opens, 1);

    let session = run.session();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    let boot = hub.last_boot(&board).unwrap();
    assert!(matches!(boot.event, Event::Boot { .. }));

    drop(run);
    assert_eq!(hub.boards()[0].session, Some(session));
    hub.write(&board, b"ping\n").unwrap();
    assert_eq!(fake.lock().written, b"ping\n");

    drop(monitor);
    assert_eq!(hub.boards()[0].session, None);
    assert!(matches!(
        hub.read(
            session,
            Cursor::START,
            1,
            Duration::ZERO,
            &Filter::default()
        ),
        Err(Error::SessionClosed(_))
    ));
    assert_eq!(hub.last_boot(&board).unwrap().seq, boot.seq);
    let again = hub.share(&board, options(None)).unwrap();
    assert!(!again.joined());
    assert_ne!(again.session(), session);
}

fn firmware(name: &str) -> Decoding {
    Decoding {
        elf: Some(PathBuf::from(format!(
            "{}/../../tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))),
        defmt: false,
        root: Some(std::env::temp_dir()),
    }
}

#[test]
fn a_joined_session_without_firmware_takes_the_one_offered_and_keeps_it() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let monitor = hub.share(&board, options(None)).unwrap();
    assert_eq!(monitor.decoding(), &Decoding::default());
    let mut cursor = monitor.start();
    until(&hub, monitor.session(), &mut cursor, |seen| {
        hellos(seen) >= 1
    });

    let panics = firmware("panicreset-c6.elf");
    let agent = hub
        .share(
            &board,
            MonitorOptions {
                decoding: panics.clone(),
                ..options(None)
            },
        )
        .unwrap();
    assert!(agent.joined());
    assert_eq!(agent.session(), monitor.session());
    assert_eq!(agent.start(), hub.end(monitor.session()).unwrap());
    assert_eq!(agent.decoding(), &panics);

    let other = hub
        .share(
            &board,
            MonitorOptions {
                decoding: firmware("frames-c6.elf"),
                ..options(None)
            },
        )
        .unwrap();
    assert_eq!(other.decoding(), &panics);
    let plain = hub.share(&board, options(None)).unwrap();
    assert_eq!(plain.decoding(), &panics);
    assert_eq!(fake.lock().opens, 1);
}

#[test]
fn the_holder_is_whoever_leased_the_board() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    assert_eq!(hub.holder(&board), None);
    hub.lease(&board, "agent").unwrap();
    assert_eq!(hub.holder(&board).as_deref(), Some("agent"));
    hub.release(&board, "agent").unwrap();
    assert_eq!(hub.holder(&board), None);
}

#[test]
fn a_flash_without_a_monitor_and_a_board_that_never_returns() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    hub.flash(&board, &project(), FlashOptions::default(), &mut |_| {})
        .unwrap();
    assert!(matches!(
        hub.write(&board, b"x"),
        Err(Error::NotAttached(_))
    ));
    assert!(matches!(
        hub.attach(&BoardId::from("someone-else"), options(None)),
        Err(Error::BoardNotAttached(_))
    ));

    let failing = Arc::new(Fake {
        flash_fails: true,
        ..Arc::try_unwrap(Fake::new()).ok().unwrap()
    });
    let hub = self::hub(&failing, LIMITS);
    let session = hub.attach(&board, options(None)).unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    let error = hub
        .flash(&board, &project(), FlashOptions::default(), &mut |_| {})
        .unwrap_err();
    assert!(matches!(error, Error::CommandFailed(_)));
    let seen = until(&hub, session, &mut cursor, |seen| {
        seen.iter().any(|e| matches!(e, Event::Reconnected { .. })) && hellos(seen) >= 1
    });
    assert!(!seen.iter().any(|e| matches!(e, Event::Flashed { .. })));
}

#[test]
fn a_missing_board_keeps_its_session_and_refuses_writes_and_resets() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    fake.unplug();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| {
        seen.iter().any(|e| matches!(e, Event::Detached { .. }))
    });
    assert!(matches!(
        hub.write(&board, b"x"),
        Err(Error::BoardUnreachable { .. })
    ));
    assert!(matches!(
        hub.reset(&board, None),
        Err(Error::BoardUnreachable { .. })
    ));
    let state = hub.boards();
    assert_eq!(state.len(), 1);
    assert!(!state[0].connected);
}

#[test]
fn a_slow_reader_on_a_full_ring_is_told_what_it_missed() {
    let fake = Fake::new();
    let hub = hub(
        &fake,
        Limits {
            events: 8,
            bytes: 1 << 20,
        },
    );
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    let started = Instant::now();
    loop {
        let batch = hub
            .read(session, Cursor::END, 0, Duration::ZERO, &Filter::default())
            .unwrap();
        if batch.next.0 > 30 {
            break;
        }
        assert!(started.elapsed() < WAIT);
        std::thread::sleep(Duration::from_millis(10));
    }
    let batch = hub
        .read(
            session,
            Cursor::START,
            100,
            Duration::ZERO,
            &Filter::default(),
        )
        .unwrap();
    assert!(batch.dropped > 20, "{}", batch.dropped);
    assert!(batch.events.len() <= 8);
    assert_eq!(batch.events[0].seq, batch.dropped);

    let handle = Arc::new(Handle::local(Arc::clone(&hub)));
    let streamed = stream(&handle, session, Cursor::START);
    let first = streamed.events.recv_timeout(WAIT).unwrap();
    assert!(
        matches!(&first, Event::Warning { message } if message.contains("dropped")),
        "{first:?}"
    );
    streamed.stop().unwrap();
}

#[test]
fn a_recorded_session_is_byte_exact() {
    let dir = std::env::temp_dir().join(format!("espx-hub-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("nested").join("boot.jsonl");
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub
        .attach(
            &board,
            MonitorOptions {
                record: Some(path.clone()),
                ..options(None)
            },
        )
        .unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    hub.detach(session);
    let recorded = monitor::read_recording(&path).unwrap();
    let bytes: Vec<u8> = recorded
        .iter()
        .filter_map(|s| match &s.event {
            Event::Bytes { hex } => unhex(hex),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(bytes, boot_bytes().concat());
    assert!(recorded.iter().any(|s| s.event == Event::Reset));
    assert!(crate::recording::next_path(&board)
        .starts_with(crate::paths::sessions().join("58_8C_81_53_AD_2C")));
    let _ = std::fs::remove_dir_all(&dir);
}

fn recorded_bytes(path: &std::path::Path) -> Vec<u8> {
    monitor::read_recording(path)
        .unwrap()
        .iter()
        .filter_map(|s| match &s.event {
            Event::Bytes { hex } => unhex(hex),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn recording_starts_and_stops_on_an_open_session() {
    let dir = std::env::temp_dir().join(format!("espx-hub-record-on-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("later.jsonl");
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);

    hub.record(&board, Some(&path)).unwrap();
    hub.reset(&board, None).unwrap();
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    hub.record(&board, None).unwrap();
    let once = recorded_bytes(&path);
    assert_eq!(once, boot_bytes().concat());

    hub.reset(&board, None).unwrap();
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    assert_eq!(recorded_bytes(&path), once, "a stopped recording grew");
    hub.detach(session);
    assert!(matches!(
        hub.record(&board, Some(&path)),
        Err(Error::NotAttached(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_recording_from_the_last_boot_starts_with_what_the_ring_already_holds() {
    let dir = std::env::temp_dir().join(format!("espx-hub-record-boot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("boot.jsonl");
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    assert_eq!(hub.recording(&board), None);

    hub.record_since(&board, Some(&path), Since::Boot).unwrap();
    assert_eq!(hub.recording(&board).as_deref(), Some(path.as_path()));
    let recorded = monitor::read_recording(&path).unwrap();
    assert_eq!(recorded.first().map(|s| &s.event), Some(&Event::Reset));
    assert!(recorded
        .iter()
        .any(|s| matches!(&s.event, Event::Line { text, .. } if text.contains("Hello world!"))));
    assert!(recorded.windows(2).all(|pair| pair[0].ts <= pair[1].ts));

    hub.record(&board, None).unwrap();
    assert_eq!(hub.recording(&board), None);
    hub.record(&board, Some(&dir.join("again.jsonl"))).unwrap();
    hub.detach(session);
    assert_eq!(hub.recording(&board), None);
    let _ = std::fs::remove_dir_all(&dir);
}

fn socket(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("espx-{}-{name}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn no_hub() -> Arc<Hub> {
    panic!("expected to reach the served hub")
}

fn handle_until(
    handle: &Handle,
    session: SessionId,
    cursor: &mut Cursor,
    done: impl Fn(&[Event]) -> bool,
) -> Vec<Event> {
    let started = Instant::now();
    let mut seen = Vec::new();
    while !done(&seen) {
        assert!(started.elapsed() < WAIT, "gave up waiting; saw {seen:?}");
        let batch = handle
            .read(
                session,
                *cursor,
                64,
                Duration::from_millis(200),
                &Filter::default(),
            )
            .unwrap();
        *cursor = batch.next;
        seen.extend(batch.events.into_iter().map(|item| item.event));
    }
    seen
}

fn cargo_project(name: &str) -> (PathBuf, Project) {
    let dir = std::env::temp_dir().join(format!("espx-remote-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"hello\"\n").unwrap();
    let project = Project::open(&dir).unwrap();
    (dir, project)
}

fn eventually(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < WAIT, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn another_process_reads_writes_and_resets_through_the_served_hub() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("serve");
    let server = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(server.path(), path);

    let remote = Handle::connect_at(&path, "espx monitor", no_hub);
    assert!(remote.is_remote());
    assert_eq!(remote.server(), Some("espx desktop"));
    let board = BoardId::from(C6);
    let attached = remote.attach(&board, options(None)).unwrap();
    assert!(!attached.joined);
    assert_eq!(attached.start, Cursor::START);
    let mut cursor = attached.start;
    let seen = handle_until(&remote, attached.session, &mut cursor, |seen| {
        hellos(seen) >= 1
    });
    assert_eq!(seen[0], Event::Reset);

    let since_boot = remote
        .read(
            attached.session,
            Cursor::START,
            10,
            Duration::ZERO,
            &Filter {
                pattern: Some(Regex::new("Hello world!").unwrap()),
                ..Filter::default()
            },
        )
        .unwrap();
    let lines: Vec<&Event> = since_boot
        .events
        .iter()
        .map(|item| &item.event)
        .filter(|event| matches!(event, Event::Line { .. }))
        .collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(hellos(&[lines[0].clone()]), 1);

    remote.write(&board, b"ping\n").unwrap();
    assert_eq!(fake.lock().written, b"ping\n");

    let resets = fake.resets.load(Ordering::SeqCst);
    remote.reset(&board, None).unwrap();
    assert_eq!(fake.resets.load(Ordering::SeqCst), resets + 1);
    let after = handle_until(&remote, attached.session, &mut cursor, |seen| {
        hellos(seen) >= 1
    });
    assert!(after.contains(&Event::Reset));
    assert!(remote.last_boot(&board).is_some());
    assert_eq!(
        remote.end(attached.session).unwrap(),
        hub.end(attached.session).unwrap()
    );

    let boards = remote.boards().unwrap();
    assert_eq!(boards.len(), 1);
    assert_eq!(boards[0].session, Some(attached.session));

    let other = Handle::connect_at(&path, "espx mcp (codex)", no_hub);
    let panics = firmware("panicreset-c6.elf");
    let joined = other
        .attach(
            &BoardId::from(PATH),
            MonitorOptions {
                decoding: panics.clone(),
                ..options(None)
            },
        )
        .unwrap();
    assert!(joined.joined);
    assert_eq!(joined.session, attached.session);
    assert_eq!(joined.start, hub.end(attached.session).unwrap());
    assert_eq!(joined.decoding, panics);

    drop(remote);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(hub.boards()[0].session, Some(attached.session));
    drop(other);
    eventually("the last remote attachment to detach", || {
        hub.boards().iter().all(|state| state.session.is_none())
    });

    let missing = Handle::connect_at(&path, "espx monitor", no_hub);
    assert!(matches!(
        missing.write(&BoardId::from("nope"), b"x"),
        Err(Error::BoardNotAttached(board)) if board == "nope"
    ));
    assert!(matches!(
        missing.read(
            SessionId(99),
            Cursor::START,
            1,
            Duration::ZERO,
            &Filter::default()
        ),
        Err(Error::SessionClosed(99))
    ));
}

#[test]
fn a_client_records_a_session_through_the_served_hub() {
    let dir = std::env::temp_dir().join(format!("espx-remote-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let recording = dir.join("remote.jsonl");
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("record");
    let _server = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    let remote = Handle::connect_at(&path, "espx monitor", no_hub);
    let board = BoardId::from(C6);
    let attached = remote.attach(&board, options(None)).unwrap();
    let mut cursor = attached.start;
    handle_until(&remote, attached.session, &mut cursor, |seen| {
        hellos(seen) >= 1
    });
    remote.record(&board, Some(&recording)).unwrap();
    remote.reset(&board, None).unwrap();
    handle_until(&remote, attached.session, &mut cursor, |seen| {
        hellos(seen) >= 1
    });
    remote.record(&board, None).unwrap();
    assert_eq!(recorded_bytes(&recording), boot_bytes().concat());
    remote.detach(attached.session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_lease_held_through_the_socket_blocks_other_processes() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("lease");
    let _server = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    let board = BoardId::from(C6);
    let agent = Handle::connect_at(&path, "espx mcp", no_hub);
    agent.lease(&board, "espx mcp (claude-code)").unwrap();
    assert_eq!(
        hub.holder(&board).as_deref(),
        Some("espx mcp (claude-code)")
    );

    let cli = Handle::connect_at(&path, "espx flash", no_hub);
    assert_eq!(
        cli.holder(&board).as_deref(),
        Some("espx mcp (claude-code)")
    );
    let refused = cli.reset(&board, None).unwrap_err();
    assert_eq!(refused.code(), crate::error::ErrorCode::BoardLeased);
    assert!(
        refused.to_string().contains("espx mcp (claude-code)"),
        "{refused}"
    );
    let (dir, project) = cargo_project("lease");
    let refused = cli
        .flash(&board, &project, FlashOptions::default(), &mut |_| {})
        .unwrap_err();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(refused.code(), crate::error::ErrorCode::BoardLeased);
    assert_eq!(
        serde_json::to_value(&refused).unwrap()["code"],
        "board_leased"
    );
    assert!(hub.reset(&board, None).is_err());

    drop(agent);
    eventually("the lease to go with its connection", || {
        hub.holder(&board).is_none()
    });
    cli.reset(&board, None).unwrap();
}

#[test]
fn a_remote_flash_streams_its_progress_and_the_reader_follows() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("flash");
    let _server = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    let (dir, project) = cargo_project("flash");

    let remote = Arc::new(Handle::connect_at(&path, "espx flash", no_hub));
    let board = BoardId::from(C6);
    let mut lines = Vec::new();
    let mut written = Vec::new();
    let session = crate::watch::flash_and_open(
        &remote,
        &board,
        &project,
        &FlashOptions::default(),
        &mut |output| match output {
            FlashOutput::Line(line) => lines.push(line.to_string()),
            FlashOutput::Written(segment) => written.push(segment),
        },
        &mut || {},
        &mut None,
    )
    .unwrap();
    assert!(written
        .last()
        .is_some_and(crate::espflash::Written::finished));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Flashing has completed")),
        "{lines:?}"
    );
    let mut seen = Vec::new();
    let started = Instant::now();
    let flashed = |e: &Event| matches!(e, Event::Flashed { bytes: 41_232, .. });
    while !seen.iter().any(flashed)
        || seen
            .last()
            .is_some_and(|e| hellos(std::slice::from_ref(e)) == 0)
    {
        assert!(started.elapsed() < WAIT, "saw {seen:?}");
        if let Ok(event) = session.events.recv_timeout(Duration::from_millis(200)) {
            seen.push(event);
        }
    }
    let begun = position(&seen, |e| {
        *e == Event::Flashing {
            percent: 0,
            offset: None,
        }
    });
    let half = position(&seen, |e| {
        *e == Event::Flashing {
            percent: 50,
            offset: Some(0x10000),
        }
    });
    assert!(begun < half && half < position(&seen, flashed));
    assert!(begun < position(&seen, flashed));
    assert!(
        position(&seen, flashed)
            < position(&seen, |e| *e
                == Event::Reconnected {
                    path: PATH.to_string()
                })
    );
    assert!(hub.holder(&board).is_none());
    session.stop().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_borrowed_board_is_paused_for_the_client_and_resumed() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("borrow");
    let _server = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    let board = BoardId::from(C6);
    let session = hub.attach(&board, options(None)).unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| hellos(seen) >= 1);
    let opens = fake.lock().opens;

    let remote = Handle::connect_at(&path, "espx erase", no_hub);
    let answer = remote
        .borrow(&board, None, |port| {
            assert_eq!(port.path, PATH);
            assert_eq!(hub.holder(&board).as_deref(), Some("espx erase"));
            Ok(7)
        })
        .unwrap();
    assert_eq!(answer, 7);
    assert!(hub.holder(&board).is_none());
    assert_eq!(fake.lock().opens, opens + 1);
    let failed = remote.borrow(&board, None, |_| -> Result<(), Error> {
        Err(Error::CommandFailed(
            "espflash erase-flash failed".to_string(),
        ))
    });
    assert!(matches!(failed, Err(Error::CommandFailed(_))));
    assert!(hub.holder(&board).is_none());
}

#[test]
fn a_client_learns_when_the_serving_process_goes_away() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("gone");
    let server = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    let remote = Arc::new(Handle::connect_at(&path, "espx monitor", no_hub));
    let board = BoardId::from(C6);
    let attached = remote.attach(&board, options(None)).unwrap();
    let mut cursor = attached.start;
    handle_until(&remote, attached.session, &mut cursor, |seen| {
        hellos(seen) >= 1
    });
    let reader = {
        let remote = Arc::clone(&remote);
        std::thread::spawn(move || {
            remote.read(
                attached.session,
                cursor,
                10,
                Duration::from_secs(30),
                &Filter::default(),
            )
        })
    };
    std::thread::sleep(Duration::from_millis(200));
    let started = Instant::now();
    drop(server);
    let result = reader.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    let Err(error) = result else {
        panic!("a read on a dead hub returned {result:?}");
    };
    assert_eq!(error.code(), crate::error::ErrorCode::HubUnreachable);
    assert!(
        error.to_string().contains(&path.display().to_string()),
        "{error}"
    );
    assert!(!path.exists());
    assert!(!Handle::connect_at(&path, "espx monitor", || Arc::clone(&hub)).is_remote());
}

#[test]
fn a_stale_socket_is_replaced_and_a_live_one_is_left_alone() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("stale");
    drop(super::socket::bind(&path).unwrap());
    assert!(path.exists());
    let local = Handle::connect_at(&path, "espx monitor", || Arc::clone(&hub));
    assert!(!local.is_remote());
    assert!(local.hub().is_some());

    let server = local.serve_at(&path, "espx monitor").unwrap();
    assert!(matches!(
        serve(Arc::clone(&hub), &path, "espx desktop"),
        Err(Error::HubServed(_))
    ));
    let remote = Handle::connect_at(&path, "espx devices", no_hub);
    assert_eq!(remote.server(), Some("espx monitor"));
    assert!(matches!(
        remote.serve_at(&path, "espx devices"),
        Err(Error::HubServed(_))
    ));
    assert_eq!(remote.boards().unwrap().len(), 1);
    drop(server);
    let again = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    drop(again);
}

#[test]
fn nobody_serving_means_a_hub_of_its_own() {
    let path = socket("nobody");
    let fake = Fake::new();
    let handle = Handle::connect_at(&path, "espx monitor", || hub(&fake, LIMITS));
    assert!(!handle.is_remote());
    assert_eq!(handle.server(), None);
    let board = BoardId::from(C6);
    let attached = handle.attach(&board, options(None)).unwrap();
    let mut cursor = attached.start;
    handle_until(&handle, attached.session, &mut cursor, |seen| {
        hellos(seen) >= 1
    });
    let local = Arc::clone(handle.hub().unwrap());
    handle.detach(attached.session);
    assert!(local.boards().iter().all(|state| state.session.is_none()));
}

#[test]
fn a_flash_to_a_board_that_is_gone_asks_for_a_cable() {
    let fake = Fake::new();
    let handle = Handle::local(hub(&fake, LIMITS));
    let (dir, project) = cargo_project("gone");
    let mut needs = None;
    let mut retried = false;
    let result = crate::watch::flash_retrying(
        &handle,
        &BoardId::from("AA:BB:CC:DD:EE:FF"),
        &project,
        &FlashOptions::default(),
        &mut |_| {},
        &mut || retried = true,
        &mut needs,
    );
    assert!(matches!(result, Err(Error::BoardNotAttached(_))));
    assert!(!retried);
    assert_eq!(
        needs.map(|needs| needs.action),
        Some(crate::recover::HumanAction::Replug)
    );
    std::fs::remove_dir_all(dir).ok();
}

const COUNTER: Span = Span {
    address: 0x4080_0fc0,
    length: 4,
};

fn counter(read: &[Vec<u8>]) -> u32 {
    u32::from_le_bytes(read[0][..4].try_into().unwrap())
}

#[test]
fn a_probe_keeps_one_session_and_closes_it_when_idle() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let gpio = Span {
        address: 0x6009_0000,
        length: 0x15d0,
    };
    let first = hub
        .probe(&board, "esp32c6", &[COUNTER, gpio], None)
        .unwrap();
    assert_eq!((first.len(), first[1].len()), (2, 0x15d0));
    let second = hub.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    assert!(counter(&second) > counter(&first));
    assert!(hub.probing(&board));
    assert_eq!(fake.probes().opens, 1);
    assert!(matches!(
        hub.probe(
            &board,
            "esp32c6",
            &[Span {
                address: 0x10,
                length: 4
            }],
            None
        ),
        Err(Error::MemoryRange { .. })
    ));
    assert!(matches!(
        hub.probe(
            &board,
            "esp32c6",
            &[Span {
                address: 0x4080_0fc1,
                length: 4
            }],
            None
        ),
        Err(Error::MemoryRange { .. })
    ));
    assert!(matches!(
        hub.probe(&board, "esp32", &[COUNTER], None),
        Err(Error::ProbeUnsupported { .. })
    ));
    eventually("the idle session to close", || !hub.probing(&board));
    assert_eq!(
        fake.probes().log,
        ["open", "read", "read done", "read", "read done", "close"]
    );
}

#[test]
fn a_flash_waits_for_the_probe_in_flight_and_closes_its_session_first() {
    let fake = Fake::new();
    fake.probes().read_delay = Duration::from_millis(400);
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let reader = {
        let hub = Arc::clone(&hub);
        let board = board.clone();
        std::thread::spawn(move || hub.probe(&board, "esp32c6", &[COUNTER], Some("espx desktop")))
    };
    eventually("the read to start", || fake.probes().reading);
    hub.flash(&board, &project(), FlashOptions::default(), &mut |_| {})
        .unwrap();
    assert!(reader.join().unwrap().is_ok());
    let log = fake.probes().log.clone();
    assert_eq!(log[..5], ["open", "read", "read done", "close", "flash"]);
    assert!(!log.contains(&"overlap"), "{log:?}");
    assert!(!hub.probing(&board));
    hub.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    assert_eq!(fake.probes().opens, 2);
}

#[test]
fn a_probe_during_a_flash_waits_then_names_who_flashes() {
    let fake = Fake::new();
    fake.probes().flash_delay = Duration::from_secs(3);
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let flasher = {
        let hub = Arc::clone(&hub);
        let board = board.clone();
        std::thread::spawn(move || {
            let options = FlashOptions {
                holder: Some("espx flash".to_string()),
                ..FlashOptions::default()
            };
            hub.flash(&board, &project(), options, &mut |_| {})
        })
    };
    eventually("the flash to start", || {
        fake.probes().log.contains(&"flash")
    });
    let started = Instant::now();
    let refused = hub.probe(&board, "esp32c6", &[COUNTER], Some("espx desktop"));
    assert!(
        matches!(&refused, Err(Error::BoardLeased { holder, .. }) if holder == "espx flash"),
        "{refused:?}"
    );
    assert!(started.elapsed() >= PROBE_WAIT);
    flasher.join().unwrap().unwrap();
    hub.probe(&board, "esp32c6", &[COUNTER], Some("espx desktop"))
        .unwrap();
    assert!(!fake.probes().log.contains(&"overlap"));
}

#[test]
fn a_lease_holder_may_probe_and_everyone_else_waits() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    hub.probe(&board, "esp32c6", &[COUNTER], Some("espx desktop"))
        .unwrap();
    hub.lease(&board, "espx mcp (claude-code)").unwrap();
    assert!(!hub.probing(&board));
    hub.probe(
        &board,
        "esp32c6",
        &[COUNTER],
        Some("espx mcp (claude-code)"),
    )
    .unwrap();
    assert!(matches!(
        hub.probe(&board, "esp32c6", &[COUNTER], Some("espx desktop")),
        Err(Error::BoardLeased { holder, .. }) if holder == "espx mcp (claude-code)"
    ));
    hub.release(&board, "espx mcp (claude-code)").unwrap();
    hub.probe(&board, "esp32c6", &[COUNTER], Some("espx desktop"))
        .unwrap();
}

#[test]
fn two_probes_take_turns() {
    let fake = Fake::new();
    fake.probes().read_delay = Duration::from_millis(20);
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let threads: Vec<_> = ["espx desktop", "espx memory peek"]
        .into_iter()
        .map(|holder| {
            let hub = Arc::clone(&hub);
            let board = board.clone();
            std::thread::spawn(move || {
                for _ in 0..5 {
                    hub.probe(&board, "esp32c6", &[COUNTER], Some(holder))
                        .unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let probes = fake.probes();
    assert_eq!((probes.reads, probes.opens), (10, 1));
    assert!(!probes.log.contains(&"overlap"));
}

#[test]
fn a_hung_probe_fails_the_flash_instead_of_overlapping_it() {
    let fake = Fake::new();
    fake.probes().read_delay = EXCLUSIVE_WAIT + Duration::from_secs(1);
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    let reader = {
        let hub = Arc::clone(&hub);
        let board = board.clone();
        std::thread::spawn(move || hub.probe(&board, "esp32c6", &[COUNTER], Some("espx desktop")))
    };
    eventually("the read to start", || fake.probes().reading);
    let started = Instant::now();
    let refused = hub.flash(&board, &project(), FlashOptions::default(), &mut |_| {});
    assert!(
        matches!(&refused, Err(Error::BoardLeased { holder, .. }) if holder == "espx desktop"),
        "{refused:?}"
    );
    assert!(started.elapsed() < EXCLUSIVE_WAIT + Duration::from_secs(2));
    assert!(hub.holder(&board).is_none());
    reader.join().unwrap().unwrap();
    assert!(!fake.probes().log.contains(&"flash"));
}

#[test]
fn an_attach_that_resets_closes_the_probe_session_first() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let board = BoardId::from(C6);
    hub.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    let quiet = hub
        .attach(
            &board,
            MonitorOptions {
                reset: false,
                ..MonitorOptions::default()
            },
        )
        .unwrap();
    assert!(hub.probing(&board));
    hub.detach(quiet);
    hub.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    let session = hub.attach(&board, options(None)).unwrap();
    let mut cursor = Cursor::START;
    until(&hub, session, &mut cursor, |seen| {
        seen.iter().any(|event| matches!(event, Event::Reset))
    });
    hub.reset(&board, None).unwrap();
    let log = fake.probes().log.clone();
    assert!(!log.contains(&"overlap"), "{log:?}");
    assert!(log.contains(&"close"), "{log:?}");
    assert_eq!(log.iter().filter(|what| **what == "reset").count(), 2);
}

#[test]
fn a_probe_session_in_another_process_holds_off_its_flashes() {
    let fake = Fake::new();
    let locks = std::env::temp_dir().join(format!("espx-probe-locks-{}", std::process::id()));
    let ours =
        Hub::with_backend(Arc::clone(&fake) as Arc<dyn Backend>, LIMITS).probe_locks(locks.clone());
    let theirs =
        Hub::with_backend(Arc::clone(&fake) as Arc<dyn Backend>, LIMITS).probe_locks(locks.clone());
    let board = BoardId::from(C6);
    ours.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    assert!(matches!(
        theirs.probe(&board, "esp32c6", &[COUNTER], None),
        Err(Error::BoardLeased { holder, .. }) if holder == "another espx process"
    ));
    let reading = AtomicBool::new(true);
    let refused = std::thread::scope(|scope| {
        scope.spawn(|| {
            while reading.load(Ordering::Relaxed) {
                let _ = ours.probe(&board, "esp32c6", &[COUNTER], None);
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        let refused = theirs.flash(&board, &project(), FlashOptions::default(), &mut |_| {});
        reading.store(false, Ordering::Relaxed);
        refused
    });
    assert!(
        matches!(&refused, Err(Error::BoardLeased { holder, .. }) if holder == "another espx process"),
        "{refused:?}"
    );
    drop(ours);
    theirs
        .flash(&board, &project(), FlashOptions::default(), &mut |_| {})
        .unwrap();
    let _ = std::fs::remove_dir_all(&locks);
}

#[test]
fn every_exclusive_turn_waits_for_the_other_process_to_let_go() {
    let fake = Fake::new();
    let locks = std::env::temp_dir().join(format!("espx-probe-turns-{}", std::process::id()));
    let ours =
        Hub::with_backend(Arc::clone(&fake) as Arc<dyn Backend>, LIMITS).probe_locks(locks.clone());
    let theirs =
        Hub::with_backend(Arc::clone(&fake) as Arc<dyn Backend>, LIMITS).probe_locks(locks.clone());
    let board = BoardId::from(C6);
    theirs.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    let reading = AtomicBool::new(true);
    let results: Vec<Result<(), Error>> = std::thread::scope(|scope| {
        let (theirs, board, reading) = (&theirs, &board, &reading);
        scope.spawn(move || {
            while reading.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(250));
                let _ = theirs.probe(board, "esp32c6", &[COUNTER], None);
            }
        });
        let turns: Vec<_> = (0..2)
            .map(|delay| {
                let ours = &ours;
                scope.spawn(move || {
                    std::thread::sleep(Duration::from_millis(200 * delay));
                    ours.gate.exclusive(board, "espx desktop").map(drop)
                })
            })
            .collect();
        let results = turns.into_iter().map(|turn| turn.join().unwrap()).collect();
        reading.store(false, Ordering::SeqCst);
        results
    });
    for result in &results {
        assert!(
            matches!(result, Err(Error::BoardLeased { holder, .. }) if holder == "another espx process"),
            "{results:?}"
        );
    }
    drop(theirs);
    assert!(ours.gate.exclusive(&board, "espx desktop").is_ok());
    let _ = std::fs::remove_dir_all(&locks);
}

#[test]
fn a_probe_names_the_holder_still_using_the_board() {
    let gate = probing::Gate::new(None);
    let board = BoardId::from(C6);
    let flash = gate.exclusive(&board, "espx flash").unwrap();
    let agent = gate.exclusive(&board, "espx mcp (claude-code)").unwrap();
    drop(flash);
    let refused = gate.probe(&board, "espx desktop", || None).map(drop);
    assert!(
        matches!(&refused, Err(Error::BoardLeased { holder, .. }) if holder == "espx mcp (claude-code)"),
        "{refused:?}"
    );
    drop(agent);
    assert!(gate.probe(&board, "espx desktop", || None).is_ok());
}

#[test]
fn a_client_reads_memory_through_the_served_hub() {
    let fake = Fake::new();
    let hub = hub(&fake, LIMITS);
    let path = socket("probe");
    let _server = serve(Arc::clone(&hub), &path, "espx desktop").unwrap();
    let board = BoardId::from(C6);
    let remote = Handle::connect_at(&path, "espx memory peek", no_hub);
    let first = remote.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    let second = remote.probe(&board, "esp32c6", &[COUNTER], None).unwrap();
    assert_eq!(first[0].len(), 4);
    assert!(counter(&second) > counter(&first));
    let refused = remote.probe(
        &board,
        "esp32c6",
        &[Span {
            address: 0,
            length: 4,
        }],
        None,
    );
    assert!(
        matches!(&refused, Err(Error::Remote(report)) if report.code == crate::error::ErrorCode::MemoryRange),
        "{refused:?}"
    );
    hub.lease(&board, "espx flash").unwrap();
    let leased = remote.probe(&board, "esp32c6", &[COUNTER], None);
    assert!(
        matches!(&leased, Err(Error::Remote(report)) if report.code == crate::error::ErrorCode::BoardLeased),
        "{leased:?}"
    );
    assert_eq!(fake.probes().opens, 1);
}
