use crate::board::BoardId;
use crate::cargo::Project;
use crate::error::Error;
use crate::espflash::FlashOutput;
use crate::event::Event;
use crate::hub::{self, FlashOptions, Handle, MonitorOptions};
use crate::monitor::Session;
use crate::recover::{self, NeedsHuman};
use regex_lite::Regex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type EventSink<'a> = &'a mut dyn FnMut(&Event) -> Result<(), Error>;

#[derive(Debug, Default)]
pub struct Watch {
    pub expect: Vec<Regex>,
    pub reject: Vec<Regex>,
    pub timeout: Option<Duration>,
    pub cancel: Option<Arc<AtomicBool>>,
}

fn compile(pattern: &str) -> Result<Regex, Error> {
    Regex::new(pattern).map_err(|e| Error::BadPattern {
        pattern: pattern.to_string(),
        message: e.to_string(),
    })
}

impl Watch {
    pub fn new(until: Option<&str>, timeout: Option<&str>) -> Result<Watch, Error> {
        let expect: Vec<String> = until.map(str::to_string).into_iter().collect();
        Watch::script(&expect, &[], timeout)
    }

    pub fn script(
        expect: &[String],
        reject: &[String],
        timeout: Option<&str>,
    ) -> Result<Watch, Error> {
        let timeout = timeout
            .map(|text| parse_duration(text).ok_or_else(|| Error::BadDuration(text.to_string())))
            .transpose()?;
        Ok(Watch {
            expect: expect
                .iter()
                .map(|p| compile(p))
                .collect::<Result<_, _>>()?,
            reject: reject
                .iter()
                .map(|p| compile(p))
                .collect::<Result<_, _>>()?,
            timeout,
            cancel: None,
        })
    }

    pub fn active(&self) -> bool {
        !self.expect.is_empty() || !self.reject.is_empty() || self.timeout.is_some()
    }

