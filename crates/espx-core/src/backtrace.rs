use crate::event::Frame;
use addr2line::Loader;
use std::borrow::Cow;
use std::path::Path;

const LONGEST_MESSAGE: usize = 50;

pub struct Symbols {
    loader: Loader,
}

impl Symbols {
    pub fn load(elf: &Path) -> Result<Symbols, String> {
        Loader::new(elf)
            .map(|loader| Symbols { loader })
            .map_err(|e| format!("could not read the symbols in {}: {e}", elf.display()))
    }

    pub fn resolve(&self, address: u64, root: Option<&Path>) -> Vec<Frame> {
        let mut frames = Vec::new();
        if let Ok(mut iter) = self.loader.find_frames(address) {
            while let Ok(Some(frame)) = iter.next() {
                let location = frame.location.as_ref();
                frames.push(Frame {
                    address,
                    function: frame
                        .function
                        .as_ref()
                        .and_then(|f| f.demangle().ok().map(Cow::into_owned)),
                    file: location.and_then(|l| l.file.map(|file| relative(file, root))),
                    line: location.and_then(|l| l.line),
                });
            }
        }
        if frames.is_empty() {
            frames.push(Frame {
                address,
                function: self
                    .loader
                    .find_symbol(address)
                    .filter(|name| !name.starts_with(".L"))
                    .map(|name| addr2line::demangle_auto(Cow::Borrowed(name), None).into_owned()),
                file: None,
                line: None,
            });
        }
        frames
    }
}

pub fn relative(file: &str, root: Option<&Path>) -> String {
    root.and_then(|root| Path::new(file).strip_prefix(root).ok())
        .map_or_else(|| file.to_string(), |p| p.display().to_string())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Exception {
    pub kind: String,
    pub address: Option<u64>,
    pub pc: Option<u64>,
}

pub fn exception(message: &str) -> Option<Exception> {
    let quoted = |line: &str| {
        let start = line.find('\'')? + 1;
        let end = start + line[start..].find('\'')?;
        Some(line[start..end].to_string())
    };
    if let Some(line) = message
        .lines()
        .find(|line| line.trim_start().starts_with("Exception '"))
    {
        let kind = quoted(line)?;
        let lower = kind.to_ascii_lowercase();
        let faulted = lower.contains("fault") || lower.contains("misaligned");
        return Some(Exception {
            address: register(line, "mtval").filter(|_| faulted),
            pc: register(line, "mepc"),
            kind,
        });
    }
    let line = message
        .lines()
        .find(|line| line.trim_start().starts_with("Exception occurred on "))?;
    let kind = quoted(line)?;
    let lower = kind.to_ascii_lowercase();
    let faulted = XTENSA_ADDRESSED.iter().any(|cause| lower.contains(cause));
    Some(Exception {
        address: register(message, "EXCVADDR").filter(|_| faulted),
        pc: register(message, "PC"),
        kind,
    })
}

const XTENSA_ADDRESSED: [&str; 5] = ["load", "store", "fetch", "tlb", "pif"];

fn register(text: &str, name: &str) -> Option<u64> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut rest = text;
    while let Some(at) = rest.find(name) {
        let before = rest[..at].chars().last();
        rest = &rest[at + name.len()..];
        if before.is_some_and(word) {
            continue;
        }
        let Some(value) = rest
            .strip_prefix('=')
            .or_else(|| rest.strip_prefix(':').map(str::trim_start))
        else {
            continue;
        };
        let (digits, radix) = match value.strip_prefix("0x") {
            Some(hex) => (hex, 16),
            None => (value, 10),
        };
        let end = digits
            .find(|c: char| !c.is_digit(radix))
            .unwrap_or(digits.len());
        return u64::from_str_radix(&digits[..end], radix).ok();
    }
    None
}

pub struct Panicked {
    pub message: String,
    pub addresses: Vec<u64>,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Message,
    Backtrace,
}

