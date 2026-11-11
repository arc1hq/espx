use crate::cargo::Project;
use crate::error::Error;
use crate::event::Event;
use crate::monitor::{self, Options, Session};
use regex_lite::Regex;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type EventSink<'a> = &'a mut dyn FnMut(&Event) -> Result<(), Error>;

#[derive(Debug, Default)]
pub struct Watch {
    pub until: Option<Regex>,
    pub timeout: Option<Duration>,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Watch {
    pub fn new(until: Option<&str>, timeout: Option<&str>) -> Result<Watch, Error> {
        let until = until
            .map(|pattern| {
                Regex::new(pattern).map_err(|e| Error::BadPattern {
                    pattern: pattern.to_string(),
                    message: e.to_string(),
                })
            })
            .transpose()?;
        let timeout = timeout
            .map(|text| parse_duration(text).ok_or_else(|| Error::BadDuration(text.to_string())))
            .transpose()?;
        Ok(Watch {
            until,
            timeout,
            cancel: None,
        })
    }

    pub fn active(&self) -> bool {
        self.until.is_some() || self.timeout.is_some()
    }

    pub fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(until) = &self.until {
            parts.push(format!("until `{}`", until.as_str()));
        }
        if let Some(timeout) = self.timeout {
            parts.push(format!("for at most {}", describe_duration(timeout)));
        }
        parts.join(" ")
    }
}

pub fn parse_duration(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (number, unit) = match text.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((i, _)) => text.split_at(i),
        None => (text, "s"),
    };
    let value: u64 = number.parse().ok().filter(|v| *v > 0)?;
    let seconds = match unit.trim() {
        "s" => value,
        "m" => value.checked_mul(60)?,
        "h" => value.checked_mul(3600)?,
        _ => return None,
    };
    Some(Duration::from_secs(seconds))
}

pub fn describe_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs.is_multiple_of(3600) {
        format!("{}h", secs / 3600)
    } else if secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

pub fn open_board(
    project: Option<&Project>,
    port: &str,
    baud: Option<u32>,
    record: Option<&Path>,
) -> Result<Session, Error> {
    let elf = project.and_then(Project::release_binary);
    monitor::open(&Options {
        port,
        baud,
        elf: elf.as_deref(),
        defmt: project.is_some_and(|project| project.defmt),
        root: project.map(|project| project.dir.as_path()),
        record,
        reset: true,
    })
}

