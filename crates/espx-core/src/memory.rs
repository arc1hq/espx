use crate::chips::CHIPS;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const STACK: &str = ".stack";

pub fn reserved(section: &str) -> bool {
    section.ends_with("_dummy")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RegionKind {
    Flash,
    Ram,
    Rtc,
}

impl RegionKind {
    pub fn capacity(self) -> &'static str {
        match self {
            RegionKind::Flash => "app partition",
            RegionKind::Ram | RegionKind::Rtc => "usable",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RegionKind::Flash => "flash",
            RegionKind::Ram => "RAM",
            RegionKind::Rtc => "RTC memory",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub name: &'static str,
    pub kind: RegionKind,
    pub windows: &'static [(u64, u64)],
    pub usable: Option<u64>,
}

impl Region {
    pub fn contains(&self, address: u64) -> bool {
        self.windows
            .iter()
            .any(|&(start, end)| (start..end).contains(&address))
    }
}

const fn flash(windows: &'static [(u64, u64)]) -> Region {
    Region {
        name: "Flash",
        kind: RegionKind::Flash,
        windows,
        usable: None,
    }
}

const fn ram(name: &'static str, windows: &'static [(u64, u64)], usable: u64) -> Region {
    Region {
        name,
        kind: RegionKind::Ram,
        windows,
        usable: Some(usable),
    }
}

const fn rtc(name: &'static str, windows: &'static [(u64, u64)], usable: u64) -> Region {
    Region {
        name,
        kind: RegionKind::Rtc,
        windows,
        usable: Some(usable),
    }
}

const K: u64 = 1024;

const ESP32: &[Region] = &[
    flash(&[(0x3F40_0000, 0x3F80_0000), (0x400C_2000, 0x40C0_0000)]),
    ram("DRAM", &[(0x3FFA_E000, 0x4000_0000)], 192 * K),
    ram("IRAM", &[(0x4007_0000, 0x400A_0000)], 128 * K),
    rtc(
        "RTC fast",
        &[(0x400C_0000, 0x400C_2000), (0x3FF8_0000, 0x3FF8_2000)],
        8 * K,
    ),
    rtc("RTC slow", &[(0x5000_0000, 0x5000_2000)], 8 * K),
];

const ESP32C2: &[Region] = &[
    flash(&[(0x3C00_0000, 0x3C80_0000), (0x4200_0000, 0x4280_0000)]),
    ram(
        "RAM",
        &[(0x3FCA_0000, 0x3FCE_0000), (0x4037_C000, 0x403C_0000)],
        186 * K,
    ),
];

const ESP32C3: &[Region] = &[
    flash(&[(0x3C00_0000, 0x3C80_0000), (0x4200_0000, 0x4280_0000)]),
    ram(
        "RAM",
        &[(0x3FC8_0000, 0x3FCE_0000), (0x4037_C000, 0x403E_0000)],
        313 * K,
    ),
    rtc("RTC fast", &[(0x5000_0000, 0x5000_2000)], 8 * K),
];

const ESP32C5: &[Region] = &[
    flash(&[(0x4200_0000, 0x4400_0000)]),
    ram("RAM", &[(0x4080_0000, 0x4086_0000)], 0x4_E5A0),
    rtc("RTC fast", &[(0x5000_0000, 0x5000_4000)], 16 * K),
];

const ESP32C6: &[Region] = &[
    flash(&[(0x4200_0000, 0x4400_0000)]),
    ram("RAM", &[(0x4080_0000, 0x4088_0000)], 0x6_E610),
    rtc("RTC fast", &[(0x5000_0000, 0x5000_4000)], 16 * K),
];

const ESP32C61: &[Region] = &[
    flash(&[(0x4200_0000, 0x4600_0000)]),
    ram("RAM", &[(0x4080_0000, 0x4085_0000)], 0x3_EA70),
];

const ESP32H2: &[Region] = &[
    flash(&[(0x4200_0000, 0x4400_0000)]),
    ram("RAM", &[(0x4080_0000, 0x4085_0000)], 0x3_EFD0),
    rtc("RTC fast", &[(0x5000_0000, 0x5000_4000)], 16 * K),
];

const ESP32S2: &[Region] = &[
    flash(&[(0x3F00_0000, 0x3FF8_0000), (0x4008_0000, 0x4080_0000)]),
    ram(
        "RAM",
        &[(0x3FFB_0000, 0x4000_0000), (0x4002_0000, 0x4007_0000)],
        175 * K,
    ),
    rtc(
        "RTC fast",
        &[(0x4007_0000, 0x4007_2000), (0x3FF9_E000, 0x3FFA_0000)],
        8 * K,
    ),
    rtc("RTC slow", &[(0x5000_0000, 0x5000_2000)], 8 * K),
];

const ESP32S3: &[Region] = &[
    flash(&[(0x3C00_0000, 0x3E00_0000), (0x4200_0000, 0x4400_0000)]),
    ram(
        "RAM",
        &[(0x3FC8_8000, 0x3FD0_0000), (0x4037_0000, 0x403E_0000)],
        0x5_3700,
    ),
    rtc("RTC fast", &[(0x600F_E000, 0x6010_0000)], 8 * K),
    rtc("RTC slow", &[(0x5000_0000, 0x5000_2000)], 8 * K),
];

pub fn regions(chip: &str) -> Option<&'static [Region]> {
    match chip {
        "esp32" => Some(ESP32),
        "esp32c2" => Some(ESP32C2),
        "esp32c3" => Some(ESP32C3),
        "esp32c5" => Some(ESP32C5),
        "esp32c6" => Some(ESP32C6),
        "esp32c61" => Some(ESP32C61),
        "esp32h2" => Some(ESP32H2),
        "esp32s2" => Some(ESP32S2),
        "esp32s3" => Some(ESP32S3),
        _ => None,
    }
}

pub fn flash_windows(target: &str) -> Vec<(u64, u64)> {
    CHIPS
        .iter()
        .filter(|chip| chip.rust_target == target)
        .filter_map(|chip| regions(chip.id))
        .flatten()
        .filter(|region| region.kind == RegionKind::Flash)
        .flat_map(|region| region.windows.iter().copied())
        .collect()
}

pub fn region_of(chip: &str, address: u64) -> Option<&'static Region> {
    regions(chip)?
        .iter()
        .find(|region| region.contains(address))
}

