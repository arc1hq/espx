use espx_core::backtrace::without_ansi;
use espx_core::error::{Error, ErrorCode};
use espx_core::event::{now_ms, Event};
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

    pub fn of(item: Sequenced) -> Option<Entry> {
        let Sequenced { ts, event, .. } = item;
        match event {
            Event::Bytes { .. } | Event::Flashing { .. } => None,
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
            } => Some(Entry::Device {
                ts,
                event: Event::Line {
                    text: without_ansi(&text),
                    level,
                    module,
                    location,
                },
            }),
            event => Some(Entry::Device { ts, event }),
        }
    }
}

pub struct Console {
    entries: VecDeque<Entry>,
    first: u64,
    revision: u64,
    started: u64,
}

impl Console {
    pub fn new() -> Console {
        Console {
            entries: VecDeque::new(),
            first: 0,
            revision: 0,
            started: now_ms(),
        }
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
        let limit = cx.settings().output.max_lines.max(1);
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
        self.first = self.end();
        self.entries.clear();
        self.started = now_ms();
        self.revision += 1;
        cx.notify();
    }
}

pub const UPLOAD_CORRUPTED: &str = "The board answered, but what was sent to it arrived corrupted, so it could not be flashed. Its USB serial chip is probably on the Mac's built-in driver. Install the chip maker's driver and allow it in System Settings, under Privacy & Security, or plug the cable into the board's other USB port, labelled USB.";

pub fn failure(error: &Error) -> String {
    match error.code() {
        ErrorCode::UploadCorrupted => UPLOAD_CORRUPTED.to_string(),
        _ => error.to_string(),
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