#[derive(Default)]
pub struct Tracker {
    state: State,
    message: Vec<String>,
    addresses: Vec<u64>,
}

impl Tracker {
    pub fn feed(&mut self, line: &str) -> Option<Panicked> {
        let plain = without_ansi(line);
        let trimmed = plain.trim();
        match self.state {
            State::Idle => {
                if is_banner(trimmed) {
                    self.state = State::Message;
                }
                None
            }
            State::Message => {
                if trimmed == "Backtrace:" {
                    self.state = State::Backtrace;
                } else if !trimmed.is_empty() {
                    self.message.push(trimmed.to_string());
                    if self.message.len() > LONGEST_MESSAGE {
                        self.reset();
                    }
                }
                None
            }
            State::Backtrace => {
                let found = addresses(trimmed);
                if !found.is_empty() {
                    self.addresses.extend(found);
                    None
                } else if trimmed.is_empty() {
                    None
                } else {
                    let done = self.flush();
                    if is_banner(trimmed) {
                        self.state = State::Message;
                    }
                    done
                }
            }
        }
    }

    pub fn flush(&mut self) -> Option<Panicked> {
        let panicked = (!self.addresses.is_empty() || !self.message.is_empty())
            .then(|| Panicked {
                message: self.message.join("\n"),
                addresses: self.addresses.clone(),
            })
            .filter(|_| matches!(self.state, State::Backtrace));
        self.reset();
        panicked
    }

    fn reset(&mut self) {
        self.state = State::Idle;
        self.message.clear();
        self.addresses.clear();
    }
}

pub fn without_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.clone().next() == Some('[') {
            chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    out
}

fn is_banner(line: &str) -> bool {
    line.starts_with("====") && line.contains("PANIC")
}

