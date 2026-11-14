use crate::backtrace::{self, Panicked, Symbols, Tracker};
use crate::boot::{self, BootReason, Rom};
use crate::defmt::{Delimiter, Frames, Piece};
use crate::event::Event;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Lines {
    buffer: Vec<u8>,
}

impl Lines {
    fn feed(&mut self, bytes: &[u8], mut on: impl FnMut(String)) {
        for &byte in bytes {
            if byte == b'\n' {
                on(self.take());
            } else {
                self.buffer.push(byte);
            }
        }
    }

    fn flush(&mut self, mut on: impl FnMut(String)) {
        if !self.buffer.is_empty() {
            on(self.take());
        }
    }

    fn take(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.buffer)
            .trim_end_matches('\r')
            .to_string();
        self.buffer.clear();
        text
    }
}

pub struct Decoder {
    delimiter: Option<Delimiter>,
    frames: Option<Frames>,
    lines: Lines,
    signals: Signals,
    symbols: Option<Symbols>,
    elf: Option<PathBuf>,
    root: Option<PathBuf>,
}

impl Decoder {
    pub fn new(
        elf: Option<&Path>,
        defmt: bool,
        root: Option<&Path>,
        out: &mut Vec<Event>,
    ) -> Decoder {
        let frames = match (defmt, elf) {
            (false, _) => None,
            (true, None) => {
                out.push(Event::Warning {
                    message: "this project logs with defmt but has no release binary to decode the frames with; run `espx build`, or pass --dir. Showing raw bytes.".to_string(),
                });
                None
            }
            (true, Some(elf)) => match Frames::load(elf) {
                Ok(frames) => Some(frames),
                Err(message) => {
                    out.push(Event::Warning {
                        message: format!("{message}. Showing raw bytes."),
                    });
                    None
                }
            },
        };
        let symbols = elf.and_then(|elf| match Symbols::load(elf) {
            Ok(symbols) => Some(symbols),
            Err(message) => {
                out.push(Event::Warning {
                    message: format!("{message}. Backtraces will not be resolved."),
                });
                None
            }
        });
        Decoder {
            delimiter: frames.is_some().then(Delimiter::default),
            frames,
            lines: Lines::default(),
            signals: Signals::default(),
            symbols,
            elf: elf.map(Path::to_path_buf),
            root: root.map(Path::to_path_buf),
        }
    }

    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<Event>) {
        let root = self.root.as_deref();
        let Some(delimiter) = self.delimiter.as_mut() else {
            self.lines.feed(bytes, |text| {
                push_line(&mut self.signals, (self.symbols.as_ref(), root), text, out);
            });
            return;
        };
        let frames = self.frames.as_ref();
        let lines = &mut self.lines;
        let signals = &mut self.signals;
        let symbols = (self.symbols.as_ref(), root);
        let mut mismatch = false;
        delimiter.feed(bytes, |piece| match piece {
            Piece::Raw(raw) => lines.feed(raw, |text| push_line(signals, symbols, text, out)),
            Piece::Frame(frame) => {
                if let Some(event) = frames.and_then(|f| f.decode(frame, root)) {
                    push_event(signals, symbols, event, out);
                } else {
                    mismatch = true;
                    lines.feed(frame, |text| push_line(signals, symbols, text, out));
                }
            }
        });
        if mismatch {
            let elf = self
                .elf
                .as_deref()
                .map_or_else(String::new, |p| format!(" {}", p.display()));
            out.push(Event::Warning {
                message: format!("a defmt frame did not decode against{elf}; the board may be running a different build. Showing raw bytes from here on."),
            });
            delimiter.flush(|piece| {
                let (Piece::Raw(raw) | Piece::Frame(raw)) = piece;
                lines.feed(raw, |text| push_line(signals, symbols, text, out));
            });
            self.delimiter = None;
            self.frames = None;
        }
    }

    pub fn tick(&mut self, out: &mut Vec<Event>) {
        let lines = &mut self.lines;
        let signals = &mut self.signals;
        let symbols = (self.symbols.as_ref(), self.root.as_deref());
        lines.flush(|text| push_line(signals, symbols, text, out));
        if let Some(panicked) = signals.panics.flush() {
            out.push(signals.crashed(symbols, &panicked));
        }
    }
}

