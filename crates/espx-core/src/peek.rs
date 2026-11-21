use crate::board::{self, BoardId};
use crate::boards;
use crate::cargo::Project;
use crate::chips::{self, Chip};
use crate::config::BoardTarget;
use crate::error::Error;
use crate::espflash::Port;
use crate::event::{hex, now_ms};
use crate::footprint::{Footprint, SymbolUse};
use crate::gpio::{self, GpioMap, PinState};
use crate::hub::Handle;
use crate::image;
use crate::memory;
use crate::probe::{self, Span, MAX_READ};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const MERGE_GAP: u64 = 1024;
pub const PAUSING_MERGE_GAP: u64 = 64;
pub const MAX_VALUE: u64 = 1024;
pub const CONTEXT: u64 = 64;
const SLICE: Duration = Duration::from_millis(50);
const HEX_SHOWN: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Bool,
    Hex,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub text: String,
    pub number: Option<f64>,
}

fn array<const N: usize>(bytes: &[u8]) -> Option<[u8; N]> {
    bytes.get(..N)?.try_into().ok()
}

pub fn hex_text(bytes: &[u8]) -> String {
    let shown: Vec<String> = bytes
        .iter()
        .take(HEX_SHOWN)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let more = if bytes.len() > HEX_SHOWN { " …" } else { "" };
    format!("{}{more}", shown.join(" "))
}

