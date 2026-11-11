use espx_core::boot::BootReason;
use espx_core::event::Event;
use espx_core::hub::Sequenced;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub const CONTEXT_LINES: u32 = 3;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_events: usize,
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_events: 200,
            max_bytes: 16 * 1024,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub lines: usize,
    pub boots: usize,
    pub exceptions: usize,
    pub panics: usize,
    pub resets: usize,
    pub warnings: usize,
    pub other: usize,
}

impl Counts {
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        for (count, one, many) in [
            (self.lines, "line", "lines"),
            (self.boots, "boot", "boots"),
            (self.panics, "panic", "panics"),
            (self.exceptions, "exception", "exceptions"),
            (self.resets, "reset", "resets"),
            (self.warnings, "warning", "warnings"),
            (self.other, "other event", "other events"),
        ] {
            if count > 0 {
                parts.push(crate::reply::plural(count, one, many));
            }
        }
        if parts.is_empty() {
            "nothing".to_string()
        } else {
            parts.join(", ")
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Shaped {
    pub events: Vec<Value>,
    pub text: String,
    pub consumed: usize,
    pub truncated: bool,
    pub counts: Counts,
}

pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if ch == '\t' || !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

fn same_line(a: &Event, b: &Event) -> bool {
    match (a, b) {
        (Event::Flashing { .. }, Event::Flashing { .. }) => true,
        (
            Event::Line {
                text: x,
                level: lx,
                module: mx,
                ..
            },
            Event::Line {
                text: y,
                level: ly,
                module: my,
                ..
            },
        ) => lx == ly && mx == my && plain(x) == plain(y),
        _ => false,
    }
}

pub struct Sources {
    root: Option<PathBuf>,
    files: HashMap<PathBuf, Option<Vec<String>>>,
}

impl Sources {
    pub fn new(root: Option<&Path>) -> Sources {
        Sources {
            root: root.map(Path::to_path_buf),
            files: HashMap::new(),
        }
    }

    fn resolve(&self, file: &str) -> Option<PathBuf> {
        let root = self.root.as_deref()?;
        let path = Path::new(file);
        if path.is_relative() {
            return Some(root.join(path));
        }
        path.starts_with(root).then(|| path.to_path_buf())
    }

    pub fn snippet(&mut self, file: &str, line: u32) -> Option<String> {
        let path = self.resolve(file)?;
        let lines = self
            .files
            .entry(path.clone())
            .or_insert_with(|| {
                std::fs::read_to_string(&path)
                    .ok()
                    .map(|text| text.lines().map(str::to_string).collect())
            })
            .as_ref()?;
        let index = usize::try_from(line).ok()?.checked_sub(1)?;
        if index >= lines.len() {
            return None;
        }
        let first = index.saturating_sub(CONTEXT_LINES as usize);
        let last = (index + CONTEXT_LINES as usize).min(lines.len() - 1);
        let mut text = String::new();
        for (offset, source) in lines[first..=last].iter().enumerate() {
            let number = first + offset + 1;
            let mark = if number == index + 1 { '>' } else { ' ' };
            let _ = writeln!(text, "{mark}{number:>5} | {source}");
        }
        Some(text)
    }
}

fn annotate_frames(value: &mut Value, sources: &mut Sources) {
    let Some(frames) = value.get_mut("frames").and_then(Value::as_array_mut) else {
        return;
    };
    for frame in frames {
        let file = frame
            .get("file")
            .and_then(Value::as_str)
            .map(str::to_string);
        let line = frame
            .get("line")
            .and_then(Value::as_u64)
            .and_then(|line| u32::try_from(line).ok());
        if let (Some(file), Some(line)) = (file, line) {
            if let Some(snippet) = sources.snippet(&file, line) {
                frame["source"] = Value::String(snippet);
            }
        }
    }
}

fn render_frames(value: &Value, text: &mut String) {
    let Some(frames) = value.get("frames").and_then(Value::as_array) else {
        return;
    };
    let mut previous: Option<String> = None;
    let mut repeats = 0;
    let flush = |text: &mut String, previous: &Option<String>, repeats: usize| {
        if let Some(line) = previous {
            if repeats > 1 {
                let _ = writeln!(text, "{line} ×{repeats}");
            } else {
                let _ = writeln!(text, "{line}");
            }
        }
    };
    for frame in frames {
        let address = frame.get("address").and_then(Value::as_u64).unwrap_or(0);
        let function = frame.get("function").and_then(Value::as_str);
        let place = match (
            frame.get("file").and_then(Value::as_str),
            frame.get("line").and_then(Value::as_u64),
        ) {
            (Some(file), Some(line)) => format!(" at {file}:{line}"),
            (Some(file), None) => format!(" at {file}"),
            _ => String::new(),
        };
        let line = format!("    {:#010x} {}{place}", address, function.unwrap_or("??"));
        let source = frame.get("source").and_then(Value::as_str);
        if source.is_none() && previous.as_deref() == Some(line.as_str()) {
            repeats += 1;
            continue;
        }
        flush(text, &previous, repeats);
        previous = None;
        repeats = 0;
        if let Some(source) = source {
            let _ = writeln!(text, "{line}");
            for row in source.lines() {
                let _ = writeln!(text, "      {row}");
            }
        } else {
            previous = Some(line);
            repeats = 1;
        }
    }
    flush(text, &previous, repeats);
}

fn render(value: &Value, counts: &mut Counts) -> String {
    let kind = value.get("event").and_then(Value::as_str).unwrap_or("");
    let field = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or("");
    let mut text = String::new();
    match kind {
        "line" => {
            counts.lines += 1;
            if let Some(level) = value.get("level").and_then(Value::as_str) {
                let _ = write!(text, "[{:<5}] ", level.to_uppercase());
            }
            text.push_str(field("text"));
            if let Some(location) = value.get("location").and_then(Value::as_str) {
                let _ = write!(text, " ({location})");
            }
            if let Some(repeat) = value.get("repeat").and_then(Value::as_u64) {
                let _ = write!(text, " ×{repeat}");
            }
            text.push('\n');
        }
        "reset" => {
            counts.resets += 1;
            text.push_str("--- reset ---\n");
        }
        "warning" => {
            counts.warnings += 1;
            let _ = writeln!(text, "warning: {}", field("message"));
        }
        "boot" => {
            counts.boots += 1;
            let reason = serde_json::from_value::<BootReason>(value["reason"].clone())
                .map_or("unknown reset", BootReason::describe);
            let _ = writeln!(text, "--- boot: {reason} ({}) ---", field("raw"));
        }
        "panic" => {
            counts.panics += 1;
            let _ = writeln!(text, "PANIC: {}", field("message").trim());
            render_frames(value, &mut text);
        }
        "exception" => {
            counts.exceptions += 1;
            let address = value
                .get("address")
                .and_then(Value::as_u64)
                .map(|address| format!(" at {address:#010x}"))
                .unwrap_or_default();
            let _ = writeln!(text, "EXCEPTION: {}{address}", field("kind"));
            render_frames(value, &mut text);
        }
        "flashing" => {
            counts.other += 1;
            let _ = writeln!(
                text,
                "--- flashing {}% ---",
                value.get("percent").and_then(Value::as_u64).unwrap_or(0)
            );
        }
        "flashed" => {
            counts.other += 1;
            let _ = writeln!(
                text,
                "--- flashed {} bytes in {} ms ---",
                value.get("bytes").and_then(Value::as_u64).unwrap_or(0),
                value.get("ms").and_then(Value::as_u64).unwrap_or(0)
            );
        }
        "detached" => {
            counts.other += 1;
            let _ = writeln!(text, "--- {} left the USB bus ---", field("path"));
        }
        "reconnected" => {
            counts.other += 1;
            let _ = writeln!(text, "--- reconnected on {} ---", field("path"));
        }
        _ => {
            counts.other += 1;
            let mut rest = value.as_object().cloned().unwrap_or_default();
            rest.remove("event");
            rest.remove("seq");
            rest.remove("ts");
            let _ = writeln!(text, "{kind}: {}", Value::Object(rest));
        }
    }
    text
}

fn shaped_value(item: &Sequenced, sources: &mut Sources) -> Value {
    let mut value = serde_json::to_value(item).unwrap_or(Value::Null);
    if let Some(text) = value.get("text").and_then(Value::as_str) {
        let clean = plain(text);
        value["text"] = Value::String(clean);
    }
    annotate_frames(&mut value, sources);
    value
}

pub fn shape(events: &[Sequenced], root: Option<&Path>, limits: Limits) -> Shaped {
    let mut sources = Sources::new(root);
    let mut shaped = Shaped::default();
    let mut index = 0;
    while index < events.len() {
        if shaped.events.len() >= limits.max_events {
            shaped.truncated = true;
            break;
        }
        let item = &events[index];
        let mut run = 1;
        while index + run < events.len() && same_line(&item.event, &events[index + run].event) {
            run += 1;
        }
        let flashing = matches!(item.event, Event::Flashing { .. });
        let base = if flashing {
            &events[index + run - 1]
        } else {
            item
        };
        let mut value = shaped_value(base, &mut sources);
        if run > 1 && !flashing {
            value["repeat"] = Value::from(run);
            value["last_seq"] = Value::from(events[index + run - 1].seq);
        }
        let mut counts = shaped.counts.clone();
        let line = render(&value, &mut counts);
        if !shaped.events.is_empty() && shaped.text.len() + line.len() > limits.max_bytes {
            shaped.truncated = true;
            break;
        }
        shaped.counts = counts;
        shaped.text.push_str(&line);
        shaped.events.push(value);
        index += run;
    }
    shaped.consumed = index;
    shaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use espx_core::event::{Frame, Level};
    use espx_core::monitor;

    const PANIC: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/recording-c6-panic.jsonl"
    );

    fn sequenced(events: Vec<Event>) -> Vec<Sequenced> {
        events
            .into_iter()
            .enumerate()
            .map(|(seq, event)| Sequenced {
                seq: seq as u64,
                ts: 0,
                event,
            })
            .collect()
    }

    #[test]
    fn repeats_collapse_and_ansi_is_stripped() {
        assert_eq!(
            plain("\u{1b}[32mINFO - Hello world!\u{1b}[0m\r"),
            "INFO - Hello world!"
        );
        let mut events = vec![Event::Reset];
        events.extend((0..120).map(|_| Event::line("\u{1b}[33mtick\u{1b}[0m")));
        events.push(Event::Line {
            text: "done".into(),
            level: Some(Level::Info),
            module: None,
            location: Some("src/bin/main.rs:9".into()),
        });
        let shaped = shape(&sequenced(events), None, Limits::default());
        assert_eq!(shaped.events.len(), 3);
        assert_eq!(shaped.events[1]["repeat"], 120);
        assert_eq!(shaped.events[1]["last_seq"], 120);
        assert_eq!(shaped.consumed, 122);
        assert_eq!(
            shaped.text,
            "--- reset ---\ntick ×120\n[INFO ] done (src/bin/main.rs:9)\n"
        );
        assert_eq!(shaped.counts.lines, 2);
        assert_eq!(shaped.counts.describe(), "2 lines, 1 reset");
    }

    #[test]
    fn caps_stop_at_whole_events() {
        let events = sequenced(
            (0..50)
                .map(|i| Event::line(format!("line {i:02}")))
                .collect(),
        );
        let few = shape(
            &events,
            None,
            Limits {
                max_events: 10,
                max_bytes: 1 << 20,
            },
        );
        assert_eq!(
            (few.events.len(), few.consumed, few.truncated),
            (10, 10, true)
        );
        let small = shape(
            &events,
            None,
            Limits {
                max_events: 100,
                max_bytes: 40,
            },
        );
        assert_eq!(small.consumed, 5);
        assert!(small.truncated && small.text.len() <= 40);
    }

    #[test]
    fn project_frames_carry_their_source_lines() {
        let root = std::env::temp_dir().join(format!("espx-shape-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src/bin")).unwrap();
        let source = (1..=50).fold(String::new(), |mut text, n| {
            let _ = writeln!(text, "line {n}");
            text
        });
        std::fs::write(root.join("src/bin/main.rs"), source).unwrap();
        let recorded = monitor::read_recording(Path::new(PANIC)).unwrap();
        let panic = recorded
            .into_iter()
            .find(|s| matches!(s.event, Event::Panic { .. }))
            .unwrap()
            .event;
        let shaped = shape(&sequenced(vec![panic]), Some(&root), Limits::default());
        let frames = shaped.events[0]["frames"].as_array().unwrap();
        let snippet = frames[0]["source"].as_str().unwrap();
        assert_eq!(snippet.lines().count(), 7);
        assert!(snippet.contains(">   24 | line 24"));
        assert!(snippet.contains("   21 | line 21"));
        assert!(frames[2].get("source").is_none());
        assert!(shaped
            .text
            .starts_with("PANIC: panicked at src/bin/main.rs:24:9\n"));
        assert!(shaped
            .text
            .contains("frames::explode at src/bin/main.rs:24"));
        assert!(shaped.text.contains("×"));
        assert_eq!(shaped.counts.panics, 1);
        let _ = std::fs::remove_dir_all(&root);

        let mut outside = Sources::new(Some(Path::new("/nowhere")));
        assert_eq!(outside.snippet("/etc/hosts", 1), None);
        let unresolved = Event::Panic {
            message: "boom".into(),
            frames: vec![Frame {
                address: 1,
                function: None,
                file: None,
                line: None,
            }],
        };
        let shaped = shape(&sequenced(vec![unresolved]), None, Limits::default());
        assert!(shaped.text.contains("0x00000001 ??"));
    }
}
