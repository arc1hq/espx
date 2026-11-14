use crate::error::Error;
use crate::event::{self, Event, Level};
use regex_lite::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(transparent)]
pub struct SessionId(pub u64);

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(transparent)]
pub struct Cursor(pub u64);

impl Cursor {
    pub const START: Cursor = Cursor(0);
    pub const END: Cursor = Cursor(u64::MAX);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Sequenced {
    pub seq: u64,
    pub ts: u64,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Batch {
    pub events: Vec<Sequenced>,
    pub next: Cursor,
    pub dropped: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub min_level: Option<Level>,
    pub module: Option<String>,
    pub pattern: Option<Regex>,
    pub since_boot: bool,
}

impl Filter {
    pub fn matches(&self, event: &Event) -> bool {
        let Event::Line {
            text,
            level,
            module,
            ..
        } = event
        else {
            return true;
        };
        self.min_level.is_none_or(|min| {
            level
                .or_else(|| Level::of_text(text))
                .is_none_or(|level| level >= min)
        }) && self.module.as_deref().is_none_or(|wanted| {
            module
                .as_deref()
                .is_some_and(|module| module.starts_with(wanted))
        }) && self.pattern.as_ref().is_none_or(|re| re.is_match(text))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub events: usize,
    pub bytes: usize,
}

pub const LIMITS: Limits = Limits {
    events: 50_000,
    bytes: 8 << 20,
};

struct State {
    events: VecDeque<(Sequenced, usize)>,
    first: u64,
    next: u64,
    bytes: usize,
    boot: u64,
    banner_pending: bool,
    session: Option<SessionId>,
}

pub struct Ring {
    limits: Limits,
    state: Mutex<State>,
    changed: Condvar,
}

impl Ring {
    pub fn new(limits: Limits) -> Ring {
        Ring {
            limits,
            state: Mutex::new(State {
                events: VecDeque::new(),
                first: 0,
                next: 0,
                bytes: 0,
                boot: 0,
                banner_pending: false,
                session: None,
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(&self, session: SessionId) {
        self.lock().session = Some(session);
        self.changed.notify_all();
    }

    pub fn close(&self) {
        self.lock().session = None;
        self.changed.notify_all();
    }

    pub fn last_boot(&self) -> Option<Sequenced> {
        self.lock()
            .events
            .iter()
            .rev()
            .map(|(item, _)| item)
            .find(|item| matches!(item.event, Event::Boot { .. }))
            .cloned()
    }

    pub fn since_boot(&self) -> Vec<Sequenced> {
        let state = self.lock();
        let boot = state.boot;
        state
            .events
            .iter()
            .map(|(item, _)| item)
            .filter(|item| item.seq >= boot)
            .cloned()
            .collect()
    }

    pub fn end(&self) -> Cursor {
        Cursor(self.lock().next)
    }

    pub fn push(&self, event: Event) -> u64 {
        let weight = serde_json::to_string(&event).map_or(64, |text| text.len());
        let mut state = self.lock();
        let seq = state.next;
        state.next += 1;
        if matches!(event, Event::Boot { .. }) {
            if !state.banner_pending {
                state.boot = seq;
            }
            state.banner_pending = false;
        } else if event.is_boot() {
            state.boot = seq;
            state.banner_pending = true;
        }
        state.events.push_back((
            Sequenced {
                seq,
                ts: event::now_ms(),
                event,
            },
            weight,
        ));
        state.bytes += weight;
        while state.events.len() > self.limits.events
            || (state.bytes > self.limits.bytes && state.events.len() > 1)
        {
            let Some((_, weight)) = state.events.pop_front() else {
                break;
            };
            state.bytes -= weight;
            state.first += 1;
        }
        drop(state);
        self.changed.notify_all();
        seq
    }

    pub fn read(
        &self,
        session: SessionId,
        cursor: Cursor,
        max: usize,
        wait: Duration,
        filter: &Filter,
    ) -> Result<Batch, Error> {
        let deadline = Instant::now().checked_add(wait);
        let mut state = self.lock();
        let mut at = cursor.0;
        let mut dropped = 0;
        loop {
            if state.session != Some(session) {
                return Err(Error::SessionClosed(session.0));
            }
            at = at.min(state.next);
            if at < state.first {
                dropped += state.first - at;
                at = state.first;
            }
            if filter.since_boot {
                at = at.max(state.boot);
            }
            let mut events = Vec::new();
            if max > 0 {
                let skip = usize::try_from(at - state.first).unwrap_or(usize::MAX);
                for (item, _) in state.events.iter().skip(skip) {
                    if events.len() == max {
                        break;
                    }
                    at = item.seq + 1;
                    if filter.matches(&item.event) {
                        events.push(item.clone());
                    }
                }
            }
            let now = Instant::now();
            let left = deadline.map(|deadline| deadline.saturating_duration_since(now));
            if !events.is_empty() || max == 0 || left.is_some_and(|left| left.is_zero()) {
                return Ok(Batch {
                    events,
                    next: Cursor(at),
                    dropped,
                });
            }
            state = match left {
                Some(left) => {
                    self.changed
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const NOW: Duration = Duration::ZERO;

    fn ring(events: usize) -> Ring {
        let ring = Ring::new(Limits {
            events,
            bytes: 1 << 20,
        });
        ring.open(SessionId(1));
        ring
    }

    fn texts(batch: &Batch) -> Vec<String> {
        batch
            .events
            .iter()
            .filter_map(|item| match &item.event {
                Event::Line { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn line(text: &str, level: Option<Level>, module: Option<&str>) -> Event {
        Event::Line {
            text: text.to_string(),
            level,
            module: module.map(str::to_string),
            location: None,
        }
    }

    #[test]
    fn readers_page_through_with_their_own_cursors() {
        let ring = ring(100);
        for i in 0..5 {
            ring.push(Event::line(format!("line {i}")));
        }
        let all = Filter::default();
        let first = ring
            .read(SessionId(1), Cursor::START, 2, NOW, &all)
            .unwrap();
        assert_eq!(texts(&first), ["line 0", "line 1"]);
        assert_eq!(first.next, Cursor(2));
        let rest = ring.read(SessionId(1), first.next, 10, NOW, &all).unwrap();
        assert_eq!(texts(&rest), ["line 2", "line 3", "line 4"]);
        assert_eq!(rest.next, Cursor(5));
        assert_eq!(rest.events[0].seq, 2);
        let again = ring
            .read(SessionId(1), Cursor::START, 1, NOW, &all)
            .unwrap();
        assert_eq!(texts(&again), ["line 0"]);
        let end = ring.read(SessionId(1), Cursor::END, 0, NOW, &all).unwrap();
        assert!(end.events.is_empty());
        assert_eq!(end.next, ring.end());
        assert_eq!(end.next, Cursor(5));
    }

    #[test]
    fn a_reader_that_falls_behind_is_told_how_much_it_lost() {
        let ring = ring(3);
        for i in 0..10 {
            ring.push(Event::line(format!("line {i}")));
        }
        let batch = ring
            .read(SessionId(1), Cursor(2), 10, NOW, &Filter::default())
            .unwrap();
        assert_eq!(batch.dropped, 5);
        assert_eq!(texts(&batch), ["line 7", "line 8", "line 9"]);
        let bytes = Ring::new(Limits {
            events: 1000,
            bytes: 200,
        });
        bytes.open(SessionId(1));
        for i in 0..50 {
            bytes.push(Event::line(format!("a longer line, number {i}")));
        }
        let batch = bytes
            .read(SessionId(1), Cursor::START, 1000, NOW, &Filter::default())
            .unwrap();
        assert!(batch.dropped > 40, "{}", batch.dropped);
        assert!(batch.events.len() < 10);
        assert_eq!(batch.next, Cursor(50));
    }

    #[test]
    fn filters_apply_to_lines_and_let_everything_else_through() {
        let ring = ring(100);
        ring.push(line("plain", None, None));
        ring.push(line("noise", Some(Level::Debug), Some("app::radio")));
        ring.push(Event::Reset);
        ring.push(line("booted", Some(Level::Info), Some("app::main")));
        ring.push(line("hot", Some(Level::Warn), Some("app::radio")));
        let warn = Filter {
            min_level: Some(Level::Info),
            ..Filter::default()
        };
        let batch = ring
            .read(SessionId(1), Cursor::START, 10, NOW, &warn)
            .unwrap();
        assert_eq!(texts(&batch), ["plain", "booted", "hot"]);
        assert!(batch.events.iter().any(|e| e.event == Event::Reset));
        let radio = Filter {
            module: Some("app::radio".to_string()),
            pattern: Some(Regex::new("^h").unwrap()),
            ..Filter::default()
        };
        let batch = ring
            .read(SessionId(1), Cursor::START, 10, NOW, &radio)
            .unwrap();
        assert_eq!(texts(&batch), ["hot"]);
        let boot = Filter {
            since_boot: true,
            ..Filter::default()
        };
        let batch = ring
            .read(SessionId(1), Cursor::START, 10, NOW, &boot)
            .unwrap();
        assert_eq!(batch.events[0].event, Event::Reset);
        assert_eq!(texts(&batch), ["booted", "hot"]);
        let one = ring
            .read(SessionId(1), Cursor::START, 1, NOW, &radio)
            .unwrap();
        assert_eq!(one.events[0].event, Event::Reset);
        assert_eq!(one.next, Cursor(3));
    }

    #[test]
    fn a_banner_after_a_reset_belongs_to_that_boot() {
        let ring = ring(100);
        let banner = || Event::Boot {
            reason: crate::boot::BootReason::Software,
            code: Some(3),
            raw: "rst:0x3 (LP_SW_HPSYS)".to_string(),
        };
        let boot = Filter {
            since_boot: true,
            ..Filter::default()
        };
        ring.push(Event::line("old"));
        ring.push(Event::Reset);
        ring.push(Event::line("ESP-ROM:esp32c6-20220919"));
        ring.push(banner());
        ring.push(Event::line("first"));
        let batch = ring
            .read(SessionId(1), Cursor::START, 10, NOW, &boot)
            .unwrap();
        assert_eq!(batch.events[0].event, Event::Reset);
        assert_eq!(texts(&batch), ["ESP-ROM:esp32c6-20220919", "first"]);
        ring.push(banner());
        ring.push(Event::line("second"));
        let batch = ring
            .read(SessionId(1), Cursor::START, 10, NOW, &boot)
            .unwrap();
        assert!(matches!(batch.events[0].event, Event::Boot { .. }));
        assert_eq!(texts(&batch), ["second"]);
    }

    #[test]
    fn a_read_waits_for_the_next_event_and_a_closed_session_is_an_error() {
        let ring = Arc::new(ring(100));
        let writer = Arc::clone(&ring);
        let started = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            writer.push(Event::line("late"));
        });
        let batch = ring
            .read(
                SessionId(1),
                Cursor::START,
                10,
                Duration::from_secs(5),
                &Filter::default(),
            )
            .unwrap();
        assert_eq!(texts(&batch), ["late"]);
        assert!(started.elapsed() >= Duration::from_millis(90));
        assert!(started.elapsed() < Duration::from_secs(4));
        let quiet = ring
            .read(
                SessionId(1),
                batch.next,
                10,
                Duration::from_millis(50),
                &Filter::default(),
            )
            .unwrap();
        assert!(quiet.events.is_empty());
        assert_eq!(quiet.next, batch.next);
        assert!(matches!(
            ring.read(SessionId(2), Cursor::START, 1, NOW, &Filter::default()),
            Err(Error::SessionClosed(2))
        ));
        let closer = Arc::clone(&ring);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            closer.close();
        });
        assert!(matches!(
            ring.read(
                SessionId(1),
                batch.next,
                10,
                Duration::from_secs(5),
                &Filter::default()
            ),
            Err(Error::SessionClosed(1))
        ));
    }

    #[test]
    fn batches_serialize_with_flat_events() {
        let batch = Batch {
            events: vec![Sequenced {
                seq: 3,
                ts: 9,
                event: Event::line("hi"),
            }],
            next: Cursor(4),
            dropped: 0,
        };
        assert_eq!(
            serde_json::to_string(&batch).unwrap(),
            r#"{"events":[{"seq":3,"ts":9,"event":"line","text":"hi"}],"next":4,"dropped":0}"#
        );
    }
}