impl ValueKind {
    pub const ALL: [ValueKind; 12] = [
        ValueKind::U8,
        ValueKind::U16,
        ValueKind::U32,
        ValueKind::U64,
        ValueKind::I8,
        ValueKind::I16,
        ValueKind::I32,
        ValueKind::I64,
        ValueKind::F32,
        ValueKind::F64,
        ValueKind::Bool,
        ValueKind::Hex,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ValueKind::U8 => "u8",
            ValueKind::U16 => "u16",
            ValueKind::U32 => "u32",
            ValueKind::U64 => "u64",
            ValueKind::I8 => "i8",
            ValueKind::I16 => "i16",
            ValueKind::I32 => "i32",
            ValueKind::I64 => "i64",
            ValueKind::F32 => "f32",
            ValueKind::F64 => "f64",
            ValueKind::Bool => "bool",
            ValueKind::Hex => "hex",
        }
    }

    pub fn named(text: &str) -> Option<ValueKind> {
        let text = text.trim();
        ValueKind::ALL
            .into_iter()
            .find(|kind| kind.name().eq_ignore_ascii_case(text))
    }

    pub fn width(self) -> Option<u64> {
        match self {
            ValueKind::U8 | ValueKind::I8 | ValueKind::Bool => Some(1),
            ValueKind::U16 | ValueKind::I16 => Some(2),
            ValueKind::U32 | ValueKind::I32 | ValueKind::F32 => Some(4),
            ValueKind::U64 | ValueKind::I64 | ValueKind::F64 => Some(8),
            ValueKind::Hex => None,
        }
    }

    pub fn guess(size: u64) -> ValueKind {
        match size {
            1 => ValueKind::U8,
            2 => ValueKind::U16,
            4 => ValueKind::U32,
            8 => ValueKind::U64,
            _ => ValueKind::Hex,
        }
    }

    pub fn fits(self, size: u64) -> bool {
        self.width().is_none_or(|width| width <= size)
    }

    pub fn decode(self, bytes: &[u8]) -> Value {
        let number = match self {
            ValueKind::U8 => array::<1>(bytes).map(|b| f64::from(u8::from_le_bytes(b))),
            ValueKind::U16 => array::<2>(bytes).map(|b| f64::from(u16::from_le_bytes(b))),
            ValueKind::U32 => array::<4>(bytes).map(|b| f64::from(u32::from_le_bytes(b))),
            ValueKind::U64 => array::<8>(bytes).map(|b| u64::from_le_bytes(b) as f64),
            ValueKind::I8 => array::<1>(bytes).map(|b| f64::from(i8::from_le_bytes(b))),
            ValueKind::I16 => array::<2>(bytes).map(|b| f64::from(i16::from_le_bytes(b))),
            ValueKind::I32 => array::<4>(bytes).map(|b| f64::from(i32::from_le_bytes(b))),
            ValueKind::I64 => array::<8>(bytes).map(|b| i64::from_le_bytes(b) as f64),
            ValueKind::F32 => array::<4>(bytes).map(|b| f64::from(f32::from_le_bytes(b))),
            ValueKind::F64 => array::<8>(bytes).map(f64::from_le_bytes),
            ValueKind::Bool => bytes.first().map(|byte| f64::from(u8::from(*byte != 0))),
            ValueKind::Hex => None,
        };
        let text = match self {
            ValueKind::U64 => array::<8>(bytes).map(|b| u64::from_le_bytes(b).to_string()),
            ValueKind::I64 => array::<8>(bytes).map(|b| i64::from_le_bytes(b).to_string()),
            ValueKind::F32 => array::<4>(bytes).map(|b| f32::from_le_bytes(b).to_string()),
            ValueKind::F64 => array::<8>(bytes).map(|b| f64::from_le_bytes(b).to_string()),
            ValueKind::Bool => bytes.first().map(|byte| (*byte != 0).to_string()),
            ValueKind::Hex => None,
            ValueKind::U8
            | ValueKind::U16
            | ValueKind::U32
            | ValueKind::I8
            | ValueKind::I16
            | ValueKind::I32 => number.map(|number| number.to_string()),
        };
        match text {
            Some(text) => Value { text, number },
            None => Value {
                text: hex_text(bytes),
                number: None,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PeekTarget")]
pub struct Target {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mangled: Option<String>,
    pub address: u64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(rename = "crate", default, skip_serializing_if = "Option::is_none")]
    pub krate: Option<String>,
}

impl Target {
    pub fn of(symbol: &SymbolUse) -> Target {
        Target {
            name: Some(symbol.name.clone()),
            mangled: Some(symbol.mangled.clone()),
            address: symbol.address,
            size: symbol.size,
            section: Some(symbol.section.clone()),
            krate: symbol.krate.clone(),
        }
    }

    pub fn at(address: u64, size: u64) -> Target {
        Target {
            name: None,
            mangled: None,
            address,
            size,
            section: None,
            krate: None,
        }
    }

    pub fn label(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| format!("{:#010x}", self.address))
    }

    pub fn again(&self, footprint: &Footprint) -> Option<Target> {
        let Some(mangled) = &self.mangled else {
            return Some(self.clone());
        };
        footprint
            .symbols
            .iter()
            .find(|symbol| &symbol.mangled == mangled)
            .or_else(|| footprint.find(self.name.as_deref()?))
            .map(Target::of)
    }
}

pub fn target(
    what: &str,
    length: Option<u64>,
    kind: Option<ValueKind>,
    footprint: impl FnOnce() -> Result<Footprint, Error>,
) -> Result<Target, Error> {
    if let Some(address) = image::parse_number(what) {
        let size = length
            .or_else(|| kind.and_then(ValueKind::width))
            .unwrap_or(4);
        return Ok(Target::at(address, size));
    }
    let footprint = footprint()?;
    let symbol = footprint.find(what).ok_or_else(|| Error::UnknownSymbol {
        name: what.trim().to_string(),
        elf: footprint.elf.clone(),
    })?;
    let mut target = Target::of(symbol);
    if let Some(length) = length {
        target.size = length;
    }
    Ok(target)
}

pub fn around(chip: &str, address: u64, size: u64) -> (u64, u64) {
    let end = address.saturating_add(size);
    let window = memory::region_of(chip, address).and_then(|region| {
        region
            .windows
            .iter()
            .copied()
            .find(|&(start, stop)| (start..stop).contains(&address))
    });
    let (low, high) = window.unwrap_or((address, end));
    let start = address.saturating_sub(CONTEXT).max(low);
    let stop = end.saturating_add(CONTEXT).min(high).max(end);
    (start, stop - start)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub spans: Vec<Span>,
    slots: Vec<Option<(usize, u64, u64)>>,
    gpio: Vec<usize>,
}

fn widen(address: u64, length: u64) -> Option<(u64, u64)> {
    let start = address & !3;
    let end = address
        .checked_add(length.clamp(1, MAX_VALUE))?
        .checked_add(3)?
        & !3;
    Some((start, end))
}

pub fn plan(chip: &str, wanted: &[(u64, u64)], gpio: Option<&GpioMap>) -> Plan {
    let registers: Vec<Span> = gpio
        .map(GpioMap::spans)
        .unwrap_or_default()
        .into_iter()
        .map(|(address, words)| Span {
            address,
            length: 4 * words,
        })
        .collect();
    let budget = MAX_READ.saturating_sub(registers.iter().map(|span| span.length).sum());
    let mut order: Vec<(usize, u64, u64)> = wanted
        .iter()
        .enumerate()
        .filter_map(|(index, &(address, length))| {
            let (start, end) = widen(address, length)?;
            memory::readable(chip, start, end - start).then_some((index, start, end))
        })
        .collect();
    order.sort_by_key(|&(_, start, end)| (start, end));
    let mut spans: Vec<Span> = Vec::new();
    let mut placed: Vec<Option<usize>> = vec![None; wanted.len()];
    let mut used = 0;
    let gap = if chips::reads_pause(chip) {
        PAUSING_MERGE_GAP
    } else {
        MERGE_GAP
    };
    for (index, start, end) in order {
        let joined = spans.last().is_some_and(|last| {
            let last_end = last.address + last.length;
            start <= last_end + gap
                && memory::readable(chip, last.address, end.max(last_end) - last.address)
        });
        if joined {
            let Some(last) = spans.last_mut() else {
                continue;
            };
            let last_end = last.address + last.length;
            let extra = end.saturating_sub(last_end);
            if used + extra > budget {
                continue;
            }
            used += extra;
            last.length += extra;
        } else {
            if used + (end - start) > budget {
                continue;
            }
            used += end - start;
            spans.push(Span {
                address: start,
                length: end - start,
            });
        }
        placed[index] = Some(spans.len() - 1);
    }
    let slots = wanted
        .iter()
        .zip(placed)
        .map(|(&(address, length), span)| {
            span.map(|span| {
                let base = spans[span].address;
                (span, address - base, length.clamp(1, MAX_VALUE))
            })
        })
        .collect();
    let first = spans.len();
    spans.extend(registers);
    Plan {
        gpio: (first..spans.len()).collect(),
        spans,
        slots,
    }
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    pub fn placed(&self, index: usize) -> bool {
        matches!(self.slots.get(index), Some(Some(_)))
    }

    pub fn value<'a>(&self, reads: &'a [Vec<u8>], index: usize) -> Option<&'a [u8]> {
        let (span, offset, length) = (*self.slots.get(index)?)?;
        let start = usize::try_from(offset).ok()?;
        let end = start.checked_add(usize::try_from(length).ok()?)?;
        reads.get(span)?.get(start..end)
    }

    pub fn words(&self, reads: &[Vec<u8>]) -> BTreeMap<u64, u32> {
        let mut words = BTreeMap::new();
        for index in &self.gpio {
            if let (Some(span), Some(read)) = (self.spans.get(*index), reads.get(*index)) {
                words.extend(probe::words(span.address, read));
            }
        }
        words
    }
}

