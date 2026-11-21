use crate::backtrace::without_ansi;
use crate::event::{Event, Level};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

const NAME_LIMIT: usize = 32;
const UNIT_LIMIT: usize = 8;
const NAME_WORDS: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub name: String,
    pub value: f64,
    pub unit: Option<String>,
}

pub fn parse(text: &str) -> Option<Vec<Sample>> {
    let plain = without_ansi(text);
    let body = Level::split(&plain).map_or(plain.as_str(), |(_, rest)| rest);
    let mut samples: Vec<Sample> = Vec::new();
    let mut words: Vec<&str> = Vec::new();
    let mut pending: Option<String> = None;
    let mut unlabeled = 0;
    let mut unit_allowed = false;
    let tokens: Vec<&str> = body
        .split(|character: char| character.is_whitespace() || character == ',' || character == ';')
        .filter(|token| !token.is_empty())
        .collect();
    for (index, &token) in tokens.iter().enumerate() {
        if let Some(name) = pending.take() {
            samples.push(sample(name, token)?);
            unit_allowed = samples.last().is_some_and(|last| last.unit.is_none());
            continue;
        }
        if let Some(rest) = token.strip_prefix(['=', ':']) {
            if words.is_empty() {
                return None;
            }
            let name = words.join(" ");
            words.clear();
            unit_allowed = false;
            if rest.is_empty() {
                pending = Some(name);
            } else {
                samples.push(sample(name, rest)?);
                unit_allowed = samples.last().is_some_and(|last| last.unit.is_none());
            }
            continue;
        }
        if let Some((key, rest)) = split_key(token) {
            if words.len() >= NAME_WORDS {
                return None;
            }
            words.push(key);
            let name = words.join(" ");
            words.clear();
            if rest.is_empty() {
                pending = Some(name);
                unit_allowed = false;
            } else {
                samples.push(sample(name, rest)?);
                unit_allowed = samples.last().is_some_and(|last| last.unit.is_none());
            }
            continue;
        }
        if let Some((value, unit)) = number(token) {
            if !words.is_empty() {
                return None;
            }
            unlabeled += 1;
            samples.push(Sample {
                name: format!("value {unlabeled}"),
                value,
                unit: unit.map(str::to_string),
            });
            unit_allowed = unit.is_none();
            continue;
        }
        let names_next = tokens
            .get(index + 1)
            .is_some_and(|next| next.starts_with(['=', ':']) || number(next).is_some());
        if unit_allowed && words.is_empty() && !names_next && is_unit(token) {
            if let Some(last) = samples.last_mut() {
                last.unit = Some(token.to_string());
            }
            unit_allowed = false;
            continue;
        }
        if is_name(token) && words.len() < NAME_WORDS {
            words.push(token);
            unit_allowed = false;
            continue;
        }
        return None;
    }
    if pending.is_some() || !words.is_empty() || samples.is_empty() {
        return None;
    }
    Some(samples)
}

pub fn samples(event: &Event) -> Option<Vec<Sample>> {
    match event {
        Event::Line { text, .. } => parse(text),
        _ => None,
    }
}

fn sample(name: String, token: &str) -> Option<Sample> {
    if name.chars().count() > NAME_LIMIT {
        return None;
    }
    let (value, unit) = number(token)?;
    Some(Sample {
        name,
        value,
        unit: unit.map(str::to_string),
    })
}

fn split_key(token: &str) -> Option<(&str, &str)> {
    let at = token.find([':', '='])?;
    let (key, rest) = (&token[..at], &token[at + 1..]);
    is_name(key).then_some((key, rest))
}

fn is_name(token: &str) -> bool {
    let mut chars = token.chars();
    chars
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_')
        && chars.all(|character| {
            character.is_alphanumeric() || matches!(character, '_' | '-' | '.' | '[' | ']')
        })
}

fn is_unit(text: &str) -> bool {
    let count = text.chars().count();
    (1..=UNIT_LIMIT).contains(&count)
        && text
            .chars()
            .all(|character| character.is_alphabetic() || matches!(character, '%' | '°' | '/'))
}

