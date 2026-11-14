use crate::board::BoardId;
use crate::boot::BootReason;
use crate::error::Error;
use crate::event::{self, Event, Level, Stamped};
use crate::monitor;
use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const NAME_LIMIT: usize = 80;
const BANNER_WINDOW_MS: u64 = 2_000;

pub fn next_path(board: &BoardId) -> PathBuf {
    paths::sessions()
        .join(board.file_name())
        .join(format!("{}.jsonl", event::now_ms()))
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
}

pub fn details_path(recording: &Path) -> PathBuf {
    recording.with_extension("toml")
}

pub fn read_details(recording: &Path) -> Details {
    std::fs::read_to_string(details_path(recording))
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn write_details(recording: &Path, details: &Details) -> Result<(), Error> {
    let path = details_path(recording);
    let failed = |source| Error::WriteFailed {
        path: path.display().to_string(),
        source,
    };
    if *details == Details::default() {
        return match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(error)),
            Ok(()) | Err(_) => Ok(()),
        };
    }
    let text = toml::to_string(details).map_err(|e| Error::CommandFailed(e.to_string()))?;
    let staged = path.with_extension("toml.new");
    std::fs::write(&staged, text).map_err(failed)?;
    std::fs::rename(&staged, &path).map_err(failed)
}

pub fn clean_name(name: &str) -> Option<String> {
    let joined = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = joined.chars().take(NAME_LIMIT).collect();
    let cut = cut.trim().to_string();
    (!cut.is_empty()).then_some(cut)
}

pub fn rename(recording: &Path, name: Option<&str>) -> Result<Details, Error> {
    let mut details = read_details(recording);
    details.name = name.and_then(clean_name);
    write_details(recording, &details)?;
    Ok(details)
}

pub fn delete(recording: &Path) -> Result<(), Error> {
    let failed = |path: &Path, source| Error::DeleteFailed {
        path: path.display().to_string(),
        source,
    };
    for path in [recording.to_path_buf(), details_path(recording)] {
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(failed(&path, error))
            }
            Ok(()) | Err(_) => {}
        }
    }
    if let Some(folder) = recording.parent() {
        let empty = std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none());
        if empty {
            let _ = std::fs::remove_dir(folder);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub path: PathBuf,
    pub folder: String,
    pub started: Option<u64>,
    pub modified: Option<u64>,
    pub bytes: u64,
    pub details: Details,
}

impl Saved {
    pub fn when(&self) -> Option<u64> {
        self.started.or(self.modified)
    }
}

pub fn saved() -> Vec<Saved> {
    saved_in(&paths::sessions())
}

pub fn saved_in(root: &Path) -> Vec<Saved> {
    let mut found = Vec::new();
    let Ok(folders) = std::fs::read_dir(root) else {
        return found;
    };
    for folder in folders.flatten().filter(|entry| entry.path().is_dir()) {
        let name = folder.file_name().to_string_lossy().into_owned();
        let Ok(files) = std::fs::read_dir(folder.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(meta) = file.metadata() else {
                continue;
            };
            if meta.len() == 0 {
                continue;
            }
            let started = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse().ok());
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|since| u64::try_from(since.as_millis()).ok());
            let details = read_details(&path);
            found.push(Saved {
                path,
                folder: name.clone(),
                started,
                modified,
                bytes: meta.len(),
                details,
            });
        }
    }
    found.sort_by(|a, b| b.when().cmp(&a.when()).then_with(|| a.path.cmp(&b.path)));
    found
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keep {
    pub age: Option<Duration>,
    pub bytes: Option<u64>,
}

pub fn prune(keep: Keep, protect: &[PathBuf]) -> Vec<PathBuf> {
    prune_in(&paths::sessions(), keep, event::now_ms(), protect)
}