pub fn port_of(target: &BoardTarget) -> Option<Port> {
    let ports = board::ports(false).ok()?;
    board::find(&ports, &target.id)
        .or_else(|| board::find(&ports, &target.port))
        .cloned()
}

pub fn chip_of(
    explicit: Option<&str>,
    project: Option<&Project>,
    port: Option<&Port>,
    board: &str,
) -> Result<&'static Chip, Error> {
    if let Some(id) = explicit {
        return chips::find(id).ok_or_else(|| Error::UnknownChip(id.to_string()));
    }
    project
        .and_then(|project| project.chip)
        .or_else(|| {
            port.and_then(|port| port.usb.as_ref())
                .and_then(boards::identify)
                .and_then(|known| chips::find(known.chip))
        })
        .ok_or_else(|| Error::BoardChipUnknown {
            board: board.to_string(),
        })
}

pub fn gpio_map(chip: &Chip) -> Result<&'static GpioMap, Error> {
    gpio::map(chip.id).ok_or_else(|| Error::PinsUnknown {
        chip: chip.name.to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "MemoryReading")]
pub struct Reading {
    pub ts: u64,
    #[serde(flatten)]
    pub target: Target,
    pub kind: ValueKind,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<f64>,
    pub hex: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

impl Reading {
    pub fn of(target: &Target, kind: ValueKind, bytes: &[u8]) -> Reading {
        let value = kind.decode(bytes);
        Reading {
            ts: now_ms(),
            target: target.clone(),
            kind,
            value: value.text,
            number: value.number,
            hex: hex(bytes),
            truncated: target.size > MAX_VALUE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PinsReading")]
pub struct Pins {
    pub ts: u64,
    pub chip: String,
    pub pins: Vec<PinState>,
}

pub fn read(
    handle: &Handle,
    board: &BoardId,
    chip: &Chip,
    target: &Target,
    kind: ValueKind,
    holder: Option<&str>,
) -> Result<Reading, Error> {
    let plan = plan(chip.id, &[(target.address, target.size)], None);
    if !plan.placed(0) {
        return Err(Error::MemoryRange {
            chip: chip.name.to_string(),
            address: target.address,
            length: target.size,
        });
    }
    let reads = handle.probe(board, chip.id, &plan.spans, holder)?;
    let bytes = plan.value(&reads, 0).unwrap_or_default();
    Ok(Reading::of(target, kind, bytes))
}

pub fn read_pins(
    handle: &Handle,
    board: &BoardId,
    chip: &Chip,
    holder: Option<&str>,
) -> Result<Pins, Error> {
    let map = gpio_map(chip)?;
    let plan = plan(chip.id, &[], Some(map));
    let reads = handle.probe(board, chip.id, &plan.spans, holder)?;
    Ok(Pins {
        ts: now_ms(),
        chip: chip.id.to_string(),
        pins: map.pins(&plan.words(&reads)),
    })
}

pub fn changed(before: &[PinState], after: &[PinState]) -> Vec<PinState> {
    after
        .iter()
        .filter(|pin| {
            before
                .iter()
                .find(|old| old.gpio == pin.gpio)
                .is_none_or(|old| {
                    old.shown_level() != pin.shown_level()
                        || old.direction != pin.direction
                        || old.label != pin.label
                })
        })
        .cloned()
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tick<T> {
    Read(T),
    Paused(String),
    Resumed,
}

pub fn follow<T>(
    every: Duration,
    cancel: &AtomicBool,
    mut read: impl FnMut(bool) -> Result<T, Error>,
    mut sink: impl FnMut(Tick<T>),
) -> Result<(), Error> {
    let mut paused = false;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Ok(());
        }
        let started = Instant::now();
        match read(paused) {
            Ok(value) => {
                if paused {
                    paused = false;
                    sink(Tick::Resumed);
                }
                sink(Tick::Read(value));
            }
            Err(error) => match error.leased_by() {
                Some(holder) => {
                    if !paused {
                        paused = true;
                        sink(Tick::Paused(holder));
                    }
                }
                None => return Err(error),
            },
        }
        while started.elapsed() < every {
            if cancel.load(Ordering::SeqCst) {
                return Ok(());
            }
            std::thread::sleep(SLICE.min(every.saturating_sub(started.elapsed())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chips;
    use crate::footprint;

    const C6: &str = "esp32c6";
    const COUNTER: u64 = 0x4080_0fc0;

    fn memtest() -> Footprint {
        let elf = include_bytes!("../../../tests/fixtures/memtest-c6.elf");
        footprint::parse(elf, chips::find(C6).unwrap(), None).unwrap()
    }

    #[test]
    fn kinds_decode_little_endian_and_fall_back_to_hex() {
        let bytes = [0xa3, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80];
        assert_eq!(ValueKind::U32.decode(&bytes).text, "1187");
        assert_eq!(ValueKind::U32.decode(&bytes).number, Some(1187.0));
        assert_eq!(ValueKind::U8.decode(&bytes).text, "163");
        assert_eq!(ValueKind::I8.decode(&bytes).text, "-93");
        assert_eq!(ValueKind::I64.decode(&bytes).text, "-9223372036854774621");
        assert_eq!(ValueKind::F32.decode(&21.5f32.to_le_bytes()).text, "21.5");
        assert_eq!(ValueKind::Bool.decode(&[2]).text, "true");
        assert_eq!(ValueKind::Hex.decode(&bytes[..3]).text, "a3 04 00");
        assert_eq!(ValueKind::Hex.decode(&[0; 20]).number, None);
        assert!(ValueKind::Hex.decode(&[0; 20]).text.ends_with('…'));
        assert_eq!(ValueKind::U64.decode(&bytes[..4]).text, "a3 04 00 00");
        assert_eq!(ValueKind::named("F32"), Some(ValueKind::F32));
        assert_eq!(ValueKind::named("u128"), None);
        assert_eq!(ValueKind::guess(4), ValueKind::U32);
        assert_eq!(ValueKind::guess(64), ValueKind::Hex);
        assert!(!ValueKind::U64.fits(4));
        assert!(ValueKind::Hex.fits(1));
    }

    #[test]
    fn targets_come_from_symbols_or_addresses() {
        let counter = target("COUNTER", None, None, || Ok(memtest())).unwrap();
        assert_eq!(counter.address, COUNTER);
        assert_eq!(counter.size, 4);
        assert_eq!(counter.name.as_deref(), Some("memtest::COUNTER"));
        let typed = target("0x40800fc0", None, Some(ValueKind::U64), || {
            panic!("an address needs no firmware")
        })
        .unwrap();
        assert_eq!((typed.address, typed.size, typed.name), (COUNTER, 8, None));
        let missing = target("NOPE", None, None, || Ok(memtest())).unwrap_err();
        assert!(matches!(missing, Error::UnknownSymbol { .. }), "{missing}");
        assert_eq!(counter.again(&memtest()), Some(counter.clone()));
        let mut moved = memtest();
        moved
            .symbols
            .retain(|symbol| symbol.mangled != counter.mangled.clone().unwrap_or_default());
        assert_eq!(counter.again(&moved), None);
    }

    #[test]
    fn a_chip_whose_reads_pause_merges_only_neighbours() {
        let wanted = [(0x3fc8_9cb8, 4), (0x3fc8_9cd0, 4), (0x3fc8_a130, 4)];
        let plan = plan("esp32s3", &wanted, None);
        assert_eq!(
            plan.spans,
            [
                Span {
                    address: 0x3fc8_9cb8,
                    length: 0x1c
                },
                Span {
                    address: 0x3fc8_a130,
                    length: 4
                }
            ]
        );
        assert!(chips::reads_pause("esp32s3") && !chips::reads_pause(C6));
    }

    #[test]
    fn a_plan_merges_near_statics_and_keeps_the_gpio_block_whole() {
        let map = gpio::map(C6).unwrap();
        let wanted = [
            (COUNTER, 4),
            (0x4080_0e5c, 4),
            (0x4080_1158, 64),
            (0x4085_0001, 2),
            (0x4200_0000, 4),
            (0x10, 4),
        ];
        let plan = plan(C6, &wanted, Some(map));
        assert_eq!(
            plan.spans[0],
            Span {
                address: 0x4080_0e5c,
                length: 0x4080_1198 - 0x4080_0e5c
            }
        );
        assert_eq!(
            plan.spans[1],
            Span {
                address: 0x4085_0000,
                length: 4
            }
        );
        assert_eq!(plan.spans.len(), 3);
        assert_eq!(plan.spans[2].address, 0x6009_0000);
        assert!(!plan.placed(4) && !plan.placed(5));
        probe::check(C6, &plan.spans).unwrap();
        let mut reads: Vec<Vec<u8>> = plan
            .spans
            .iter()
            .map(|span| vec![0; usize::try_from(span.length).unwrap()])
            .collect();
        let offset = usize::try_from(COUNTER - 0x4080_0e5c).unwrap();
        reads[0][offset..offset + 4].copy_from_slice(&1187u32.to_le_bytes());
        reads[1][1] = 0x2a;
        assert_eq!(
            ValueKind::U32.decode(plan.value(&reads, 0).unwrap()).text,
            "1187"
        );
        assert_eq!(plan.value(&reads, 3), Some(&[0x2a, 0][..]));
        assert_eq!(plan.value(&reads, 4), None);
        assert_eq!(map.pins(&plan.words(&reads)).len(), 31);
    }

    #[test]
    fn a_plan_stays_inside_the_read_budget() {
        let map = gpio::map(C6).unwrap();
        let wanted: Vec<(u64, u64)> = (0..20)
            .map(|index| (0x4080_0000 + index * 0x2000, MAX_VALUE))
            .collect();
        let plan = plan(C6, &wanted, Some(map));
        let total: u64 = plan.spans.iter().map(|span| span.length).sum();
        assert!(total <= MAX_READ, "{total}");
        assert!(plan.placed(0));
        assert!(!plan.placed(19));
        probe::check(C6, &plan.spans).unwrap();
    }

    #[test]
    fn context_stays_in_the_window() {
        assert_eq!(around(C6, COUNTER, 4), (COUNTER - 64, 132));
        assert_eq!(around(C6, 0x4080_0010, 4), (0x4080_0000, 84));
    }

    #[test]
    fn the_chip_comes_from_the_flag_the_project_or_the_catalog() {
        let c3 = chip_of(Some("esp32c3"), None, None, "b").unwrap();
        assert_eq!(c3.id, "esp32c3");
        assert!(matches!(
            chip_of(Some("esp99"), None, None, "b"),
            Err(Error::UnknownChip(_))
        ));
        assert!(matches!(
            chip_of(None, None, None, "kitchen"),
            Err(Error::BoardChipUnknown { board }) if board == "kitchen"
        ));
        let esp32 = chips::find("esp32").unwrap();
        assert!(matches!(gpio_map(esp32), Err(Error::PinsUnknown { .. })));
    }

    #[test]
    fn pins_changes_are_level_direction_or_function() {
        let mut words =
            probe::parse_words(include_str!("../../../tests/fixtures/probe-iomux-c6.txt"));
        words.extend(probe::parse_words(include_str!(
            "../../../tests/fixtures/probe-gpio-c6.txt"
        )));
        let pins = gpio::map(C6).unwrap().pins(&words);
        assert!(changed(&pins, &pins).is_empty());
        let mut flipped = pins.clone();
        let led = flipped.iter_mut().find(|pin| pin.gpio == 15).unwrap();
        led.driven = !led.driven;
        led.level = !led.level;
        let moved = changed(&pins, &flipped);
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].gpio, 15);
        assert_eq!(changed(&[], &pins).len(), pins.len());
    }

    #[test]
    fn follow_pauses_once_and_resumes() {
        let cancel = AtomicBool::new(false);
        let mut step = 0;
        let mut seen = Vec::new();
        follow(
            Duration::ZERO,
            &cancel,
            |resumed| {
                step += 1;
                match step {
                    2 | 3 => Err(Error::BoardLeased {
                        board: "b".into(),
                        holder: "espx flash".into(),
                    }),
                    6 => Err(Error::ProbeTimeout),
                    _ => Ok((step, resumed)),
                }
            },
            |tick| seen.push(tick),
        )
        .unwrap_err();
        assert_eq!(
            seen,
            vec![
                Tick::Read((1, false)),
                Tick::Paused("espx flash".to_string()),
                Tick::Resumed,
                Tick::Read((4, true)),
                Tick::Read((5, false)),
            ]
        );
    }
}