fn number(token: &str) -> Option<(f64, Option<&str>)> {
    let bytes = token.as_bytes();
    let mut end = usize::from(matches!(bytes.first(), Some(b'-' | b'+')));
    let digits = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let whole = digits(end);
    if bytes.get(end) == Some(&b'0') {
        let prefixed = match bytes.get(end + 1) {
            Some(b'x' | b'X') => true,
            Some(b'b' | b'B') => matches!(bytes.get(end + 2), Some(b'0' | b'1')),
            _ => false,
        };
        if prefixed {
            return None;
        }
    }
    end += whole;
    let mut fraction = 0;
    if bytes.get(end) == Some(&b'.') {
        fraction = digits(end + 1);
        if fraction > 0 || whole > 0 {
            end += 1 + fraction;
        }
    }
    if whole + fraction == 0 {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'-' | b'+')));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    let value: f64 = token[..end].parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    let suffix = &token[end..];
    if suffix.is_empty() {
        Some((value, None))
    } else if is_lowercase_hex(token) {
        None
    } else {
        is_unit(suffix).then_some((value, Some(suffix)))
    }
}

fn is_lowercase_hex(token: &str) -> bool {
    token
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub ts: u64,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SeriesSummary")]
pub struct Summary {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub count: u64,
    pub min: f64,
    pub max: f64,
    pub last: f64,
}

#[derive(Debug, Clone)]
pub struct Series {
    pub summary: Summary,
    pub points: VecDeque<Point>,
}

impl Series {
    pub fn name(&self) -> &str {
        &self.summary.name
    }

    pub fn unit(&self) -> Option<&str> {
        self.summary.unit.as_deref()
    }
}

#[derive(Debug, Clone)]
pub struct Plot {
    series: Vec<Series>,
    index: HashMap<String, usize>,
    left_out: Vec<String>,
    max_series: usize,
    max_points: usize,
}

impl Plot {
    pub fn new(max_series: usize, max_points: usize) -> Plot {
        Plot {
            series: Vec::new(),
            index: HashMap::new(),
            left_out: Vec::new(),
            max_series,
            max_points: max_points.max(1),
        }
    }

    pub fn series(&self) -> &[Series] {
        &self.series
    }

    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    pub fn clear(&mut self) {
        self.series.clear();
        self.index.clear();
        self.left_out.clear();
    }

    pub fn summaries(&self) -> Vec<Summary> {
        self.series
            .iter()
            .map(|series| series.summary.clone())
            .collect()
    }

    pub fn push(&mut self, ts: u64, event: &Event) -> bool {
        let Some(found) = samples(event) else {
            return false;
        };
        for sample in found {
            self.add(ts, sample);
        }
        true
    }

    pub fn add(&mut self, ts: u64, sample: Sample) {
        let index = match self.index.get(&sample.name).copied() {
            Some(index) => index,
            None if self.series.len() < self.max_series => {
                self.series.push(Series {
                    summary: Summary {
                        name: sample.name.clone(),
                        unit: sample.unit.clone(),
                        count: 0,
                        min: sample.value,
                        max: sample.value,
                        last: sample.value,
                    },
                    points: VecDeque::new(),
                });
                self.index
                    .insert(sample.name.clone(), self.series.len() - 1);
                self.series.len() - 1
            }
            None => {
                if !self.left_out.contains(&sample.name) {
                    self.left_out.push(sample.name);
                }
                return;
            }
        };
        let series = &mut self.series[index];
        let summary = &mut series.summary;
        summary.count += 1;
        summary.min = summary.min.min(sample.value);
        summary.max = summary.max.max(sample.value);
        summary.last = sample.value;
        if summary.unit.is_none() {
            summary.unit = sample.unit;
        }
        series.points.push_back(Point {
            ts,
            value: sample.value,
        });
        let excess = series.points.len().saturating_sub(self.max_points);
        series.points.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::{parse, Plot, Sample};
    use crate::event::Stamped;

    fn named(text: &str) -> Vec<(String, f64, Option<String>)> {
        parse(text)
            .unwrap_or_else(|| panic!("{text:?} did not parse"))
            .into_iter()
            .map(|Sample { name, value, unit }| (name, value, unit))
            .collect()
    }

    fn sample(name: &str, value: f64, unit: Option<&str>) -> (String, f64, Option<String>) {
        (name.to_string(), value, unit.map(str::to_string))
    }

    #[test]
    fn reads_arduino_style_values_and_labels() {
        assert_eq!(
            named("-0.294,-0.986,1"),
            vec![
                sample("value 1", -0.294, None),
                sample("value 2", -0.986, None),
                sample("value 3", 1., None),
            ]
        );
        assert_eq!(
            named("1 2\t3"),
            vec![
                sample("value 1", 1., None),
                sample("value 2", 2., None),
                sample("value 3", 3., None),
            ]
        );
        assert_eq!(
            named("temp:23.5,hum:60"),
            vec![sample("temp", 23.5, None), sample("hum", 60., None)]
        );
    }

    #[test]
    fn reads_names_units_and_the_log_prefix() {
        assert_eq!(
            named("\u{1b}[32mINFO - temp=21.94 hum=44.6\u{1b}[0m"),
            vec![sample("temp", 21.94, None), sample("hum", 44.6, None)]
        );
        assert_eq!(
            named("Temperature: 50.34 °C"),
            vec![sample("Temperature", 50.34, Some("°C"))]
        );
        assert_eq!(
            named("Free heap: 1234 bytes"),
            vec![sample("Free heap", 1234., Some("bytes"))]
        );
        assert_eq!(
            named("x =1 free:0B"),
            vec![sample("x", 1., None), sample("free", 0., Some("B"))]
        );
        assert_eq!(
            named("x = 1, y = -2.5e3, rate=12ms"),
            vec![
                sample("x", 1., None),
                sample("y", -2500., None),
                sample("rate", 12., Some("ms")),
            ]
        );
        assert_eq!(named("100%"), vec![sample("value 1", 100., Some("%"))]);
    }

    #[test]
    fn leaves_ordinary_log_lines_alone() {
        for text in [
            "Hello world!",
            "sensor read ok, nothing to report",
            "x = 1, load 45%",
            "Loop took 12 ms",
            "ESP-ROM:esp32c6-20220919",
            "Build:Sep 19 2022",
            "rst:0x15 (USB_UART_HPSYS),boot:0x6c (SPI_FAST_FLASH_BOOT)",
            "SPIWP:0xee",
            "mode:DIO, clock div:2",
            "load:0x40875730,len:0x175c",
            "entry 0x4086b91a",
            "I (24) boot: chip revision: v0.2",
            "version 1.2.3",
            "at 12:34:56",
            "2026-11-21",
            "192.168.1.1",
            "temp=nan",
            "rx: 0a 1b 2c 3d",
            "a b c d e: 1",
            "flags=0b1010",
            "temp=",
            "panicked at src/main.rs:12:5:",
            "",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn keeps_series_in_order_and_caps_them() {
        let mut plot = Plot::new(2, 3);
        for (ts, value) in [1., 2., 3., 4.].into_iter().enumerate() {
            plot.add(
                ts as u64,
                Sample {
                    name: "a".into(),
                    value,
                    unit: None,
                },
            );
        }
        for name in ["b", "c", "c"] {
            plot.add(
                9,
                Sample {
                    name: name.into(),
                    value: -1.,
                    unit: Some("V".into()),
                },
            );
        }
        let first = &plot.series()[0];
        assert_eq!(first.points.len(), 3);
        assert_eq!(first.points[0].ts, 1);
        assert_eq!(
            (
                first.summary.count,
                first.summary.min,
                first.summary.max,
                first.summary.last
            ),
            (4, 1., 4., 4.)
        );
        assert_eq!(plot.series()[1].unit(), Some("V"));
        assert_eq!(plot.left_out(), ["c".to_string()]);
    }

    #[test]
    fn plots_the_c6_demo_recording_and_nothing_from_the_boot_log() {
        let recording = include_str!("../../../tests/fixtures/recording-c6-plot.jsonl");
        let stamped: Vec<Stamped> = recording
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let lines = |needle: &str| {
            stamped
                .iter()
                .filter(|item| match &item.event {
                    crate::event::Event::Line { text, .. } => text
                        .split(needle)
                        .nth(1)
                        .is_some_and(|rest| rest.starts_with(|first: char| first.is_ascii_digit())),
                    _ => false,
                })
                .count() as u64
        };
        let mut plot = Plot::new(16, 10_000);
        for item in &stamped {
            plot.push(item.ts, &item.event);
        }
        let names: Vec<&str> = plot.series().iter().map(super::Series::name).collect();
        assert_eq!(
            names,
            ["temp", "hum", "value 1", "value 2", "value 3", "Uptime"]
        );
        let summaries = plot.summaries();
        assert_eq!(summaries[0].count, lines("temp="));
        assert!(summaries[0].count > 40);
        assert!(summaries[0].min >= 18.8 && summaries[0].max <= 25.2);
        assert_eq!(summaries[2].count, summaries[0].count);
        assert!(summaries[2].min >= -1. && summaries[2].max <= 1.);
        assert!(summaries[4].min >= 0. && summaries[4].max <= 29.);
        assert_eq!(summaries[5].unit.as_deref(), Some("ms"));
        assert_eq!(summaries[5].count, lines("Uptime: "));
    }
}