#[derive(Default)]
struct Signals {
    panics: Tracker,
    rom: Rom,
    crashed: bool,
}

impl Signals {
    fn crashed(&mut self, symbols: Resolver, panicked: &Panicked) -> Event {
        self.crashed = true;
        crash_event(symbols, panicked)
    }

    fn boot(&mut self, text: &str) -> Option<Event> {
        if let Some(rom) = Rom::announced_by(text) {
            self.rom = rom;
        }
        let (mut reason, code) = boot::parse(text, self.rom)?;
        if std::mem::take(&mut self.crashed) && reason == BootReason::Software {
            reason = BootReason::Panic;
        }
        Some(Event::Boot {
            reason,
            code,
            raw: text.trim().to_string(),
        })
    }
}

type Resolver<'a> = (Option<&'a Symbols>, Option<&'a Path>);

fn push_line(signals: &mut Signals, symbols: Resolver, text: String, out: &mut Vec<Event>) {
    push_event(signals, symbols, Event::line(text), out);
}

fn push_event(signals: &mut Signals, symbols: Resolver, event: Event, out: &mut Vec<Event>) {
    let Event::Line { text, .. } = &event else {
        out.push(event);
        return;
    };
    if let Some(panicked) = signals.panics.feed(text) {
        out.push(signals.crashed(symbols, &panicked));
    }
    out.extend(signals.boot(text));
    out.push(event);
}

fn resolve((symbols, root): Resolver, addresses: &[u64]) -> Vec<crate::event::Frame> {
    addresses
        .iter()
        .flat_map(|&address| match symbols {
            Some(symbols) => symbols.resolve(address, root),
            None => vec![crate::event::Frame {
                address,
                function: None,
                file: None,
                line: None,
            }],
        })
        .collect()
}