pub fn observe(session: Session, watch: &Watch, sink: EventSink) -> Result<Event, Error> {
    let started = Instant::now();
    let deadline = watch.timeout.map(|timeout| started + timeout);
    let tick = Duration::from_millis(200);
    loop {
        if watch.cancelled() {
            let _ = session.stop();
            return Err(Error::Interrupted);
        }
        let wait = deadline.map_or(tick, |d| {
            d.saturating_duration_since(Instant::now()).min(tick)
        });
        match session.events.recv_timeout(wait) {
            Ok(event) => {
                if let Err(e) = sink(&event) {
                    let _ = session.stop();
                    return Err(e);
                }
                let Event::Line { text, .. } = &event else {
                    continue;
                };
                if let Some(until) = watch.until.as_ref().filter(|re| re.is_match(text)) {
                    let _ = session.stop();
                    let matched = Event::Matched {
                        pattern: until.as_str().to_string(),
                    };
                    sink(&matched)?;
                    return Ok(matched);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    let _ = session.stop();
                    let after = started.elapsed();
                    sink(&Event::Timeout {
                        after_ms: u64::try_from(after.as_millis()).unwrap_or(u64::MAX),
                    })?;
                    return Err(Error::Timeout {
                        after: describe_duration(watch.timeout.unwrap_or(after)),
                        pattern: watch.until.as_ref().map(|re| re.as_str().to_string()),
                    });
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                session.finish()?;
                if let Some(until) = &watch.until {
                    return Err(Error::MonitorClosed(until.as_str().to_string()));
                }
                sink(&Event::Done)?;
                return Ok(Event::Done);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDING: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/recording-c6-hello.jsonl"
    );

    fn replay() -> Session {
        monitor::replay(Path::new(RECORDING), true).unwrap()
    }

    fn slow(dir_name: &str, gap_ms: u64) -> (std::path::PathBuf, Session) {
        let dir = std::env::temp_dir().join(format!("espx-{dir_name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("slow.jsonl");
        std::fs::write(
            &path,
            format!(
                "{{\"ts\":1000,\"event\":\"line\",\"text\":\"first\"}}\n\
                 {{\"ts\":{},\"event\":\"line\",\"text\":\"x marks the spot\"}}\n",
                1000 + gap_ms
            ),
        )
        .unwrap();
        let session = monitor::replay(&path, false).unwrap();
        (dir, session)
    }

    #[test]
    fn durations_take_seconds_minutes_and_hours() {
        assert_eq!(parse_duration("30s"), Some(Duration::from_secs(30)));
        assert_eq!(parse_duration("2m"), Some(Duration::from_secs(120)));
        assert_eq!(parse_duration("1h"), Some(Duration::from_secs(3600)));
        assert_eq!(parse_duration("45"), Some(Duration::from_secs(45)));
        assert_eq!(parse_duration("0s"), None);
        assert_eq!(parse_duration("2.5s"), None);
        assert_eq!(parse_duration("2 min"), None);
        assert_eq!(parse_duration(""), None);
        assert_eq!(describe_duration(Duration::from_secs(90)), "90s");
        assert_eq!(describe_duration(Duration::from_secs(120)), "2m");
        assert_eq!(describe_duration(Duration::from_secs(7200)), "2h");
    }

    #[test]
    fn a_bad_pattern_or_duration_names_the_flag() {
        assert!(matches!(
            Watch::new(Some("("), None),
            Err(Error::BadPattern { .. })
        ));
        assert!(matches!(
            Watch::new(None, Some("soon")),
            Err(Error::BadDuration(_))
        ));
        let watch = Watch::new(Some("Hello"), Some("1m")).unwrap();
        assert!(watch.active());
        assert!(!watch.cancelled());
        assert_eq!(watch.describe(), "until `Hello` for at most 1m");
        assert!(!Watch::new(None, None).unwrap().active());
    }

    #[test]
    fn a_matching_line_stops_the_monitor() {
        let watch = Watch::new(Some(r"Hello world!"), Some("10s")).unwrap();
        let mut seen = Vec::new();
        let ended = observe(replay(), &watch, &mut |event| {
            seen.push(event.clone());
            Ok(())
        })
        .unwrap();
        assert!(matches!(&ended, Event::Matched { pattern } if pattern == "Hello world!"));
        assert_eq!(seen.last(), Some(&ended));
        assert!(seen.iter().any(
            |event| matches!(event, Event::Line { text, .. } if text.contains("Hello world!"))
        ));
        assert_eq!(seen.first(), Some(&Event::Reset));
    }

    #[test]
    fn a_failing_sink_stops_the_monitor() {
        let watch = Watch::new(None, Some("10s")).unwrap();
        let mut count = 0;
        let started = Instant::now();
        let result = observe(replay(), &watch, &mut |_| {
            count += 1;
            if count == 3 {
                Err(Error::Interrupted)
            } else {
                Ok(())
            }
        });
        assert!(matches!(result, Err(Error::Interrupted)));
        assert_eq!(count, 3);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn end_of_output_without_a_match_is_an_error() {
        let watch = Watch::new(Some("never printed"), None).unwrap();
        assert!(matches!(
            observe(replay(), &watch, &mut |_| Ok(())),
            Err(Error::MonitorClosed(pattern)) if pattern == "never printed"
        ));
        let plain = Watch::new(None, None).unwrap();
        assert_eq!(
            observe(replay(), &plain, &mut |_| Ok(())).unwrap(),
            Event::Done
        );
    }

    #[test]
    fn the_deadline_stops_a_quiet_session() {
        let watch = Watch {
            until: Some(Regex::new("x").unwrap()),
            timeout: Some(Duration::from_millis(300)),
            cancel: None,
        };
        let (dir, session) = slow("deadline", 30_000);
        let started = Instant::now();
        assert!(matches!(
            observe(session, &watch, &mut |_| Ok(())),
            Err(Error::Timeout { pattern: Some(p), .. }) if p == "x"
        ));
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_watch_stops_a_quiet_session() {
        let cancel = Arc::new(AtomicBool::new(false));
        let watch = Watch {
            cancel: Some(Arc::clone(&cancel)),
            ..Watch::default()
        };
        let (dir, session) = slow("cancel", 30_000);
        let flag = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        assert!(matches!(
            observe(session, &watch, &mut |_| Ok(())),
            Err(Error::Interrupted)
        ));
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
