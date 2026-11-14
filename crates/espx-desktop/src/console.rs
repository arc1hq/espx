use espx_core::backtrace::without_ansi;
use espx_core::event::{now_ms, Event, Level};
use espx_core::hub::Sequenced;
use espx_desktop::settings::ActiveSettings;
use gpui::Context;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Build,
    Clean,
    Flash,
    Sent,
    Stop,
    Failure,
}

#[derive(Clone, Debug)]
pub enum Entry {
    Device {
        ts: u64,
        event: Event,
    },
    Note {
        ts: u64,
        note: Note,
        text: String,
        detail: Option<String>,
    },
}

impl Entry {
    pub fn note(note: Note, text: impl Into<String>, detail: Option<String>) -> Entry {
        Entry::Note {
            ts: now_ms(),
            note,
            text: text.into(),
            detail,
        }
    }

    pub fn shows(event: &Event) -> bool {
        !matches!(event, Event::Bytes { .. } | Event::Flashing { .. })
    }

    pub fn of(item: Sequenced) -> Option<Entry> {
        let Sequenced { ts, event, .. } = item;
        if !Entry::shows(&event) {
            return None;
        }
        match event {
            Event::Flashed { bytes, ms } => Some(Entry::Note {
                ts,
                note: Note::Flash,
                text: "Flashed".to_string(),
                detail: Some(format!(
                    "{} in {:.1} s",
                    kilobytes(bytes),
                    ms as f64 / 1000.
                )),
            }),
            Event::Line {
                text,
                level,
                module,
                location,
            } => {
                let plain = without_ansi(&text);
                let prefixed = level
                    .is_none()
                    .then(|| split_level(&plain))
                    .flatten()
                    .map(|(level, rest)| (level, rest.to_string()));
                let (level, text) = match prefixed {
                    Some((level, rest)) => (Some(level), rest),
                    None => (level, plain),
                };
                Some(Entry::Device {
                    ts,
                    event: Event::Line {
                        text,
                        level,
                        module,
                        location,
                    },
                })
            }
            event => Some(Entry::Device { ts, event }),
        }
    }
}

pub struct Console {
    entries: VecDeque<Entry>,
    first: u64,
    revision: u64,
    started: u64,
    bounded: bool,
    generation: u64,
}

impl Console {
    pub fn new() -> Console {
        Console {
            entries: VecDeque::new(),
            first: 0,
            revision: 0,
            started: now_ms(),
            bounded: true,
            generation: 0,
        }
    }

    pub fn unbounded() -> Console {
        Console {
            bounded: false,
            ..Console::new()
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn first(&self) -> u64 {
        self.first
    }

    pub fn end(&self) -> u64 {
        self.first + self.entries.len() as u64
    }

    pub fn get(&self, sequence: u64) -> Option<&Entry> {
        let index = usize::try_from(sequence.checked_sub(self.first)?).ok()?;
        self.entries.get(index)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn started(&self) -> u64 {
        self.started
    }

    pub fn extend(&mut self, entries: Vec<Entry>, cx: &mut Context<Console>) {
        if entries.is_empty() {
            return;
        }
        let limit = if self.bounded {
            cx.settings().output.max_lines.max(1)
        } else {
            usize::MAX
        };
        self.entries.extend(entries);
        let excess = self.entries.len().saturating_sub(limit);
        self.entries.drain(..excess);
        self.first += excess as u64;
        self.revision += 1;
        cx.notify();
    }

    pub fn push(&mut self, entry: Entry, cx: &mut Context<Console>) {
        self.extend(vec![entry], cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Console>) {
        self.restart_at(now_ms(), cx);
    }

    pub fn restart_at(&mut self, started: u64, cx: &mut Context<Console>) {
        self.first = self.end();
        self.entries.clear();
        self.started = started;
        self.revision += 1;
        self.generation += 1;
        cx.notify();
    }
}

pub fn kilobytes(bytes: u64) -> String {
    let kib = bytes.div_ceil(1024);
    if kib >= 1024 {
        format!("{:.1} MB", kib as f64 / 1024.)
    } else {
        format!("{kib} KB")
    }
}

fn split_level(text: &str) -> Option<(Level, &str)> {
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

#[cfg(test)]
mod tests {
    use super::{split_level, Entry};
    use espx_core::event::{Event, Level};
    use espx_core::hub::Sequenced;

    #[test]
    fn splits_the_esp_println_prefix() {
        assert_eq!(
            split_level("INFO - Temperature: 50.34 °C"),
            Some((Level::Info, "Temperature: 50.34 °C"))
        );
        assert_eq!(split_level("[WARN ] low"), Some((Level::Warn, "low")));
        assert_eq!(
            split_level("ERROR -   indented"),
            Some((Level::Error, "  indented"))
        );
        assert_eq!(split_level("Error in the sensor"), None);
        assert_eq!(split_level("hello"), None);
    }

    #[test]
    fn shows_the_level_once() {
        let line = |text: &str, level| Sequenced {
            seq: 0,
            ts: 0,
            event: Event::Line {
                text: text.to_string(),
                level,
                module: None,
                location: None,
            },
        };
        let shown = |item| match Entry::of(item) {
            Some(Entry::Device {
                event: Event::Line { text, level, .. },
                ..
            }) => (text, level),
            _ => panic!("not a line"),
        };
        assert_eq!(
            shown(line("\u{1b}[32mINFO - hello\u{1b}[0m", None)),
            ("hello".to_string(), Some(Level::Info))
        );
        assert_eq!(
            shown(line("INFO - kept", Some(Level::Debug))),
            ("INFO - kept".to_string(), Some(Level::Debug))
        );
    }
}