pub fn prune_in(root: &Path, keep: Keep, now: u64, protect: &[PathBuf]) -> Vec<PathBuf> {
    if keep == Keep::default() {
        return Vec::new();
    }
    let files = saved_in(root);
    let mut total: u64 = files.iter().map(|file| file.bytes).sum();
    let oldest = keep
        .age
        .and_then(|age| u64::try_from(age.as_millis()).ok())
        .map(|age| now.saturating_sub(age));
    let mut deleted = Vec::new();
    for file in files.iter().rev() {
        if file.details.name.is_some() || protect.contains(&file.path) {
            continue;
        }
        let expired = oldest.is_some_and(|oldest| file.when().is_some_and(|when| when < oldest));
        let over = keep.bytes.is_some_and(|limit| total > limit);
        if (expired || over) && delete(&file.path).is_ok() {
            total = total.saturating_sub(file.bytes);
            deleted.push(file.path.clone());
        }
    }
    deleted
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MomentKind {
    Boot { reason: Option<BootReason> },
    Panic { message: String },
    Exception { kind: String },
    Unplugged,
}

impl MomentKind {
    pub fn is_crash(&self) -> bool {
        match self {
            MomentKind::Panic { .. } | MomentKind::Exception { .. } => true,
            MomentKind::Boot { .. } | MomentKind::Unplugged => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment {
    pub index: usize,
    pub ts: u64,
    pub kind: MomentKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub started: Option<u64>,
    pub ended: Option<u64>,
    pub events: usize,
    pub lines: usize,
    pub warnings: usize,
    pub errors: usize,
    pub moments: Vec<Moment>,
}

impl Summary {
    pub fn duration_ms(&self) -> u64 {
        match (self.started, self.ended) {
            (Some(started), Some(ended)) => ended.saturating_sub(started),
            _ => 0,
        }
    }

    pub fn boots(&self) -> usize {
        self.count(|kind| matches!(kind, MomentKind::Boot { .. }))
    }

    pub fn panics(&self) -> usize {
        self.count(|kind| matches!(kind, MomentKind::Panic { .. }))
    }

    pub fn exceptions(&self) -> usize {
        self.count(|kind| matches!(kind, MomentKind::Exception { .. }))
    }

    pub fn reasons(&self) -> Vec<BootReason> {
        self.moments
            .iter()
            .filter_map(|moment| match moment.kind {
                MomentKind::Boot { reason } => reason,
                MomentKind::Panic { .. } | MomentKind::Exception { .. } | MomentKind::Unplugged => {
                    None
                }
            })
            .collect()
    }

    pub fn count(&self, kind: impl Fn(&MomentKind) -> bool) -> usize {
        self.moments
            .iter()
            .filter(|moment| kind(&moment.kind))
            .count()
    }
}

pub fn summarize(events: &[Stamped]) -> Summary {
    let mut summary = Summary::default();
    let mut banner: Option<usize> = None;
    let mut index = 0;
    for stamped in events {
        if matches!(stamped.event, Event::Bytes { .. }) {
            continue;
        }
        summary.started.get_or_insert(stamped.ts);
        summary.ended = Some(stamped.ts);
        summary.events += 1;
        let moment = |kind| Moment {
            index,
            ts: stamped.ts,
            kind,
        };
        match &stamped.event {
            Event::Line { text, level, .. } => {
                summary.lines += 1;
                match level.or_else(|| Level::of_text(text)) {
                    Some(Level::Warn) => summary.warnings += 1,
                    Some(Level::Error) => summary.errors += 1,
                    Some(Level::Trace | Level::Debug | Level::Info) | None => {}
                }
            }
            Event::Reset | Event::Reconnected { .. } => {
                banner = Some(summary.moments.len());
                summary
                    .moments
                    .push(moment(MomentKind::Boot { reason: None }));
            }
            Event::Boot { reason, .. } => {
                let opened = banner.take().and_then(|at| summary.moments.get_mut(at));
                match opened {
                    Some(open)
                        if stamped.ts.saturating_sub(open.ts) <= BANNER_WINDOW_MS
                            && matches!(open.kind, MomentKind::Boot { reason: None }) =>
                    {
                        open.kind = MomentKind::Boot {
                            reason: Some(*reason),
                        };
                    }
                    Some(_) | None => summary.moments.push(moment(MomentKind::Boot {
                        reason: Some(*reason),
                    })),
                }
            }
            Event::Panic { message, .. } => summary.moments.push(moment(MomentKind::Panic {
                message: message.clone(),
            })),
            Event::Exception { kind, .. } => {
                summary
                    .moments
                    .push(moment(MomentKind::Exception { kind: kind.clone() }));
            }
            Event::Detached { .. } => summary.moments.push(moment(MomentKind::Unplugged)),
            Event::Warning { .. }
            | Event::Bytes { .. }
            | Event::Diagnostic(_)
            | Event::Size(_)
            | Event::Expected { .. }
            | Event::Rejected { .. }
            | Event::Matched { .. }
            | Event::Timeout { .. }
            | Event::Done
            | Event::Attached { .. }
            | Event::Flashing { .. }
            | Event::Flashed { .. } => {}
        }
        index += 1;
    }
    summary
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub events: Vec<Stamped>,
    pub summary: Summary,
}

pub fn open(recording: &Path) -> Result<Opened, Error> {
    let events: Vec<Stamped> = monitor::read_recording(recording)?
        .into_iter()
        .filter(|stamped| !matches!(stamped.event, Event::Bytes { .. }))
        .collect();
    let summary = summarize(&events);
    Ok(Opened { events, summary })
}

pub fn summary(recording: &Path) -> Result<Summary, Error> {
    open(recording).map(|opened| opened.summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANIC: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/recording-c6-panic.jsonl"
    );
    const WATCHDOG: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/recording-c6-watchdog.jsonl"
    );

    fn scratch(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("espx-recording-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn stamped(ts: u64, event: Event) -> Stamped {
        Stamped { ts, event }
    }

    #[test]
    fn saved_lists_each_boards_recordings_newest_first() {
        let root = scratch("saved");
        let board = root.join("58_8C_81_53_AD_2C");
        std::fs::create_dir_all(&board).unwrap();
        std::fs::write(board.join("1000.jsonl"), "{}\n").unwrap();
        std::fs::write(board.join("2000.jsonl"), "{}\n{}\n").unwrap();
        std::fs::write(board.join("2000.toml"), "name = \"blink\"\n").unwrap();
        std::fs::write(board.join("notes.txt"), "not a recording").unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        std::fs::write(root.join("other").join("1500.jsonl"), "{}\n").unwrap();
        std::fs::write(root.join("other").join("1600.jsonl"), "").unwrap();
        let files = saved_in(&root);
        let started: Vec<Option<u64>> = files.iter().map(|file| file.started).collect();
        assert_eq!(started, [Some(2000), Some(1500), Some(1000)]);
        assert_eq!(files[0].folder, "58_8C_81_53_AD_2C");
        assert_eq!(files[0].bytes, 6);
        assert_eq!(files[0].details.name.as_deref(), Some("blink"));
        assert_eq!(files[1].details, Details::default());
        assert!(saved_in(&root.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_name_is_kept_beside_the_recording_and_cleared_with_nothing() {
        let root = scratch("rename");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("1000.jsonl");
        std::fs::write(&path, "{}\n").unwrap();
        write_details(
            &path,
            &Details {
                board: Some("ESP32-S3-DevKitC-1".to_string()),
                ..Details::default()
            },
        )
        .unwrap();
        let named = rename(&path, Some("  boot   loop\nafter OTA ")).unwrap();
        assert_eq!(named.name.as_deref(), Some("boot loop after OTA"));
        assert_eq!(
            read_details(&path).board.as_deref(),
            Some("ESP32-S3-DevKitC-1")
        );
        let long = "x".repeat(NAME_LIMIT + 10);
        assert_eq!(
            rename(&path, Some(&long))
                .unwrap()
                .name
                .map(|name| name.len()),
            Some(NAME_LIMIT)
        );
        assert_eq!(rename(&path, Some("   ")).unwrap().name, None);
        rename(&path, None).unwrap();
        write_details(&path, &Details::default()).unwrap();
        assert!(!details_path(&path).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_removes_the_recording_its_details_and_an_empty_folder() {
        let root = scratch("delete");
        let board = root.join("board");
        std::fs::create_dir_all(&board).unwrap();
        let first = board.join("1000.jsonl");
        let second = board.join("2000.jsonl");
        std::fs::write(&first, "{}\n").unwrap();
        std::fs::write(&second, "{}\n").unwrap();
        rename(&first, Some("keep me")).unwrap();
        delete(&first).unwrap();
        assert!(!first.exists() && !details_path(&first).exists());
        assert!(board.exists());
        delete(&second).unwrap();
        assert!(!board.exists());
        delete(&second).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_deletes_old_and_oversized_recordings_but_never_named_or_protected_ones() {
        let root = scratch("prune");
        let board = root.join("board");
        std::fs::create_dir_all(&board).unwrap();
        let day = 86_400_000;
        let now = 100 * day;
        let file = |ts: u64, bytes: usize| {
            let path = board.join(format!("{ts}.jsonl"));
            std::fs::write(&path, "x".repeat(bytes)).unwrap();
            path
        };
        let ancient = file(now - 40 * day, 10);
        let named = file(now - 50 * day, 10);
        rename(&named, Some("the one with the panic")).unwrap();
        let old = file(now - 3 * day, 100);
        let recent = file(now - day, 100);
        let live = file(now - 60 * day, 10);
        assert!(prune_in(&root, Keep::default(), now, &[]).is_empty());
        let deleted = prune_in(
            &root,
            Keep {
                age: Some(Duration::from_millis(30 * day)),
                bytes: None,
            },
            now,
            std::slice::from_ref(&live),
        );
        assert_eq!(deleted, [ancient]);
        let deleted = prune_in(
            &root,
            Keep {
                age: None,
                bytes: Some(150),
            },
            now,
            std::slice::from_ref(&live),
        );
        assert_eq!(deleted, [old]);
        assert!(named.exists() && recent.exists() && live.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_summary_counts_boots_with_their_reasons_and_crashes() {
        let opened = open(Path::new(PANIC)).unwrap();
        let summary = &opened.summary;
        assert!(!opened
            .events
            .iter()
            .any(|stamped| matches!(stamped.event, Event::Bytes { .. })));
        assert_eq!(summary.events, opened.events.len());
        assert_eq!(summary.panics(), 1);
        assert!(summary.boots() >= 1);
        assert!(summary.duration_ms() > 0);
        let panic = summary
            .moments
            .iter()
            .find(|moment| moment.kind.is_crash())
            .unwrap();
        assert!(matches!(
            opened.events[panic.index].event,
            Event::Panic { .. }
        ));
        let watchdog = summary_of(WATCHDOG);
        assert_eq!(watchdog.reasons(), [BootReason::Usb, BootReason::Watchdog]);
        assert_eq!(watchdog.boots(), 2);
    }

    fn summary_of(path: &str) -> Summary {
        summary(Path::new(path)).unwrap()
    }

    #[test]
    fn a_boot_banner_belongs_to_the_reset_before_it_only_when_it_follows_soon() {
        let usb = Event::Boot {
            reason: BootReason::Usb,
            code: Some(0x15),
            raw: "rst:0x15 (USB_UART_HPSYS)".to_string(),
        };
        let software = Event::Boot {
            reason: BootReason::Software,
            code: Some(0xc),
            raw: "rst:0xc (SW_CPU)".to_string(),
        };
        let events = [
            stamped(1_000, Event::Reset),
            stamped(1_000, Event::bytes(b"ESP-ROM")),
            stamped(1_100, Event::line("ESP-ROM:esp32c6")),
            stamped(1_120, usb),
            stamped(1_500, Event::line("WARN - careful")),
            stamped(9_000, Event::Reset),
            stamped(20_000, software),
            stamped(
                21_000,
                Event::Detached {
                    path: "/dev/cu.usbmodem101".to_string(),
                },
            ),
        ];
        let summary = summarize(&events);
        let kinds: Vec<(usize, MomentKind)> = summary
            .moments
            .iter()
            .map(|moment| (moment.index, moment.kind.clone()))
            .collect();
        assert_eq!(
            kinds,
            [
                (
                    0,
                    MomentKind::Boot {
                        reason: Some(BootReason::Usb)
                    }
                ),
                (4, MomentKind::Boot { reason: None }),
                (
                    5,
                    MomentKind::Boot {
                        reason: Some(BootReason::Software)
                    }
                ),
                (6, MomentKind::Unplugged),
            ]
        );
        assert_eq!(summary.events, 7);
        assert_eq!((summary.lines, summary.warnings), (2, 1));
        assert_eq!(summary.duration_ms(), 20_000);
    }
}