    pub fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    pub fn describe(&self) -> String {
        let quoted = |list: &[Regex], joiner: &str| {
            list.iter()
                .map(|re| format!("`{}`", re.as_str()))
                .collect::<Vec<_>>()
                .join(joiner)
        };
        let mut parts = Vec::new();
        match self.expect.len() {
            0 => {}
            1 => parts.push(format!("until {}", quoted(&self.expect, ""))),
            _ => parts.push(format!("expecting {}", quoted(&self.expect, " then "))),
        }
        if !self.reject.is_empty() {
            parts.push(format!("rejecting {}", quoted(&self.reject, ", ")));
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
    hub: &Arc<Handle>,
    board: &BoardId,
    options: MonitorOptions,
) -> Result<Session, Error> {
    let reset = options.reset;
    let attached = hub.attach(board, options)?;
    if attached.joined && reset {
        hub.reset(board, None)?;
    }
    Ok(hub::stream(hub, attached.session, attached.start))
}

pub fn flash_and_open(
    hub: &Arc<Handle>,
    board: &BoardId,
    project: &Project,
    flash: &FlashOptions,
    sink: &mut dyn FnMut(FlashOutput),
    retrying: &mut dyn FnMut(),
    needs: &mut Option<NeedsHuman>,
) -> Result<Session, Error> {
    let attached = hub.attach(
        board,
        MonitorOptions {
            reset: false,
            ..MonitorOptions::default()
        },
    )?;
    let from = hub.end(attached.session)?;
    flash_retrying(hub, board, project, flash, sink, retrying, needs)?;
    Ok(hub::stream(hub, attached.session, from))
}

pub fn flash_retrying(
    hub: &Handle,
    board: &BoardId,
    project: &Project,
    flash: &FlashOptions,
    sink: &mut dyn FnMut(FlashOutput),
    retrying: &mut dyn FnMut(),
    needs: &mut Option<NeedsHuman>,
) -> Result<(), Error> {
    let flashed = recover::flash_with_retry(
        flash.baud,
        || {
            retrying();
            true
        },
        |baud, lines| {
            hub.flash(
                board,
                project,
                FlashOptions {
                    baud,
                    ..flash.clone()
                },
                &mut |output| {
                    if let FlashOutput::Line(line) = output {
                        lines.push(line.to_string());
                    }
                    sink(output);
                },
            )
        },
    );
    *needs = flashed.needs_human();
    flashed.result
}

pub fn observe(session: Session, watch: &Watch, sink: EventSink) -> Result<Event, Error> {
    let started = Instant::now();
    let deadline = watch.timeout.map(|timeout| started + timeout);
    let tick = Duration::from_millis(200);
    let mut next = 0;
    let pending = |next: usize| watch.expect.get(next).map(|re| re.as_str().to_string());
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
                if let Some(reject) = watch.reject.iter().find(|re| re.is_match(text)) {
                    let _ = session.stop();
                    let pattern = reject.as_str().to_string();
                    sink(&Event::Rejected {
                        pattern: pattern.clone(),
                    })?;
                    return Err(Error::Rejected {
                        pattern,
                        line: text.clone(),
                    });
                }
                let Some(expect) = watch.expect.get(next).filter(|re| re.is_match(text)) else {
                    continue;
                };
                let pattern = expect.as_str().to_string();
                sink(&Event::Expected {
                    pattern: pattern.clone(),
                    index: next,
                })?;
                next += 1;
                if next == watch.expect.len() {
                    let _ = session.stop();
                    let matched = Event::Matched { pattern };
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
                        pattern: pending(next),
                    });
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                session.finish()?;
                if let Some(pattern) = pending(next) {
                    return Err(Error::MonitorClosed(pattern));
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
    use crate::monitor;
    use std::path::Path;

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

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn expectations_match_in_order() {
        let watch = Watch::script(
            &strings(&["ESP-ROM", "boot: Loaded app", "Hello world!"]),
            &[],
            Some("10s"),
        )
        .unwrap();
        assert_eq!(
            watch.describe(),
            "expecting `ESP-ROM` then `boot: Loaded app` then `Hello world!` for at most 10s"
        );
        let mut seen = Vec::new();
        let ended = observe(replay(), &watch, &mut |event| {
            seen.push(event.clone());
            Ok(())
        })
        .unwrap();
        assert!(matches!(&ended, Event::Matched { pattern } if pattern == "Hello world!"));
        let expected: Vec<(String, usize)> = seen
            .iter()
            .filter_map(|e| match e {
                Event::Expected { pattern, index } => Some((pattern.clone(), *index)),
                _ => None,
            })
            .collect();
        assert_eq!(
            expected,
            [
                ("ESP-ROM".to_string(), 0),
                ("boot: Loaded app".to_string(), 1),
                ("Hello world!".to_string(), 2)
            ]
        );
    }

    #[test]
    fn an_expectation_out_of_order_never_matches() {
        let watch = Watch::script(&strings(&["Hello world!", "ESP-ROM"]), &[], None).unwrap();
        assert!(matches!(
            observe(replay(), &watch, &mut |_| Ok(())),
            Err(Error::MonitorClosed(pattern)) if pattern == "ESP-ROM"
        ));
    }

    #[test]
    fn a_rejected_line_fails_at_once() {
        let watch = Watch::script(
            &strings(&["Hello world!"]),
            &strings(&["boot: ESP-IDF"]),
            None,
        )
        .unwrap();
        assert!(watch.active());
        assert_eq!(
            watch.describe(),
            "until `Hello world!` rejecting `boot: ESP-IDF`"
        );
        let mut seen = Vec::new();
        let result = observe(replay(), &watch, &mut |event| {
            seen.push(event.clone());
            Ok(())
        });
        let Err(Error::Rejected { pattern, line }) = result else {
            panic!("not rejected: {result:?}");
        };
        assert_eq!(pattern, "boot: ESP-IDF");
        assert!(line.contains("2nd stage bootloader"));
        assert!(
            matches!(seen.last(), Some(Event::Rejected { pattern }) if pattern == "boot: ESP-IDF")
        );
        assert!(!seen.iter().any(|e| matches!(e, Event::Expected { .. })));
        assert!(Watch::script(&[], &strings(&["x"]), None).unwrap().active());
        assert!(matches!(
            Watch::script(&[], &strings(&["("]), None),
            Err(Error::BadPattern { .. })
        ));
    }

    #[test]
    fn a_watchdog_reset_can_be_rejected() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/recording-c6-watchdog.jsonl");
        let watch =
            Watch::script(&strings(&["never printed"]), &strings(&[r"rst:0x7 "]), None).unwrap();
        let result = observe(monitor::replay(&path, true).unwrap(), &watch, &mut |_| {
            Ok(())
        });
        assert!(
            matches!(result, Err(Error::Rejected { line, .. }) if line.starts_with("rst:0x7 (TG0_WDT_HPSYS)"))
        );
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
            expect: vec![Regex::new("x").unwrap()],
            timeout: Some(Duration::from_millis(300)),
            ..Watch::default()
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