pub fn readable(chip: &str, address: u64, length: u64) -> bool {
    let Some(last) = address.checked_add(length.saturating_sub(1)) else {
        return false;
    };
    regions(chip).is_some_and(|regions| {
        regions.iter().any(|region| {
            region.kind != RegionKind::Flash
                && region
                    .windows
                    .iter()
                    .any(|&(start, end)| start <= address && last < end)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chips::CHIPS;

    #[test]
    fn a_target_maps_flash_where_any_of_its_chips_does() {
        let imac = flash_windows("riscv32imac-unknown-none-elf");
        assert!(imac.contains(&(0x4200_0000, 0x4400_0000)));
        assert!(imac.contains(&(0x4200_0000, 0x4600_0000)));
        assert_eq!(
            flash_windows("xtensa-esp32s3-none-elf"),
            vec![(0x3C00_0000, 0x3E00_0000), (0x4200_0000, 0x4400_0000)]
        );
        assert!(flash_windows("thumbv7em-none-eabi").is_empty());
    }

    #[test]
    fn every_chip_has_flash_and_ram() {
        for chip in CHIPS {
            let regions = regions(chip.id).unwrap();
            assert_eq!(regions[0].kind, RegionKind::Flash, "{}", chip.id);
            assert!(
                regions.iter().any(|region| region.kind == RegionKind::Ram),
                "{}",
                chip.id
            );
            for region in regions {
                assert!(region.windows.iter().all(|(start, end)| start < end));
            }
        }
        assert!(regions("esp32p4").is_none());
    }

    #[test]
    fn addresses_fall_in_the_chip_s_regions() {
        assert_eq!(region_of("esp32c6", 0x4080_0fc0).unwrap().name, "RAM");
        assert_eq!(region_of("esp32c6", 0x4201_0020).unwrap().name, "Flash");
        assert_eq!(region_of("esp32c6", 0x5000_0000).unwrap().name, "RTC fast");
        assert_eq!(region_of("esp32s3", 0x3FC8_A0FC).unwrap().name, "RAM");
        assert_eq!(region_of("esp32s3", 0x600F_E000).unwrap().name, "RTC fast");
        assert_eq!(region_of("esp32h2", 0x4086_0000), None);
        assert!(readable("esp32c6", 0x4080_0fc0, 4));
        assert!(!readable("esp32c6", 0x4087_fffe, 4));
        assert!(!readable("esp32c6", 0x1000_0000, 4));
        assert!(!readable("esp32c6", 0x4200_0000, 4));
        assert!(!readable("esp32c6", u64::MAX, 4));
    }
}
