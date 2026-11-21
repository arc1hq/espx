use crate::chips::{self, Chip};
use crate::error::Error;
use crate::espflash::Port;
use crate::exec::{self, Piped};
use crate::gpio;
use crate::memory;
use crate::tools::{self, Tool};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::ChildStdin;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const OPEN_DEADLINE: Duration = Duration::from_millis(1200);
pub const READ_DEADLINE: Duration = Duration::from_millis(1000);
pub const CLOSE_DEADLINE: Duration = Duration::from_millis(300);
pub const MAX_READ: u64 = 16 * 1024;
const NATIVE_USB: u16 = 0x303a;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "MemorySpan")]
pub struct Span {
    pub address: u64,
    pub length: u64,
}

pub trait Probe: Send {
    fn read(&mut self, spans: &[Span]) -> Result<Vec<Vec<u8>>, Error>;
    fn close(&mut self);
}

pub fn check(chip_id: &str, spans: &[Span]) -> Result<(), Error> {
    let chip = chip(chip_id)?;
    let registers = gpio::map(chip.id)
        .map(gpio::GpioMap::spans)
        .unwrap_or_default();
    let total: u64 = spans.iter().map(|span| span.length).sum();
    if total > MAX_READ {
        return Err(Error::MemoryRange {
            chip: chip.name.to_string(),
            address: spans.first().map_or(0, |span| span.address),
            length: total,
        });
    }
    for span in spans {
        let inside = |(start, words): (u64, u64)| {
            span.address >= start
                && span
                    .address
                    .checked_add(span.length)
                    .is_some_and(|end| end <= start + 4 * words)
        };
        let readable = span.length > 0
            && span.address % 4 == 0
            && span.length % 4 == 0
            && (memory::readable(chip.id, span.address, span.length)
                || registers.iter().copied().any(inside));
        if !readable {
            return Err(Error::MemoryRange {
                chip: chip.name.to_string(),
                address: span.address,
                length: span.length,
            });
        }
    }
    Ok(())
}

pub fn chip(id: &str) -> Result<&'static Chip, Error> {
    let chip = chips::find(id).ok_or_else(|| Error::UnknownChip(id.to_string()))?;
    if chip.usb_jtag {
        Ok(chip)
    } else {
        Err(Error::ProbeUnsupported {
            chip: chip.name.to_string(),
        })
    }
}

pub fn selector(port: &Port) -> Option<String> {
    let usb = port.usb.as_ref().filter(|usb| usb.vid == NATIVE_USB)?;
    Some(match &usb.serial_number {
        Some(serial) => format!("{:04x}:{:04x}:{serial}", usb.vid, usb.pid),
        None => format!("{:04x}:{:04x}", usb.vid, usb.pid),
    })
}

pub fn read_frame(reader: &mut impl BufRead) -> Option<Value> {
    loop {
        let mut length = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let line = line.trim();
            if line.is_empty() {
                break;
            }
            if let Some((key, value)) = line.split_once(':') {
                if key.trim().eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse::<usize>().ok();
                }
            }
        }
        let Some(length) = length else {
            continue;
        };
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        if let Ok(value) = serde_json::from_slice(&body) {
            return Some(value);
        }
    }
}

fn frame(message: &Value) -> Vec<u8> {
    let body = message.to_string();
    let mut bytes = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

pub fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let text = text.trim().trim_end_matches('=').as_bytes();
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    for &c in text {
        buffer = buffer << 6 | u32::from(value(c)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from(buffer >> bits & 0xff).ok()?);
        }
    }
    Some(bytes)
}

pub fn message(response: &Value) -> String {
    let error = &response["body"]["error"];
    error["variables"]["response_message"]
        .as_str()
        .or_else(|| error["format"].as_str())
        .or_else(|| response["message"].as_str())
        .unwrap_or("probe-rs gave no reason")
        .to_string()
}

fn causes(text: &str) -> Vec<String> {
    text.lines()
        .map(crate::backtrace::without_ansi)
        .filter(|line| !line.contains("ERROR") && !line.contains("WARN"))
        .map(|line| {
            let line = line.trim().trim_matches('"').trim();
            let line = line.strip_prefix("Error:").unwrap_or(line).trim();
            let line = line
                .split_once(": ")
                .filter(|(number, _)| number.chars().all(|c| c.is_ascii_digit()))
                .map_or(line, |(_, rest)| rest);
            line.trim().trim_end_matches('.').to_string()
        })
        .filter(|line| !line.is_empty() && line != "Caused by:")
        .collect()
}