fn crash_event(symbols: Resolver, panicked: &Panicked) -> Event {
    if let Some(exception) = backtrace::exception(&panicked.message) {
        let mut addresses: Vec<u64> = exception.pc.into_iter().collect();
        addresses.extend(
            panicked
                .addresses
                .iter()
                .filter(|&&address| Some(address) != exception.pc),
        );
        return Event::Exception {
            kind: exception.kind,
            address: exception.address,
            frames: resolve(symbols, &addresses),
        };
    }
    Event::Panic {
        message: panicked.message.clone(),
        frames: resolve(symbols, &panicked.addresses),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Line { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn plain_text_becomes_lines_and_partials_flush_on_idle() {
        let mut out = Vec::new();
        let mut decoder = Decoder::new(None, false, None, &mut out);
        assert!(out.is_empty());
        decoder.feed(b"boot\r\nhalf", &mut out);
        assert_eq!(texts(&out), ["boot"]);
        decoder.feed(b" line\n\xff\x00garbage\n", &mut out);
        assert_eq!(texts(&out), ["boot", "half line", "\u{fffd}\0garbage"]);
        decoder.feed(b"tail", &mut out);
        decoder.tick(&mut out);
        assert_eq!(texts(&out).last().map(String::as_str), Some("tail"));
        decoder.tick(&mut out);
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn defmt_without_a_binary_warns_once_and_passes_bytes_through() {
        let mut out = Vec::new();
        let mut decoder = Decoder::new(None, true, None, &mut out);
        assert!(matches!(&out[0], Event::Warning { message } if message.contains("espx build")));
        decoder.feed(b"I (23) boot: text\n", &mut out);
        assert_eq!(texts(&out), ["I (23) boot: text"]);
        let mut out = Vec::new();
        let _ = Decoder::new(Some(Path::new("/nonexistent")), true, None, &mut out);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out.iter().all(|e| matches!(e, Event::Warning { .. })));
    }

    #[test]
    fn a_panic_is_grouped_after_its_lines() {
        let mut out = Vec::new();
        let mut decoder = Decoder::new(None, false, None, &mut out);
        decoder.feed(
            b"====================== PANIC ======================\npanicked at src/bin/main.rs:42:5:\nboom\n\nBacktrace:\n\n0x42000a5c\n0x4200147a\n",
            &mut out,
        );
        assert!(!out.iter().any(|e| matches!(e, Event::Panic { .. })));
        decoder.tick(&mut out);
        let Some(Event::Panic { message, frames }) = out.last() else {
            panic!("no panic event: {out:?}");
        };
        assert_eq!(message, "panicked at src/bin/main.rs:42:5:\nboom");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].address, 0x4200_0a5c);
        assert_eq!(frames[0].function, None);
        assert_eq!(texts(&out).len(), 8);
    }

    #[test]
    fn an_exception_replaces_the_panic_and_the_next_software_boot_is_a_panic() {
        let mut out = Vec::new();
        let mut decoder = Decoder::new(None, false, None, &mut out);
        decoder.feed(
            b"====================== PANIC ======================\npanicked at esp-hal/src/exception_handler/mod.rs:115:5:\nException 'Load access fault' mepc=0x42000a5c, mtval=0x00000004\nTrapFrame\n\nBacktrace:\n\n0x4200147a\nESP-ROM:esp32c6-20220919\nrst:0xc (SW_CPU_HPSYS),boot:0x6c (SPI_FAST_FLASH_BOOT)\nrst:0xc (SW_CPU_HPSYS),boot:0x6c (SPI_FAST_FLASH_BOOT)\n",
            &mut out,
        );
        let Some(Event::Exception {
            kind,
            address,
            frames,
        }) = out.iter().find(|e| matches!(e, Event::Exception { .. }))
        else {
            panic!("no exception event: {out:?}");
        };
        assert_eq!(kind, "Load access fault");
        assert_eq!(*address, Some(4));
        let addresses: Vec<u64> = frames.iter().map(|f| f.address).collect();
        assert_eq!(addresses, [0x4200_0a5c, 0x4200_147a]);
        assert!(!out.iter().any(|e| matches!(e, Event::Panic { .. })));
        let boots: Vec<BootReason> = out
            .iter()
            .filter_map(|e| match e {
                Event::Boot { reason, .. } => Some(*reason),
                _ => None,
            })
            .collect();
        assert_eq!(boots, [BootReason::Panic, BootReason::Software]);
        let rom = out
            .iter()
            .position(|e| matches!(e, Event::Line { text, .. } if text.starts_with("rst:")))
            .unwrap();
        assert!(matches!(
            &out[rom - 1],
            Event::Boot {
                code: Some(0xc),
                ..
            }
        ));
    }
}

#[cfg(test)]
mod fixture_tests {
    use super::*;
    use crate::event::{unhex, Level, Stamped};