pub fn addresses(line: &str) -> Vec<u64> {
    line.split(|c: char| c.is_whitespace() || c == ':')
        .filter_map(|token| {
            let hex = token
                .strip_prefix("0x")
                .or_else(|| token.strip_prefix("0X"))?;
            (hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit()))
                .then(|| u64::from_str_radix(hex, 16).ok())
                .flatten()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANIC: &str = "\n\
        ====================== PANIC ======================\n\
        panicked at src/bin/main.rs:42:5:\n\
        boom\n\
        \n\
        Backtrace:\n\
        \n\
        0x42000a5c\n\
        0x4200147a\n";

    #[test]
    fn addresses_are_eight_hex_digits_with_a_prefix() {
        assert_eq!(addresses("0x42000a5c"), [0x4200_0a5c]);
        assert_eq!(
            addresses("0x400d0a5c:0x3ffb1234"),
            [0x400d_0a5c, 0x3ffb_1234]
        );
        assert_eq!(addresses("Saved PC:0x40800822"), [0x4080_0822]);
        assert_eq!(addresses("entry 0x4086b91a twice 0x4086b91a").len(), 2);
        assert!(addresses("load:0x40875730,len:0x175c").is_empty());
        assert!(addresses("I (23) boot: chip revision: v0.2").is_empty());
    }

    #[test]
    fn a_panic_block_is_grouped_and_closed_by_the_next_line_or_idle() {
        let mut tracker = Tracker::default();
        let mut panics = Vec::new();
        for line in PANIC.lines() {
            panics.extend(tracker.feed(line));
        }
        assert!(panics.is_empty());
        let panicked = tracker.flush().unwrap();
        assert_eq!(panicked.message, "panicked at src/bin/main.rs:42:5:\nboom");
        assert_eq!(panicked.addresses, [0x4200_0a5c, 0x4200_147a]);
        assert!(tracker.flush().is_none());

        for line in PANIC.lines() {
            panics.extend(tracker.feed(line));
        }
        let closed = tracker.feed("ESP-ROM:esp32c6-20220919").unwrap();
        assert_eq!(closed.addresses.len(), 2);
        assert!(tracker.flush().is_none());
    }

    #[test]
    fn ordinary_lines_never_start_a_panic() {
        let mut tracker = Tracker::default();
        assert!(tracker.feed("0x42000a5c").is_none());
        assert!(tracker.feed("Backtrace:").is_none());
        assert!(tracker.flush().is_none());
        assert!(tracker.feed("===== PANIC =====").is_none());
        for i in 0..=LONGEST_MESSAGE {
            assert!(tracker.feed(&format!("line {i}")).is_none());
        }
        assert!(tracker.feed("Backtrace:").is_none());
        assert!(tracker.feed("0x42000a5c").is_none());
        assert!(
            tracker.flush().is_none(),
            "the runaway block should have been dropped"
        );
    }

    #[test]
    fn exceptions_name_their_kind_and_faulting_address() {
        let riscv = "panicked at esp-hal-1.1.2/src/exception_handler/mod.rs:115:5:\nException 'Load access fault' mepc=0x42000a5c, mtval=0x00000004\nTrapFrame\nPC=0x42000a5c         RA/x1=0x4200147a";
        assert_eq!(
            exception(riscv),
            Some(Exception {
                kind: "Load access fault".to_string(),
                address: Some(4),
                pc: Some(0x4200_0a5c),
            })
        );
        let illegal = "Exception 'Illegal instruction' mepc=0x42000a5c, mtval=0x00000000";
        assert_eq!(exception(illegal).unwrap().address, None);
        let xtensa = "panicked at esp-hal-1.1.2/src/exception_handler/mod.rs:10:5:\n\n\nException occurred on ProCpu 'LoadProhibited'\nContext { PC: 1107385268, PS: 396848, A0: 2181111771, SAR: 4, EXCCAUSE: 28, EXCVADDR: 4, LBEG: 1077730126, F64R_LO_CPENABLE: 1107384448 }";
        assert_eq!(
            exception(xtensa),
            Some(Exception {
                kind: "LoadProhibited".to_string(),
                address: Some(4),
                pc: Some(0x4201_5bb4),
            })
        );
        let illegal = "Exception occurred on ProCpu 'IllegalInstruction'\nContext { PC: 1107385268, EXCVADDR: 4 }";
        assert_eq!(exception(illegal).unwrap().address, None);
        assert_eq!(exception("panicked at src/bin/main.rs:3:5:\nboom"), None);
        assert_eq!(register("EPC=0x1 PC=0x2", "PC"), Some(2));
        assert_eq!(register("EPC1: 7, PC: 9", "PC"), Some(9));
        assert_eq!(register("PCX: 1, PC: 0x10", "PC"), Some(16));
    }

    #[test]
    fn colour_codes_stay_out_of_the_message() {
        assert_eq!(without_ansi("\u{1b}[31mred\u{1b}[0m"), "red");
        assert_eq!(without_ansi("\u{1b}[0m"), "");
        assert_eq!(without_ansi("plain"), "plain");
        let mut tracker = Tracker::default();
        for line in [
            "\u{1b}[31m",
            "====================== PANIC ======================",
            "panicked at src/bin/main.rs:27:9:",
            "boom",
            "\u{1b}[0m",
            "Backtrace:",
            "0x42010336",
        ] {
            assert!(tracker.feed(line).is_none());
        }
        assert_eq!(
            tracker.flush().unwrap().message,
            "panicked at src/bin/main.rs:27:9:\nboom"
        );
    }

    #[test]
    fn symbols_need_a_real_elf() {
        assert!(Symbols::load(Path::new("/nonexistent/elf")).is_err());
        assert_eq!(
            relative("/p/src/main.rs", Some(Path::new("/p"))),
            "src/main.rs"
        );
        assert_eq!(relative("/q/lib.rs", Some(Path::new("/p"))), "/q/lib.rs");
        assert_eq!(relative("/q/lib.rs", None), "/q/lib.rs");
    }
}