pub fn error(text: &str, board: &str, chip: &str) -> Error {
    let lower = text.to_ascii_lowercase();
    if lower.contains("exclusive access") {
        return Error::ProbeBusy {
            board: board.to_string(),
        };
    }
    if lower.contains("list of known targets") || lower.contains("not found in the database") {
        return Error::ProbeUnsupported {
            chip: chip.to_string(),
        };
    }
    if lower.contains("no connected probes") || lower.contains("could not be opened") {
        return Error::ProbeNotFound {
            board: board.to_string(),
        };
    }
    let causes = causes(text);
    let detail = match (causes.first(), causes.last()) {
        (Some(first), Some(last)) if first != last => format!("{first} ({last})"),
        (Some(first), _) => first.clone(),
        _ => "it gave no reason".to_string(),
    };
    Error::ProbeFailed { detail }
}

pub struct Session {
    piped: Piped,
    stdin: Option<ChildStdin>,
    frames: Receiver<Value>,
    seq: u64,
    board: String,
    chip: String,
}

impl Session {
    pub fn open(port: &Port, board: &str, chip_id: &str) -> Result<Session, Error> {
        let chip = chip(chip_id)?;
        let selector = selector(port).ok_or_else(|| Error::ProbeNotFound {
            board: board.to_string(),
        })?;
        tools::ensure(&[Tool::ProbeRs])?;
        let mut piped = exec::spawn_guarded(Tool::ProbeRs.path(), &["dap-server"])?;
        let stdin = piped.take_stdin();
        let stdout = piped.take_stdout();
        let (tx, frames) = mpsc::channel();
        if let Some(stdout) = stdout {
            std::thread::Builder::new()
                .name("espx probe-rs reader".to_string())
                .spawn(move || {
                    let mut reader = BufReader::new(stdout);
                    while let Some(value) = read_frame(&mut reader) {
                        if tx.send(value).is_err() {
                            return;
                        }
                    }
                })
                .map_err(Error::Io)?;
        }
        let mut session = Session {
            piped,
            stdin,
            frames,
            seq: 0,
            board: board.to_string(),
            chip: chip.id.to_string(),
        };
        let until = Instant::now() + OPEN_DEADLINE;
        session.request(
            "initialize",
            &json!({
                "adapterID": "probe-rs",
                "clientID": "espx",
                "linesStartAt1": true,
                "columnsStartAt1": true,
                "pathFormat": "path",
                "supportsMemoryReferences": true,
            }),
            until,
        )?;
        session.request(
            "attach",
            &json!({
                "chip": chip.id,
                "probe": selector,
                "coreConfigs": [{ "coreIndex": 0 }],
            }),
            until,
        )?;
        session.request("configurationDone", &json!({}), until)?;
        Ok(session)
    }

    fn request(
        &mut self,
        command: &str,
        arguments: &Value,
        until: Instant,
    ) -> Result<Value, Error> {
        self.seq += 1;
        let seq = self.seq;
        let request = json!({
            "seq": seq,
            "type": "request",
            "command": command,
            "arguments": arguments,
        });
        let sent = self.stdin.as_mut().is_some_and(|stdin| {
            stdin
                .write_all(&frame(&request))
                .and_then(|()| stdin.flush())
                .is_ok()
        });
        if !sent {
            return Err(self.died());
        }
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(left) {
                Ok(value) => {
                    if value["type"] == "response" && value["request_seq"] == seq {
                        if value["success"] == true {
                            return Ok(value["body"].clone());
                        }
                        return Err(error(&message(&value), &self.board, &self.chip));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.piped.group().kill();
                    self.stdin = None;
                    return Err(Error::ProbeTimeout);
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.died()),
            }
        }
    }

    fn died(&mut self) -> Error {
        self.stdin = None;
        let tail = self.piped.stderr_tail();
        let detail = tail
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty() && !line.contains("probe-rs-debug"))
            .map_or_else(
                || "probe-rs exited".to_string(),
                |line| format!("probe-rs exited: {}", line.trim()),
            );
        Error::ProbeFailed { detail }
    }
}

