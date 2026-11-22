use crate::cargo::Project;
use crate::chips::Chip;
use crate::error::Error;
use crate::memory::{self, reserved, Region, RegionKind, STACK};
use crate::size::{self, AppPartition, PartitionBasis};
use object::elf::{SHF_ALLOC, SHF_EXECINSTR};
use object::{Object, ObjectSection, ObjectSymbol, SectionFlags, SectionIndex, SymbolKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

pub const OTHER: &str = "Other";
const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64",
    "i128", "isize", "f32", "f64",
];

pub fn crate_label(krate: Option<&str>) -> &str {
    krate.unwrap_or(OTHER)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub region: Option<String>,
    pub section: Option<String>,
    pub krate: Option<String>,
    pub top: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Footprint {
    pub chip: String,
    pub elf: String,
    pub sha256: String,
    pub regions: Vec<RegionUse>,
    pub sections: Vec<SectionUse>,
    pub crates: Vec<CrateUse>,
    pub symbols: Vec<SymbolUse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct RegionUse {
    pub name: String,
    pub kind: RegionKind,
    pub used: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basis: Option<PartitionBasis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<u64>,
}

impl RegionUse {
    #[must_use]
    pub fn against(&self, partition: Option<AppPartition>) -> RegionUse {
        let mut region = self.clone();
        if region.kind == RegionKind::Flash {
            region.capacity = partition.map(|partition| partition.size);
            region.basis = partition.map(|partition| partition.basis);
        }
        region
    }

    pub fn fraction(&self) -> Option<f64> {
        self.capacity
            .filter(|capacity| *capacity > 0)
            .map(|capacity| self.used as f64 / capacity as f64)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct SectionUse {
    pub name: String,
    pub region: String,
    pub address: u64,
    pub size: u64,
    pub loaded: bool,
    pub unattributed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SymbolKind")]
pub enum Kind {
    Code,
    Data,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct SymbolUse {
    pub name: String,
    pub mangled: String,
    pub address: u64,
    pub size: u64,
    pub section: String,
    pub region: String,
    #[serde(rename = "crate", skip_serializing_if = "Option::is_none")]
    pub krate: Option<String>,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct CrateUse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub region: String,
    pub bytes: u64,
    pub symbols: usize,
}

struct Placed {
    index: SectionIndex,
    name: String,
    region: &'static Region,
    address: u64,
    size: u64,
    loaded: bool,
    executable: bool,
}

fn placed_sections(file: &object::File, regions: &'static [Region]) -> Vec<Placed> {
    let mut placed = Vec::new();
    for section in file.sections() {
        let SectionFlags::Elf { sh_flags, .. } = section.flags() else {
            continue;
        };
        let name = section.name().unwrap_or_default();
        if sh_flags.0 & SHF_ALLOC.0 == 0 || section.size() == 0 || reserved(name) {
            continue;
        }
        let Some(region) = regions
            .iter()
            .find(|region| region.contains(section.address()))
        else {
            continue;
        };
        let loaded = section.file_range().is_some();
        if region.kind == RegionKind::Flash && !loaded {
            continue;
        }
        placed.push(Placed {
            index: section.index(),
            name: name.to_string(),
            region,
            address: section.address(),
            size: section.size(),
            loaded,
            executable: sh_flags.0 & SHF_EXECINSTR.0 != 0,
        });
    }
    placed
}

pub fn crate_of(path: &str) -> Option<String> {
    let mut rest = path.trim();
    loop {
        let before = rest;
        rest = rest.trim_start_matches(['<', '&', '*', '(', '[', ' ']);
        for prefix in ["mut ", "const ", "dyn ", "impl "] {
            rest = rest.strip_prefix(prefix).unwrap_or(rest);
        }
        if rest == before {
            break;
        }
    }
    let length = rest
        .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .unwrap_or(rest.len());
    let head = &rest[..length];
    if head.is_empty() || head.starts_with(|character: char| character.is_ascii_digit()) {
        return None;
    }
    if rest[length..].starts_with("::") {
        return Some(head.to_string());
    }
    if !PRIMITIVES.contains(&head) {
        return None;
    }
    match rest.find(" as ") {
        Some(at) => crate_of(&rest[at + 4..]),
        None => Some("core".to_string()),
    }
}

fn demangled(name: &str) -> String {
    addr2line::demangle_auto(Cow::Borrowed(name), None).into_owned()
}

fn region_use(region: &Region, placed: &[Placed], partition: Option<AppPartition>) -> RegionUse {
    let home = placed
        .iter()
        .filter(|section| std::ptr::eq(section.region, region));
    let (used, stack) = if region.kind == RegionKind::Flash {
        (
            placed
                .iter()
                .filter(|section| section.loaded)
                .map(|section| section.size)
                .sum(),
            None,
        )
    } else {
        let mut used = 0;
        let mut stack = None;
        for section in home {
            if section.name == STACK {
                stack = Some(section.size);
            } else {
                used += section.size;
            }
        }
        (used, stack)
    };
    let flash = region.kind == RegionKind::Flash;
    RegionUse {
        name: region.name.to_string(),
        kind: region.kind,
        used,
        capacity: if flash {
            partition.map(|partition| partition.size)
        } else {
            region.usable
        },
        basis: partition.filter(|_| flash).map(|partition| partition.basis),
        stack,
    }
}

fn symbols_of(file: &object::File, placed: &[Placed]) -> Vec<(usize, SymbolUse)> {
    let by_index: HashMap<SectionIndex, usize> = placed
        .iter()
        .enumerate()
        .map(|(position, section)| (section.index, position))
        .collect();
    let mut found: Vec<(usize, SymbolUse)> = file
        .symbols()
        .filter(|symbol| symbol.size() > 0)
        .filter(|symbol| {
            matches!(
                symbol.kind(),
                SymbolKind::Text | SymbolKind::Data | SymbolKind::Unknown
            )
        })
        .filter_map(|symbol| {
            let position = *by_index.get(&symbol.section_index()?)?;
            let section = &placed[position];
            if section.name == STACK {
                return None;
            }
            let mangled = symbol.name().ok()?.to_string();
            if mangled.is_empty() || mangled.starts_with(".L") {
                return None;
            }
            let name = demangled(&mangled);
            let rust = name != mangled || mangled.contains("::");
            let kind = match symbol.kind() {
                SymbolKind::Text => Kind::Code,
                SymbolKind::Data => Kind::Data,
                _ if section.executable => Kind::Code,
                _ => Kind::Data,
            };
            Some((
                position,
                SymbolUse {
                    krate: rust.then(|| crate_of(&name)).flatten(),
                    name,
                    mangled,
                    address: symbol.address(),
                    size: symbol.size(),
                    section: section.name.clone(),
                    region: section.region.name.to_string(),
                    kind,
                },
            ))
        })
        .collect();
    found.sort_by(|(left_section, left), (right_section, right)| {
        left_section
            .cmp(right_section)
            .then(left.address.cmp(&right.address))
            .then(right.size.cmp(&left.size))
    });
    found.dedup_by(|later, kept| later.0 == kept.0 && later.1.address == kept.1.address);
    found
}

fn crates_of(symbols: &[(usize, SymbolUse)], placed: &[Placed], flash: &str) -> Vec<CrateUse> {
    tally(symbols.iter().flat_map(|(position, symbol)| {
        let copied = (placed[*position].loaded && symbol.region != flash).then_some(flash);
        std::iter::once(symbol.region.as_str())
            .chain(copied)
            .map(move |region| (symbol, region))
    }))
}

pub fn parse(
    elf: &[u8],
    chip: &Chip,
    partition: Option<AppPartition>,
) -> Result<Footprint, String> {
    let regions =
        memory::regions(chip.id).ok_or_else(|| format!("no memory map for {}", chip.id))?;
    let file = object::File::parse(elf).map_err(|e| e.to_string())?;
    let placed = placed_sections(&file, regions);
    let symbols = symbols_of(&file, &placed);
    let mut attributed = vec![0_u64; placed.len()];
    for (position, symbol) in &symbols {
        attributed[*position] += symbol.size;
    }
    let flash = regions
        .iter()
        .find(|region| region.kind == RegionKind::Flash)
        .map_or("Flash", |region| region.name);
    let region_uses = regions
        .iter()
        .map(|region| region_use(region, &placed, partition))
        .collect();
    let sections = placed
        .iter()
        .zip(&attributed)
        .map(|(section, attributed)| SectionUse {
            name: section.name.clone(),
            region: section.region.name.to_string(),
            address: section.address,
            size: section.size,
            loaded: section.loaded,
            unattributed: if section.name == STACK {
                0
            } else {
                section.size.saturating_sub(*attributed)
            },
        })
        .collect();
    let crates = crates_of(&symbols, &placed, flash);
    let mut symbols: Vec<SymbolUse> = symbols.into_iter().map(|(_, symbol)| symbol).collect();
    symbols.sort_by(|left, right| {
        right
            .size
            .cmp(&left.size)
            .then(left.address.cmp(&right.address))
    });
    Ok(Footprint {
        chip: chip.id.to_string(),
        elf: String::new(),
        sha256: String::new(),
        regions: region_uses,
        sections,
        crates,
        symbols,
    })
}

pub fn read(
    elf: &Path,
    chip: &Chip,
    project_dir: &Path,
    board_flash: Option<u64>,
) -> Result<Footprint, Error> {
    let unreadable = |detail: String| Error::ElfUnreadable {
        path: elf.display().to_string(),
        detail,
    };
    let bytes = std::fs::read(elf).map_err(|e| unreadable(e.to_string()))?;
    let mut footprint =
        parse(&bytes, chip, size::app_partition(project_dir, board_flash)).map_err(unreadable)?;
    footprint.elf = elf.display().to_string();
    footprint.sha256 = crate::fetch::sha256_bytes(&bytes);
    Ok(footprint)
}

pub fn of_project(project: &Project, board_flash: Option<u64>) -> Result<Footprint, Error> {
    let chip = project
        .chip
        .ok_or_else(|| Error::UnknownProjectChip(project.dir.display().to_string()))?;
    let elf = project
        .release_binary()
        .ok_or_else(|| Error::NotBuilt(project.name.clone()))?;
    read(&elf, chip, &project.dir, board_flash)
}

fn tally<'a>(entries: impl Iterator<Item = (&'a SymbolUse, &'a str)>) -> Vec<CrateUse> {
    let mut totals: HashMap<(Option<String>, String), (u64, usize)> = HashMap::new();
    for (symbol, region) in entries {
        let entry = totals
            .entry((symbol.krate.clone(), region.to_string()))
            .or_default();
        entry.0 += symbol.size;
        entry.1 += 1;
    }
    let mut crates: Vec<CrateUse> = totals
        .into_iter()
        .map(|((name, region), (bytes, symbols))| CrateUse {
            name,
            region,
            bytes,
            symbols,
        })
        .collect();
    crates.sort_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.region.cmp(&right.region))
    });
    crates
}

impl Footprint {
    pub fn region_named(&self, name: &str) -> Result<&RegionUse, Error> {
        let name = name.trim();
        self.regions
            .iter()
            .find(|region| region.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Error::UnknownRegion {
                chip: self.chip.clone(),
                region: name.to_string(),
                known: self
                    .regions
                    .iter()
                    .map(|region| region.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            })
    }

    fn crate_named(&self, name: &str) -> Result<Option<String>, Error> {
        let name = name.trim();
        if name.eq_ignore_ascii_case(OTHER) {
            return Ok(None);
        }
        if let Some(found) = self
            .crates
            .iter()
            .filter_map(|crate_use| crate_use.name.as_ref())
            .find(|known| known.eq_ignore_ascii_case(name))
        {
            return Ok(Some(found.clone()));
        }
        let mut known: Vec<&str> = self
            .crates
            .iter()
            .filter_map(|crate_use| crate_use.name.as_deref())
            .collect();
        known.sort_unstable();
        known.dedup();
        known.push(OTHER);
        Err(Error::UnknownCrate {
            name: name.to_string(),
            known: known.join(", "),
        })
    }

    pub fn sections_in<'a>(&'a self, region: &'a str) -> impl Iterator<Item = &'a SectionUse> {
        let flash = self
            .region(RegionKind::Flash)
            .any(|flash| flash.name == region);
        self.sections.iter().filter(move |section| {
            if flash {
                section.loaded
            } else {
                section.region == region && section.name != STACK
            }
        })
    }

    pub fn narrow(&self, query: &Query) -> Result<Footprint, Error> {
        let region = query
            .region
            .as_deref()
            .map(|name| self.region_named(name).map(|region| region.name.clone()))
            .transpose()?;
        let krate = query
            .krate
            .as_deref()
            .map(|name| self.crate_named(name))
            .transpose()?;
        let in_query = |symbol: &&SymbolUse| {
            query
                .section
                .as_deref()
                .is_none_or(|section| symbol.section == section)
                && krate.as_ref().is_none_or(|krate| &symbol.krate == krate)
        };
        let symbols: Vec<&SymbolUse> = match region.as_deref() {
            Some(region) => self.symbols_in(region).filter(in_query).collect(),
            None => self.symbols.iter().filter(in_query).collect(),
        };
        let mut crates = if region.is_none() && query.section.is_none() {
            self.crates
                .iter()
                .filter(|crate_use| krate.as_ref().is_none_or(|krate| &crate_use.name == krate))
                .cloned()
                .collect()
        } else {
            tally(
                symbols
                    .iter()
                    .map(|symbol| (*symbol, region.as_deref().unwrap_or(&symbol.region))),
            )
        };
        let mut symbols: Vec<SymbolUse> = symbols.into_iter().cloned().collect();
        if let Some(top) = query.top {
            crates.truncate(top);
            symbols.truncate(top);
        }
        Ok(Footprint {
            chip: self.chip.clone(),
            elf: self.elf.clone(),
            sha256: self.sha256.clone(),
            regions: self.regions.clone(),
            sections: self.sections.clone(),
            crates,
            symbols,
        })
    }

    pub fn region(&self, kind: RegionKind) -> impl Iterator<Item = &RegionUse> {
        self.regions
            .iter()
            .filter(move |region| region.kind == kind)
    }

    pub fn flash(&self) -> u64 {
        self.region(RegionKind::Flash)
            .map(|region| region.used)
            .sum()
    }

    pub fn static_ram(&self) -> u64 {
        self.regions
            .iter()
            .filter(|region| region.kind != RegionKind::Flash)
            .map(|region| region.used)
            .sum()
    }

    fn loaded(&self, section: &str) -> bool {
        self.sections
            .iter()
            .any(|placed| placed.name == section && placed.loaded)
    }

    pub fn symbols_in<'a>(&'a self, region: &'a str) -> impl Iterator<Item = &'a SymbolUse> {
        let flash = self
            .region(RegionKind::Flash)
            .any(|flash| flash.name == region);
        self.symbols.iter().filter(move |symbol| {
            symbol.region == region || (flash && self.loaded(&symbol.section))
        })
    }

    pub fn crates_in<'a>(&'a self, region: &'a str) -> impl Iterator<Item = &'a CrateUse> {
        self.crates
            .iter()
            .filter(move |crate_use| crate_use.region == region)
    }

    pub fn data_symbols(&self) -> impl Iterator<Item = &SymbolUse> {
        let flash: Vec<&str> = self
            .region(RegionKind::Flash)
            .map(|region| region.name.as_str())
            .collect();
        self.symbols.iter().filter(move |symbol| {
            symbol.kind == Kind::Data && !flash.contains(&symbol.region.as_str())
        })
    }

    pub fn find(&self, name: &str) -> Option<&SymbolUse> {
        let name = name.trim();
        self.symbols
            .iter()
            .find(|symbol| symbol.name == name || symbol.mangled == name)
            .or_else(|| {
                let tail = format!("::{name}");
                self.symbols
                    .iter()
                    .find(|symbol| symbol.name.ends_with(&tail))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chips;

    const ASSUMED: Option<AppPartition> = Some(AppPartition {
        size: 0x3f_0000,
        basis: PartitionBasis::Assumed,
    });

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures")
                .join(name),
        )
        .unwrap()
    }

    fn footprint(name: &str, chip: &str) -> Footprint {
        parse(&fixture(name), chips::find(chip).unwrap(), ASSUMED).unwrap()
    }

    #[test]
    fn the_totals_agree_with_the_size_check() {
        for (name, chip) in [
            ("memtest-c6.elf", "esp32c6"),
            ("frames-c6.elf", "esp32c6"),
            ("exception-s3.elf", "esp32s3"),
            ("panic-s3.elf", "esp32s3"),
        ] {
            let bytes = fixture(name);
            let chip = chips::find(chip).unwrap();
            let footprint = parse(&bytes, chip, None).unwrap();
            let (flash, ram) = size::measure(&bytes, chip.rust_target).unwrap();
            assert_eq!(footprint.flash(), flash, "{name}");
            assert_eq!(footprint.static_ram(), ram, "{name}");
        }
    }

    #[test]
    fn regions_carry_their_capacity_and_the_stack() {
        let footprint = footprint("memtest-c6.elf", "esp32c6");
        let flash = &footprint.regions[0];
        assert_eq!(flash.name, "Flash");
        assert_eq!(flash.capacity, Some(0x3f_0000));
        assert_eq!(flash.basis, Some(PartitionBasis::Assumed));
        assert_eq!(flash.used, 0x51c + 0x6b0 + 0x3e0 + 0x100 + 0x2e80 + 0x7f82);
        let board = flash.against(size::FlashConfig::Detected.partition(Some(8 << 20)));
        assert_eq!(board.capacity, Some(0x7f_0000));
        assert_eq!(board.basis, Some(PartitionBasis::BoardFlash));
        assert_eq!(footprint.regions[1].against(ASSUMED), footprint.regions[1]);
        let ram = &footprint.regions[1];
        assert_eq!((ram.name.as_str(), ram.capacity), ("RAM", Some(0x6_E610)));
        assert_eq!(ram.basis, None);
        assert_eq!(ram.used, 0x51c + 0x6b0 + 0x3e0 + 0x260);
        assert_eq!(ram.stack, Some(0x6_d400));
        assert_eq!(footprint.regions[2].used, 0);
        assert!(footprint
            .sections
            .iter()
            .all(|section| section.name != ".text_gap"));
    }

    #[test]
    fn statics_are_found_by_their_short_name() {
        let footprint = footprint("memtest-c6.elf", "esp32c6");
        let counter = footprint.find("COUNTER").unwrap();
        assert_eq!(counter.name, "memtest::COUNTER");
        assert_eq!((counter.address, counter.size), (0x4080_0fc0, 4));
        assert_eq!(counter.krate.as_deref(), Some("memtest"));
        assert_eq!(counter.kind, Kind::Data);
        assert_eq!(counter.section, ".bss");
        let temperature = footprint.find("memtest::TEMPERATURE").unwrap();
        assert_eq!(
            (temperature.address, temperature.section.as_str()),
            (0x4080_0e5c, ".data")
        );
        assert_eq!(footprint.find("BUFFER").unwrap().size, 64);
        assert_eq!(footprint.find("STATS").unwrap().size, 16);
        assert!(footprint
            .data_symbols()
            .any(|symbol| symbol.name == "memtest::COUNTER"));
        assert!(footprint
            .data_symbols()
            .all(|symbol| symbol.region != "Flash"));
        let descriptor = footprint.find("esp_app_desc").unwrap();
        assert_eq!(descriptor.krate, None);
        assert_eq!(descriptor.region, "Flash");
    }

    #[test]
    fn crates_add_up_to_what_their_symbols_hold() {
        let footprint = footprint("memtest-c6.elf", "esp32c6");
        for crate_use in &footprint.crates {
            let held: u64 = footprint
                .symbols
                .iter()
                .filter(|symbol| symbol.krate == crate_use.name)
                .filter(|symbol| {
                    symbol.region == crate_use.region
                        || (crate_use.region == "Flash"
                            && footprint
                                .sections
                                .iter()
                                .any(|section| section.name == symbol.section && section.loaded))
                })
                .map(|symbol| symbol.size)
                .sum();
            assert_eq!(held, crate_use.bytes, "{:?}", crate_use.name);
        }
        let names: Vec<_> = footprint
            .crates
            .iter()
            .filter(|crate_use| crate_use.region == "Flash")
            .filter_map(|crate_use| crate_use.name.as_deref())
            .collect();
        assert!(names.contains(&"esp_hal"), "{names:?}");
        assert!(names.contains(&"core"), "{names:?}");
        for section in footprint
            .sections
            .iter()
            .filter(|section| section.name != STACK)
        {
            let held: u64 = footprint
                .symbols
                .iter()
                .filter(|symbol| symbol.section == section.name)
                .map(|symbol| symbol.size)
                .sum();
            assert_eq!(
                held + section.unattributed,
                section.size.max(held),
                "{}",
                section.name
            );
        }
    }

    #[test]
    fn crate_names_come_from_the_first_path_segment() {
        assert_eq!(crate_of("memtest::COUNTER").as_deref(), Some("memtest"));
        assert_eq!(
            crate_of("<esp_hal::gpio::Output as core::fmt::Debug>::fmt").as_deref(),
            Some("esp_hal")
        );
        assert_eq!(
            crate_of("<&mut [u8] as core::fmt::Debug>::fmt").as_deref(),
            Some("core")
        );
        assert_eq!(
            crate_of("<&str as core::fmt::Debug>::fmt").as_deref(),
            Some("core")
        );
        assert_eq!(
            crate_of("<char>::escape_debug_ext").as_deref(),
            Some("core")
        );
        assert_eq!(
            crate_of("<u32 as esp_hal::Foo>::bar").as_deref(),
            Some("esp_hal")
        );
        assert_eq!(crate_of("<Foo as core::fmt::Debug>::fmt"), None);
        assert_eq!(
            crate_of("<&mut esp_println::Printer as core::fmt::Write>::write_str").as_deref(),
            Some("esp_println")
        );
        assert_eq!(
            crate_of("<dyn core::any::Any>::type_id").as_deref(),
            Some("core")
        );
        assert_eq!(crate_of("main"), None);
        assert_eq!(crate_of("1x::y"), None);
    }

    #[test]
    fn a_query_narrows_to_a_region_a_crate_and_the_top() {
        let footprint = footprint("memtest-c6.elf", "esp32c6");
        let ram = footprint
            .narrow(&Query {
                region: Some("ram".to_string()),
                ..Query::default()
            })
            .unwrap();
        assert!(ram.symbols.iter().all(|symbol| symbol.region == "RAM"));
        assert!(ram.crates.iter().all(|crate_use| crate_use.region == "RAM"));
        assert_eq!(ram.regions, footprint.regions);
        let in_ram: Vec<_> = footprint.crates_in("RAM").cloned().collect();
        assert_eq!(ram.crates, in_ram);
        let flash = footprint
            .narrow(&Query {
                region: Some("Flash".to_string()),
                ..Query::default()
            })
            .unwrap();
        let in_flash: Vec<_> = footprint.crates_in("Flash").cloned().collect();
        assert_eq!(flash.crates, in_flash);
        let hal = footprint
            .narrow(&Query {
                region: Some("Flash".to_string()),
                krate: Some("ESP_HAL".to_string()),
                top: Some(3),
                ..Query::default()
            })
            .unwrap();
        assert_eq!(hal.symbols.len(), 3);
        assert!(hal
            .symbols
            .iter()
            .all(|symbol| symbol.krate.as_deref() == Some("esp_hal")));
        assert!(hal.symbols[0].size >= hal.symbols[2].size);
        assert_eq!(hal.crates.len(), 1);
        let other = footprint
            .narrow(&Query {
                krate: Some("other".to_string()),
                ..Query::default()
            })
            .unwrap();
        assert!(other
            .symbols
            .iter()
            .any(|symbol| symbol.name == "esp_app_desc"));
        assert!(other.symbols.iter().all(|symbol| symbol.krate.is_none()));
        let bss = footprint
            .narrow(&Query {
                region: Some("RAM".to_string()),
                section: Some(".bss".to_string()),
                ..Query::default()
            })
            .unwrap();
        assert!(bss
            .symbols
            .iter()
            .any(|symbol| symbol.name == "memtest::COUNTER"));
        assert!(bss.symbols.iter().all(|symbol| symbol.section == ".bss"));
    }

    #[test]
    fn a_query_names_what_it_could_have_been() {
        let footprint = footprint("memtest-c6.elf", "esp32c6");
        let region = footprint
            .narrow(&Query {
                region: Some("psram".to_string()),
                ..Query::default()
            })
            .unwrap_err();
        assert!(
            matches!(&region, Error::UnknownRegion { known, .. } if known == "Flash, RAM, RTC fast")
        );
        let krate = footprint
            .narrow(&Query {
                krate: Some("tokio".to_string()),
                ..Query::default()
            })
            .unwrap_err();
        assert!(
            matches!(&krate, Error::UnknownCrate { known, .. } if known.contains("esp_hal") && known.ends_with("Other"))
        );
    }

    #[test]
    fn a_region_bar_holds_what_the_region_holds() {
        let footprint = footprint("memtest-c6.elf", "esp32c6");
        let flash: u64 = footprint
            .sections_in("Flash")
            .map(|section| section.size)
            .sum();
        assert_eq!(flash, footprint.flash());
        let ram: u64 = footprint
            .sections_in("RAM")
            .map(|section| section.size)
            .sum();
        assert_eq!(ram, footprint.regions[1].used);
        assert!(footprint
            .sections_in("RAM")
            .all(|section| section.name != STACK));
    }

    #[test]
    fn an_s3_image_counts_its_ram_once() {
        let footprint = footprint("exception-s3.elf", "esp32s3");
        let ram = footprint.region(RegionKind::Ram).next().unwrap();
        assert_eq!(ram.used, 0x400 + 0x138c + 0x970 + 0x18);
        assert_eq!(ram.stack, Some(0x5_15ec));
        assert!(footprint
            .sections
            .iter()
            .all(|section| !section.name.ends_with("_dummy")));
        assert!(footprint
            .symbols
            .iter()
            .any(|symbol| symbol.region == "RAM" && symbol.kind == Kind::Code));
    }
}