    const ELF: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/frames-c6.elf"
    );
    const RECORDING: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/recording-c6-panic.jsonl"
    );
    const ROOT: &str = "/private/tmp/esparc-m4/frames";

    fn recorded() -> Vec<Stamped> {
        crate::monitor::read_recording(Path::new(RECORDING)).unwrap()
    }

    fn decode_recording(elf: Option<&Path>, defmt: bool) -> Vec<Event> {
        let mut out = Vec::new();
        let mut decoder = Decoder::new(elf, defmt, Some(Path::new(ROOT)), &mut out);
        for stamped in recorded() {
            if let Event::Bytes { hex } = &stamped.event {
                decoder.feed(&unhex(hex).unwrap(), &mut out);
            }
        }
        decoder.tick(&mut out);
        out
    }

    #[test]
    fn the_raw_bytes_decode_to_the_recorded_events() {
        let decoded = decode_recording(Some(Path::new(ELF)), true);
        let boots: Vec<&Event> = decoded
            .iter()
            .filter(|e| matches!(e, Event::Boot { .. }))
            .collect();
        assert_eq!(
            boots,
            [&Event::Boot {
                reason: BootReason::Usb,
                code: Some(0x15),
                raw: "rst:0x15 (USB_UART_HPSYS),boot:0x6c (SPI_FAST_FLASH_BOOT)".to_string(),
            }]
        );
        let expected: Vec<Event> = recorded()
            .into_iter()
            .map(|s| s.event)
            .filter(|e| !matches!(e, Event::Bytes { .. } | Event::Reset))
            .collect();
        let decoded: Vec<Event> = decoded
            .into_iter()
            .filter(|e| !matches!(e, Event::Boot { .. }))
            .collect();
        assert_eq!(decoded, expected);
    }

    #[test]
    fn defmt_frames_carry_level_module_and_a_relative_location() {
        let decoded = decode_recording(Some(Path::new(ELF)), true);
        let hello = decoded
            .iter()
            .find(|e| matches!(e, Event::Line { text, .. } if text == "Hello world!"))
            .unwrap();
        let Event::Line {
            level,
            module,
            location,
            ..
        } = hello
        else {
            unreachable!()
        };
        assert_eq!(*level, Some(Level::Info));
        assert_eq!(module.as_deref(), Some("frames::__risc_v_rt__main"));
        assert_eq!(location.as_deref(), Some("src/bin/main.rs:40"));
        assert!(decoded
            .iter()
            .any(|e| matches!(e, Event::Line { text, .. } if text.starts_with("I (") && text.contains("boot"))));
        assert!(!decoded.iter().any(|e| matches!(e, Event::Warning { .. })));
    }

    #[test]
    fn the_panic_resolves_to_the_function_that_exploded() {
        let decoded = decode_recording(Some(Path::new(ELF)), true);
        let Some(Event::Panic { message, frames }) =
            decoded.iter().find(|e| matches!(e, Event::Panic { .. }))
        else {
            panic!("no panic event in {decoded:?}");
        };
        assert_eq!(message, "panicked at src/bin/main.rs:24:9");
        assert_eq!(frames[0].function.as_deref(), Some("frames::explode"));
        assert_eq!(frames[0].file.as_deref(), Some("src/bin/main.rs"));
        assert_eq!(frames[0].line, Some(24));
        assert_eq!(frames[1].function.as_deref(), Some("main"));
        assert_eq!(frames[1].line, Some(43));
        assert!(frames
            .iter()
            .all(|f| f.function.as_deref() != Some(".Lpcrel_hi39")));
        assert!(frames.len() >= 4);
    }

    #[test]
    fn without_the_binary_the_frames_stay_raw_and_the_panic_stays_unresolved() {
        let decoded = decode_recording(None, true);
        assert!(
            matches!(&decoded[0], Event::Warning { message } if message.contains("espx build"))
        );
        assert!(!decoded
            .iter()
            .any(|e| matches!(e, Event::Line { text, .. } if text == "Hello world!")));
        assert!(!decoded.iter().any(|e| matches!(e, Event::Panic { .. })));
        let plain = decode_recording(Some(Path::new(ELF)), false);
        assert!(!plain.iter().any(|e| matches!(e, Event::Warning { .. })));
        assert!(!plain
            .iter()
            .any(|e| matches!(e, Event::Line { level: Some(_), .. })));
    }
}

#[cfg(test)]
mod signal_fixture_tests {
    use super::*;
    use crate::event::unhex;

    const ROOT: &str = "/private/tmp/espx-b/sig";
    const S3_ROOT: &str = "/private/tmp/espx-s3/sig";

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    fn decode(recording: &str, elf: Option<&str>) -> Vec<Event> {
        decode_in(ROOT, recording, elf)
    }

    fn decode_in(root: &str, recording: &str, elf: Option<&str>) -> Vec<Event> {
        let elf = elf.map(fixture);
        let mut out = Vec::new();
        let mut decoder = Decoder::new(elf.as_deref(), false, Some(Path::new(root)), &mut out);
        for stamped in crate::monitor::read_recording(&fixture(recording)).unwrap() {
            if let Event::Bytes { hex } = &stamped.event {
                decoder.feed(&unhex(hex).unwrap(), &mut out);
            }
        }
        decoder.tick(&mut out);
        out
    }

