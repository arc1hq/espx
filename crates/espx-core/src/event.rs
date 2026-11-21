use crate::boot::BootReason;
use crate::cargo::Diagnostic;
use crate::espflash::Port;
use crate::size::Size;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Line {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<Level>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        module: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        location: Option<String>,
    },
    Reset,
    Warning {
        message: String,
    },
    Panic {
        message: String,
        frames: Vec<Frame>,
    },
    Bytes {
        hex: String,
    },
    Boot {
        reason: BootReason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<u32>,
        raw: String,
    },
    Exception {
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<u64>,
        frames: Vec<Frame>,
    },
    Diagnostic(Diagnostic),
    Size(Size),
    Expected {
        pattern: String,
        index: usize,
    },
    Rejected {
        pattern: String,
    },
    Matched {
        pattern: String,
    },
    Timeout {
        after_ms: u64,
    },
    Done,
    Attached {
        port: Port,
    },
    Detached {
        path: String,
    },
    Reconnected {
        path: String,
    },
    Flashing {
        percent: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    Flashed {
        bytes: u64,
        ms: u64,
    },
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn parse(name: &str) -> Option<Level> {
        match name {
            "trace" => Some(Level::Trace),
            "debug" => Some(Level::Debug),
            "info" => Some(Level::Info),
            "warn" => Some(Level::Warn),
            "error" => Some(Level::Error),
            _ => None,
        }
    }

    pub fn of_text(text: &str) -> Option<Level> {
        let mut plain = String::with_capacity(text.len());
        let mut chars = text.chars();
        while let Some(ch) = chars.next() {
            if ch == '\u{1b}' {
                chars.by_ref().find(char::is_ascii_alphabetic);
            } else {
                plain.push(ch);
            }
        }
        let head = plain.trim_start().split([' ', ']']).next()?;
        Level::parse(&head.trim_start_matches('[').to_ascii_lowercase())
    }

    pub fn split(text: &str) -> Option<(Level, &str)> {
        let level = Level::of_text(text)?;
        let start = text.trim_start();
        let (word, bracketed) = match start.strip_prefix('[') {
            Some(inside) => (inside, true),
            None => (start, false),
        };
        let end = word
            .find(|character: char| !character.is_ascii_alphabetic())
            .unwrap_or(word.len());
        let after = word[end..].trim_start();
        let rest = if bracketed {
            after.strip_prefix(']')?
        } else {
            after.strip_prefix('-')?
        };
        Some((level, rest.strip_prefix(' ').unwrap_or(rest)))
    }

    pub fn tag(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Debug => "DEBUG",
            Level::Info => "INFO ",
            Level::Warn => "WARN ",
            Level::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Frame {
    pub address: u64,
    pub function: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stamped {
    pub ts: u64,
    #[serde(flatten)]
    pub event: Event,
}

impl Event {
    pub fn line(text: impl Into<String>) -> Event {
        Event::Line {
            text: text.into(),
            level: None,
            module: None,
            location: None,
        }
    }

    pub fn bytes(data: &[u8]) -> Event {
        Event::Bytes { hex: hex(data) }
    }

    pub fn is_boot(&self) -> bool {
        matches!(
            self,
            Event::Reset | Event::Reconnected { .. } | Event::Boot { .. }
        )
    }

    pub fn stamped(&self) -> Stamped {
        Stamped {
            ts: now_ms(),
            event: self.clone(),
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_esp_println_prefix() {
        assert_eq!(
            Level::split("INFO - Temperature: 50.34 °C"),
            Some((Level::Info, "Temperature: 50.34 °C"))
        );
        assert_eq!(Level::split("[WARN ] low"), Some((Level::Warn, "low")));
        assert_eq!(
            Level::split("ERROR -   indented"),
            Some((Level::Error, "  indented"))
        );
        assert_eq!(Level::split("Error in the sensor"), None);
        assert_eq!(Level::split("hello"), None);
    }

    #[test]
    fn events_are_tagged_by_what_happened() {
        let line = Event::line("Hello");
        assert_eq!(
            serde_json::to_string(&line).unwrap(),
            r#"{"event":"line","text":"Hello"}"#
        );
        assert_eq!(
            serde_json::to_string(&Event::Done).unwrap(),
            r#"{"event":"done"}"#
        );
        assert_eq!(
            serde_json::to_string(&Event::Reset).unwrap(),
            r#"{"event":"reset"}"#
        );
        let parsed: Event =
            serde_json::from_str(r#"{"event":"timeout","after_ms":30000}"#).unwrap();
        assert_eq!(parsed, Event::Timeout { after_ms: 30_000 });
        let flashed = Event::Flashed {
            bytes: 41_232,
            ms: 2_100,
        };
        assert_eq!(
            serde_json::to_string(&flashed).unwrap(),
            r#"{"event":"flashed","bytes":41232,"ms":2100}"#
        );
        let gone = Event::Detached {
            path: "/dev/cu.usbmodem101".to_string(),
        };
        assert_eq!(
            serde_json::to_string(&gone).unwrap(),
            r#"{"event":"detached","path":"/dev/cu.usbmodem101"}"#
        );
        assert!(Event::Reset.is_boot());
        assert!(Event::Reconnected {
            path: "/dev/x".to_string()
        }
        .is_boot());
        assert!(!gone.is_boot());
    }

    #[test]
    fn decoded_lines_carry_level_module_and_location() {
        let line = Event::Line {
            text: "Hello world!".to_string(),
            level: Some(Level::Info),
            module: Some("dfm".to_string()),
            location: Some("src/bin/main.rs:39".to_string()),
        };
        let text = serde_json::to_string(&line).unwrap();
        assert_eq!(
            text,
            r#"{"event":"line","text":"Hello world!","level":"info","module":"dfm","location":"src/bin/main.rs:39"}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), line);
        assert_eq!(Level::parse("warn"), Some(Level::Warn));
        assert_eq!(Level::parse("loud"), None);
        assert_eq!(Level::of_text("INFO - Hello world!"), Some(Level::Info));
        assert_eq!(
            Level::of_text("\u{1b}[32mWARN - low\u{1b}[0m"),
            Some(Level::Warn)
        );
        assert_eq!(Level::of_text("ESP-ROM:esp32c6-20220919"), None);
        assert_eq!(Level::Info.tag(), "INFO ");
        assert!(Level::Error > Level::Warn);
    }

    #[test]
    fn panics_list_their_frames() {
        let panic = Event::Panic {
            message: "boom".to_string(),
            frames: vec![Frame {
                address: 0x4200_0a5c,
                function: Some("main".to_string()),
                file: Some("src/bin/main.rs".to_string()),
                line: Some(42),
            }],
        };
        let value = serde_json::to_value(&panic).unwrap();
        assert_eq!(value["event"], "panic");
        assert_eq!(value["frames"][0]["address"], 0x4200_0a5c);
        assert_eq!(value["frames"][0]["line"], 42);
    }

    #[test]
    fn signals_are_tagged_and_round_trip() {
        let boot = Event::Boot {
            reason: BootReason::Watchdog,
            code: Some(7),
            raw: "rst:0x7 (TG0_WDT_HPSYS),boot:0x6c (SPI_FAST_FLASH_BOOT)".to_string(),
        };
        let text = serde_json::to_string(&boot).unwrap();
        assert!(text.starts_with(r#"{"event":"boot","reason":"watchdog","code":7,"#));
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), boot);
        let size = Event::Size(Size {
            flash: 1,
            ram: 2,
            app_partition: None,
        });
        assert_eq!(
            serde_json::to_string(&size).unwrap(),
            r#"{"event":"size","flash":1,"ram":2,"app_partition":null}"#
        );
        let expected = Event::Expected {
            pattern: "ready".to_string(),
            index: 0,
        };
        assert_eq!(
            serde_json::to_string(&expected).unwrap(),
            r#"{"event":"expected","pattern":"ready","index":0}"#
        );
        let parsed: Event = serde_json::from_str(
            r#"{"event":"diagnostic","level":"error","code":"E0308","message":"mismatched types","file":"src/main.rs","line":3,"column":9,"rendered":"error"}"#,
        )
        .unwrap();
        assert!(matches!(parsed, Event::Diagnostic(d) if d.line == Some(3)));
    }

    #[test]
    fn stamped_events_flatten_and_bytes_round_trip_through_hex() {
        let stamped = Stamped {
            ts: 7,
            event: Event::bytes(b"\x00\xffAB"),
        };
        let text = serde_json::to_string(&stamped).unwrap();
        assert_eq!(text, r#"{"ts":7,"event":"bytes","hex":"00ff4142"}"#);
        let back: Stamped = serde_json::from_str(&text).unwrap();
        assert_eq!(back, stamped);
        assert_eq!(unhex("00ff4142").unwrap(), b"\x00\xffAB");
        assert_eq!(unhex("0"), None);
        assert_eq!(unhex("zz"), None);
        assert!(Event::Done.stamped().ts > 0);
    }
}