impl Session {
    fn read_span(&mut self, span: Span, until: Instant) -> Result<Vec<u8>, Error> {
        let body = self.request(
            "readMemory",
            &json!({
                "memoryReference": format!("{:#x}", span.address),
                "count": span.length,
            }),
            until,
        )?;
        let data = body["data"].as_str().and_then(base64).unwrap_or_default();
        if u64::try_from(data.len()).ok() != Some(span.length) {
            return Err(Error::ProbeFailed {
                detail: format!(
                    "only {} of the {} bytes at {:#x} could be read",
                    data.len(),
                    span.length,
                    span.address
                ),
            });
        }
        Ok(data)
    }
}

impl Probe for Session {
    fn read(&mut self, spans: &[Span]) -> Result<Vec<Vec<u8>>, Error> {
        let until = Instant::now() + READ_DEADLINE;
        spans
            .iter()
            .map(|span| self.read_span(*span, until))
            .collect()
    }

    fn close(&mut self) {
        if self.stdin.is_some() {
            let _ = self.request(
                "disconnect",
                &json!({ "terminateDebuggee": false, "suspendDebuggee": false }),
                Instant::now() + CLOSE_DEADLINE,
            );
        }
        self.stdin = None;
        self.piped.finish(CLOSE_DEADLINE);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn parse_words(text: &str) -> BTreeMap<u64, u32> {
    let mut words = BTreeMap::new();
    for line in text.lines() {
        let Some((address, values)) = line.trim().split_once(':') else {
            continue;
        };
        let Ok(mut address) = u64::from_str_radix(address.trim(), 16) else {
            continue;
        };
        for value in values.split_whitespace() {
            let Ok(word) = u32::from_str_radix(value, 16) else {
                break;
            };
            words.insert(address, word);
            address += 4;
        }
    }
    words
}

pub fn words(base: u64, bytes: &[u8]) -> BTreeMap<u64, u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .zip((base..).step_by(4))
        .map(|(chunk, address)| (address, u32::from_le_bytes(*chunk)))
        .collect()
}

pub fn parse_bytes(text: &str) -> Vec<(u64, u8)> {
    let mut bytes = Vec::new();
    for line in text.lines() {
        let Some((address, values)) = line.trim().split_once(':') else {
            continue;
        };
        let Ok(mut address) = u64::from_str_radix(address.trim(), 16) else {
            continue;
        };
        for value in values.split_whitespace() {
            let Ok(byte) = u8::from_str_radix(value, 16) else {
                break;
            };
            bytes.push((address, byte));
            address += 1;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::espflash::Usb;

    #[test]
    fn a_word_read_is_one_word_per_address() {
        let words = parse_words(include_str!("../../../tests/fixtures/probe-read-c6.txt"));
        assert_eq!(
            words.into_iter().collect::<Vec<_>>(),
            [(0x4080_0fc0, 0x304)]
        );
        let gpio = parse_words(include_str!("../../../tests/fixtures/probe-gpio-c6.txt"));
        assert_eq!(gpio.len(), 372);
        assert_eq!(gpio.get(&0x6009_1020), Some(&0x8000));
        assert_eq!(gpio.get(&0x6009_103c), Some(&0x5703_23f0));
        assert!(parse_words("Error: No connected probes were found.").is_empty());
    }

    #[test]
    fn a_byte_read_keeps_its_order() {
        let bytes = parse_bytes(include_str!("../../../tests/fixtures/probe-read-b8-c6.txt"));
        assert_eq!(bytes.len(), 64);
        assert_eq!(bytes[0], (0x4080_1158, 0));
        assert_eq!(bytes[22], (0x4080_116e, 0xd6));
        assert_eq!(bytes[63], (0x4080_1197, 0xff));
    }

    fn transcript(bytes: &[u8]) -> Vec<Value> {
        let mut reader = BufReader::new(bytes);
        std::iter::from_fn(|| read_frame(&mut reader)).collect()
    }

    #[test]
    fn a_dap_session_reads_the_counter_and_the_gpio_block() {
        let frames = transcript(include_bytes!("../../../tests/fixtures/probe-dap-c6.txt"));
        let attach = frames
            .iter()
            .find(|frame| frame["command"] == "attach")
            .unwrap();
        assert_eq!(attach["success"], true);
        let reads: Vec<Vec<u8>> = frames
            .iter()
            .filter(|frame| frame["command"] == "readMemory")
            .map(|frame| base64(frame["body"]["data"].as_str().unwrap()).unwrap())
            .collect();
        assert_eq!(reads.len(), 7);
        let counters: Vec<u32> = reads
            .iter()
            .step_by(2)
            .take(3)
            .map(|bytes| u32::from_le_bytes(bytes[..4].try_into().unwrap()))
            .collect();
        assert!(counters.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(reads[1].len(), 0x15d0);
        let gpio = words(0x6009_0000, &reads[1]);
        let map = crate::gpio::map("esp32c6").unwrap();
        let pins = map.pins(&gpio);
        assert!(pins[15].is_output());
        assert!(pins[9].level && pins[9].pad.input_enabled);
        assert_eq!(pins[16].label.as_deref(), Some("UART0 TX"));
        assert_eq!(frames.last().unwrap()["command"], "disconnect");
    }

    #[test]
    fn base64_decodes_with_and_without_padding() {
        assert_eq!(base64("AAAAAA==").unwrap(), [0, 0, 0, 0]);
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVsbG8").unwrap(), b"hello");
        assert_eq!(base64("+/8=").unwrap(), [0xfb, 0xff]);
        assert_eq!(base64("").unwrap(), Vec::<u8>::new());
        assert!(base64("a$==").is_none());
    }

    #[test]
    fn requests_are_framed_with_their_length() {
        let bytes = frame(&json!({"seq": 1, "type": "request", "command": "initialize"}));
        let frames = transcript(&bytes);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0]["command"], "initialize");
        assert!(bytes.starts_with(b"Content-Length: "));
    }

    fn attach_error(bytes: &[u8]) -> Error {
        let frames = transcript(bytes);
        let attach = frames
            .iter()
            .find(|frame| frame["command"] == "attach")
            .unwrap();
        assert_eq!(attach["success"], false);
        error(&message(attach), "58:8C:81:53:AD:2C", "ESP32-C6")
    }

    #[test]
    fn dap_failures_become_errors_that_say_what_to_do() {
        assert!(matches!(
            attach_error(include_bytes!("../../../tests/fixtures/probe-dap-noprobe.txt")),
            Error::ProbeNotFound { board } if board == "58:8C:81:53:AD:2C"
        ));
        assert!(matches!(
            attach_error(include_bytes!("../../../tests/fixtures/probe-dap-busy.txt")),
            Error::ProbeBusy { .. }
        ));
        assert!(matches!(
            attach_error(include_bytes!("../../../tests/fixtures/probe-dap-unknownchip.txt")),
            Error::ProbeUnsupported { chip } if chip == "ESP32-C6"
        ));
    }

    #[test]
    fn cli_failures_read_the_same_way() {
        let of = |text: &str| error(text, "board", "ESP32-C6");
        assert!(matches!(
            of(include_str!(
                "../../../tests/fixtures/probe-error-noprobe.txt"
            )),
            Error::ProbeNotFound { .. }
        ));
        assert!(matches!(
            of(include_str!("../../../tests/fixtures/probe-error-busy.txt")),
            Error::ProbeBusy { .. }
        ));
        assert!(matches!(
            of(include_str!(
                "../../../tests/fixtures/probe-error-unknownchip.txt"
            )),
            Error::ProbeUnsupported { .. }
        ));
        match of(include_str!(
            "../../../tests/fixtures/probe-error-wrongchip.txt"
        )) {
            Error::ProbeFailed { detail } => assert_eq!(
                detail,
                "Connecting to the chip was unsuccessful (Invalid IR scan chain)"
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_probe_is_the_native_usb_port_and_its_serial() {
        let port = |vid, serial: Option<&str>| Port {
            path: "/dev/cu.usbmodem2101".into(),
            usb: Some(Usb {
                serial_number: serial.map(str::to_string),
                ..Usb::ids(vid, 0x1001)
            }),
            description: String::new(),
            board_id: None,
            warning: None,
        };
        assert_eq!(
            selector(&port(0x303a, Some("58:8C:81:53:AD:2C"))).as_deref(),
            Some("303a:1001:58:8C:81:53:AD:2C")
        );
        assert_eq!(selector(&port(0x303a, None)).as_deref(), Some("303a:1001"));
        assert_eq!(selector(&port(0x10c4, Some("x"))), None);
        assert!(chip("esp32c6").is_ok());
        assert!(matches!(chip("esp32"), Err(Error::ProbeUnsupported { chip }) if chip == "ESP32"));
        assert!(matches!(chip("esp32z9"), Err(Error::UnknownChip(_))));
    }
}