    fn boots(events: &[Event]) -> Vec<(BootReason, Option<u32>)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Boot { reason, code, .. } => Some((*reason, *code)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_software_reset_follows_the_usb_reset() {
        let events = decode("recording-c6-swreset.jsonl", None);
        assert_eq!(
            boots(&events),
            [
                (BootReason::Usb, Some(0x15)),
                (BootReason::Software, Some(0x3))
            ]
        );
        let at = events
            .iter()
            .position(|e| {
                matches!(
                    e,
                    Event::Boot {
                        code: Some(0x3),
                        ..
                    }
                )
            })
            .unwrap();
        assert!(
            matches!(&events[at + 1], Event::Line { text, .. } if text == "rst:0x3 (LP_SW_HPSYS),boot:0x6e (SPI_FAST_FLASH_BOOT)")
        );
    }

    #[test]
    fn an_unfed_watchdog_resets_the_board() {
        let events = decode("recording-c6-watchdog.jsonl", None);
        assert_eq!(
            boots(&events),
            [
                (BootReason::Usb, Some(0x15)),
                (BootReason::Watchdog, Some(0x7))
            ]
        );
        assert!(!events
            .iter()
            .any(|e| matches!(e, Event::Panic { .. } | Event::Exception { .. })));
    }

    #[test]
    fn a_panic_then_a_software_reset_boots_as_a_panic() {
        let events = decode("recording-c6-panicreset.jsonl", Some("panicreset-c6.elf"));
        assert_eq!(
            boots(&events),
            [
                (BootReason::Usb, Some(0x15)),
                (BootReason::Panic, Some(0x3))
            ]
        );
        let Some(Event::Panic { message, frames }) =
            events.iter().find(|e| matches!(e, Event::Panic { .. }))
        else {
            panic!("no panic in {events:?}");
        };
        assert_eq!(
            message,
            "panicked at src/bin/main.rs:27:9:\nplanted panic at depth 3"
        );
        assert_eq!(frames[0].function.as_deref(), Some("sig::explode"));
        assert_eq!(frames[0].file.as_deref(), Some("src/bin/main.rs"));
        assert_eq!(frames[0].line, Some(27));
        assert_eq!(frames[1].function.as_deref(), Some("main"));
        let panic = events
            .iter()
            .position(|e| matches!(e, Event::Panic { .. }))
            .unwrap();
        let reboot = events
            .iter()
            .position(|e| {
                matches!(
                    e,
                    Event::Boot {
                        reason: BootReason::Panic,
                        ..
                    }
                )
            })
            .unwrap();
        assert!(panic < reboot);
    }

    #[test]
    fn a_load_from_an_invalid_address_is_an_exception_at_the_load() {
        let events = decode("recording-c6-exception.jsonl", Some("exception-c6.elf"));
        assert!(!events.iter().any(|e| matches!(e, Event::Panic { .. })));
        let Some(Event::Exception {
            kind,
            address,
            frames,
        }) = events.iter().find(|e| matches!(e, Event::Exception { .. }))
        else {
            panic!("no exception in {events:?}");
        };
        assert_eq!(kind, "Load access fault");
        assert_eq!(*address, Some(4));
        assert_eq!(frames[0].address, 0x4201_015c);
        let load = frames
            .iter()
            .find(|f| f.function.as_deref() == Some("sig::load"))
            .unwrap();
        assert_eq!(load.address, 0x4201_015c);
        assert_eq!(load.file.as_deref(), Some("src/bin/main.rs"));
        assert_eq!(load.line, Some(34));
        assert!(frames
            .iter()
            .any(|f| f.function.as_deref() == Some("main") && f.line == Some(72)));

        let raw = decode("recording-c6-exception.jsonl", None);
        let Some(Event::Exception { frames, .. }) =
            raw.iter().find(|e| matches!(e, Event::Exception { .. }))
        else {
            panic!("no unresolved exception in {raw:?}");
        };
        assert_eq!(frames[0].address, 0x4201_015c);
        assert_eq!(frames[0].function, None);
    }

    #[test]
    fn an_s3_load_from_an_invalid_address_is_load_prohibited_at_the_load() {
        let events = decode_in(
            S3_ROOT,
            "recording-s3-exception.jsonl",
            Some("exception-s3.elf"),
        );
        assert_eq!(boots(&events), [(BootReason::Usb, Some(0x15))]);
        assert!(!events.iter().any(|e| matches!(e, Event::Panic { .. })));
        let Some(Event::Exception {
            kind,
            address,
            frames,
        }) = events.iter().find(|e| matches!(e, Event::Exception { .. }))
        else {
            panic!("no exception in {events:?}");
        };
        assert_eq!(kind, "LoadProhibited");
        assert_eq!(*address, Some(4));
        assert_eq!(frames[0].address, 0x4201_5bb4);
        let load = frames
            .iter()
            .find(|f| f.function.as_deref() == Some("sig::load"))
            .unwrap();
        assert_eq!(load.address, 0x4201_5bb4);
        assert_eq!(load.file.as_deref(), Some("src/bin/main.rs"));
        assert_eq!(load.line, Some(27));

        let raw = decode_in(S3_ROOT, "recording-s3-exception.jsonl", None);
        let Some(Event::Exception { frames, .. }) =
            raw.iter().find(|e| matches!(e, Event::Exception { .. }))
        else {
            panic!("no unresolved exception in {raw:?}");
        };
        assert_eq!(frames[0].address, 0x4201_5bb4);
        assert_eq!(frames[0].function, None);
    }

    #[test]
    fn an_s3_panic_resolves_to_the_planted_line() {
        let events = decode_in(S3_ROOT, "recording-s3-panic.jsonl", Some("panic-s3.elf"));
        assert_eq!(boots(&events), [(BootReason::Usb, Some(0x15))]);
        let Some(Event::Panic { message, frames }) =
            events.iter().find(|e| matches!(e, Event::Panic { .. }))
        else {
            panic!("no panic in {events:?}");
        };
        assert_eq!(
            message,
            "panicked at src/bin/main.rs:20:9:\nplanted panic at depth 3"
        );
        let explode = frames
            .iter()
            .find(|f| f.function.as_deref() == Some("sig::explode"))
            .unwrap();
        assert_eq!(explode.file.as_deref(), Some("src/bin/main.rs"));
        assert_eq!(explode.line, Some(20));
        assert!(frames
            .iter()
            .any(|f| f.function.as_deref() == Some("main") && f.line == Some(30)));
    }

    #[test]
    fn a_bridged_s3_reset_through_its_en_line_boots_as_power_on() {
        let events = decode_in(S3_ROOT, "recording-s3-poweron.jsonl", None);
        assert_eq!(boots(&events), [(BootReason::PowerOn, Some(0x1))]);
    }

    #[test]
    fn a_bridged_s3_keeps_its_port_through_deep_sleep_and_reports_the_wake() {
        let events = decode_in(S3_ROOT, "recording-s3-deepsleep.jsonl", None);
        let seen = boots(&events);
        assert_eq!(seen.first(), Some(&(BootReason::PowerOn, Some(0x1))));
        assert!(seen.len() >= 2, "no wake in {seen:?}");
        assert!(seen[1..]
            .iter()
            .all(|boot| *boot == (BootReason::DeepSleep, Some(0x5))));
        assert!(!events
            .iter()
            .any(|e| matches!(e, Event::Detached { .. } | Event::Reconnected { .. })));
    }

    #[test]
    fn the_s3_recordings_decode_back_to_what_was_recorded() {
        for (recording, elf) in [
            ("recording-s3-exception.jsonl", "exception-s3.elf"),
            ("recording-s3-panic.jsonl", "panic-s3.elf"),
        ] {
            let recorded: Vec<Event> = crate::monitor::read_recording(&fixture(recording))
                .unwrap()
                .into_iter()
                .map(|stamped| stamped.event)
                .filter(|event| !matches!(event, Event::Bytes { .. }))
                .collect();
            let decoded = decode_in(S3_ROOT, recording, Some(elf));
            for event in decoded.iter().filter(|e| {
                matches!(
                    e,
                    Event::Exception { .. } | Event::Panic { .. } | Event::Boot { .. }
                )
            }) {
                assert!(
                    recorded.contains(event),
                    "{recording}: {event:?} was not recorded"
                );
            }
        }
    }
}
