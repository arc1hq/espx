use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Arch {
    Xtensa,
    #[serde(rename = "riscv")]
    RiscV,
}

impl Arch {
    pub fn label(self) -> &'static str {
        match self {
            Arch::Xtensa => "xtensa",
            Arch::RiscV => "riscv",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Chip {
    pub id: &'static str,
    pub name: &'static str,
    pub arch: Arch,
    pub rust_target: &'static str,
    pub stable: bool,
    pub usb_jtag: bool,
}

#[rustfmt::skip]
pub const CHIPS: [Chip; 9] = [
    Chip { id: "esp32",    name: "ESP32",     arch: Arch::Xtensa, rust_target: "xtensa-esp32-none-elf",        stable: true,  usb_jtag: false },
    Chip { id: "esp32c2",  name: "ESP32-C2",  arch: Arch::RiscV,  rust_target: "riscv32imc-unknown-none-elf",  stable: true,  usb_jtag: false },
    Chip { id: "esp32c3",  name: "ESP32-C3",  arch: Arch::RiscV,  rust_target: "riscv32imc-unknown-none-elf",  stable: true,  usb_jtag: true  },
    Chip { id: "esp32c5",  name: "ESP32-C5",  arch: Arch::RiscV,  rust_target: "riscv32imac-unknown-none-elf", stable: false, usb_jtag: true  },
    Chip { id: "esp32c6",  name: "ESP32-C6",  arch: Arch::RiscV,  rust_target: "riscv32imac-unknown-none-elf", stable: true,  usb_jtag: true  },
    Chip { id: "esp32c61", name: "ESP32-C61", arch: Arch::RiscV,  rust_target: "riscv32imac-unknown-none-elf", stable: false, usb_jtag: true  },
    Chip { id: "esp32h2",  name: "ESP32-H2",  arch: Arch::RiscV,  rust_target: "riscv32imac-unknown-none-elf", stable: true,  usb_jtag: true  },
    Chip { id: "esp32s2",  name: "ESP32-S2",  arch: Arch::Xtensa, rust_target: "xtensa-esp32s2-none-elf",      stable: true,  usb_jtag: false },
    Chip { id: "esp32s3",  name: "ESP32-S3",  arch: Arch::Xtensa, rust_target: "xtensa-esp32s3-none-elf",      stable: true,  usb_jtag: true  },
];

impl Chip {
    pub fn reads_pause(&self) -> bool {
        self.usb_jtag && self.arch == Arch::Xtensa
    }
}

pub fn reads_pause(id: &str) -> bool {
    find(id).is_some_and(Chip::reads_pause)
}

pub const DEFAULT: &str = "esp32c6";

pub fn find(id: &str) -> Option<&'static Chip> {
    CHIPS.iter().find(|chip| chip.id == id.trim())
}

pub fn named(name: &str) -> Option<&'static Chip> {
    CHIPS.iter().find(|chip| chip.name == name.trim())
}

pub fn riscv() -> Vec<&'static Chip> {
    CHIPS
        .iter()
        .filter(|chip| chip.arch == Arch::RiscV)
        .collect()
}

pub fn riscv_targets<'a>(chips: impl IntoIterator<Item = &'a Chip>) -> Vec<&'static str> {
    let mut targets: Vec<&'static str> = chips
        .into_iter()
        .filter(|chip| chip.arch == Arch::RiscV)
        .map(|chip| chip.rust_target)
        .collect();
    targets.sort_unstable();
    targets.dedup();
    targets
}

pub fn select(list: &str) -> Result<Vec<&'static Chip>, String> {
    if list.trim() == "all" {
        return Ok(CHIPS.iter().collect());
    }
    let mut chips = Vec::new();
    for id in list.split(',').map(str::trim).filter(|id| !id.is_empty()) {
        let chip = find(id).ok_or_else(|| id.to_string())?;
        if !chips.contains(&chip) {
            chips.push(chip);
        }
    }
    if chips.is_empty() {
        return Err(list.to_string());
    }
    Ok(chips)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups_trim_and_reject_unknowns() {
        assert_eq!(find("esp32c6").map(|c| c.name), Some("ESP32-C6"));
        assert_eq!(find(" esp32s3 ").map(|c| c.arch), Some(Arch::Xtensa));
        assert_eq!(named("ESP32-C6").map(|c| c.id), Some("esp32c6"));
        assert_eq!(named("esp32c6"), None);
        assert!(find("esp32p4").is_none());
        assert!(find("").is_none());
    }

    #[test]
    fn only_chips_with_a_usb_serial_jtag_are_probed() {
        let probed: Vec<&str> = CHIPS
            .iter()
            .filter(|chip| chip.usb_jtag)
            .map(|chip| chip.id)
            .collect();
        assert_eq!(
            probed,
            ["esp32c3", "esp32c5", "esp32c6", "esp32c61", "esp32h2", "esp32s3"]
        );
    }

    #[test]
    fn default_chip_is_in_the_table() {
        assert!(find(DEFAULT).is_some());
    }

    #[test]
    fn selection_dedupes_and_names_the_bad_id() {
        let chips = select("esp32c6, esp32c3,esp32c6").unwrap();
        assert_eq!(chips.len(), 2);
        assert_eq!(select("esp32z9").unwrap_err(), "esp32z9");
        assert_eq!(select("").unwrap_err(), "");
        assert_eq!(select("all").unwrap().len(), CHIPS.len());
    }

    #[test]
    fn riscv_targets_are_sorted_and_unique() {
        let targets = riscv_targets(select("esp32,esp32c6,esp32h2,esp32c3").unwrap());
        assert_eq!(
            targets,
            vec![
                "riscv32imac-unknown-none-elf",
                "riscv32imc-unknown-none-elf"
            ]
        );
        assert!(riscv_targets(select("esp32s3").unwrap()).is_empty());
        assert_eq!(riscv().len(), 6);
        assert_eq!(riscv_targets(riscv()).len(), 2);
    }
}
