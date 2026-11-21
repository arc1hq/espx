use crate::cargo::toml_string;
use object::elf::SHF_ALLOC;
use object::{Object, ObjectSection, SectionFlags};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

const APP_OFFSET: u64 = 0x1_0000;
const DEFAULT_FLASH: u64 = 4 * 1024 * 1024;
const LARGEST_PARTITION: u64 = 16 * 1000 * 1024;
const STACK: &str = ".stack";
const RESERVED: &str = "_dummy";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Size {
    pub flash: u64,
    pub ram: u64,
    pub app_partition: Option<u64>,
}

impl Size {
    pub fn fits(&self) -> bool {
        self.app_partition
            .is_none_or(|partition| self.flash <= partition)
    }
}

fn mapped(target: &str) -> Option<&'static [(u64, u64)]> {
    const ESP32: &[(u64, u64)] = &[(0x3F40_0000, 0x3F80_0000), (0x400C_2000, 0x40C0_0000)];
    const ESP32S2: &[(u64, u64)] = &[(0x3F00_0000, 0x3FF8_0000), (0x4008_0000, 0x4080_0000)];
    const ESP32S3: &[(u64, u64)] = &[(0x3C00_0000, 0x3E00_0000), (0x4200_0000, 0x4400_0000)];
    const RISCV_IMC: &[(u64, u64)] = &[(0x3C00_0000, 0x3C80_0000), (0x4200_0000, 0x4280_0000)];
    const RISCV_IMAC: &[(u64, u64)] = &[(0x4200_0000, 0x4400_0000)];
    match target {
        "xtensa-esp32-none-elf" => Some(ESP32),
        "xtensa-esp32s2-none-elf" => Some(ESP32S2),
        "xtensa-esp32s3-none-elf" => Some(ESP32S3),
        "riscv32imc-unknown-none-elf" => Some(RISCV_IMC),
        "riscv32imac-unknown-none-elf" => Some(RISCV_IMAC),
        _ => None,
    }
}

pub fn measure(elf: &[u8], target: &str) -> Result<(u64, u64), String> {
    let mapped = mapped(target).ok_or_else(|| format!("no memory map for {target}"))?;
    let file = object::File::parse(elf).map_err(|e| e.to_string())?;
    let (mut flash, mut ram) = (0, 0);
    for section in file.sections() {
        let SectionFlags::Elf { sh_flags, .. } = section.flags() else {
            continue;
        };
        if sh_flags.0 & SHF_ALLOC.0 == 0
            || section.size() == 0
            || section.name().is_ok_and(|name| name.ends_with(RESERVED))
        {
            continue;
        }
        if section.file_range().is_some() {
            flash += section.size();
        }
        let in_flash = mapped
            .iter()
            .any(|&(start, end)| (start..end).contains(&section.address()));
        if !in_flash && section.name() != Ok(STACK) {
            ram += section.size();
        }
    }
    Ok((flash, ram))
}

pub fn app_partition(dir: &Path) -> Option<u64> {
    let config = std::fs::read_to_string(dir.join("espflash.toml")).unwrap_or_default();
    let table = ["idf_format_args", "idf"]
        .iter()
        .find_map(|section| toml_string(&config, section, "partition_table"));
    let label = ["idf_format_args", "idf"]
        .iter()
        .find_map(|section| toml_string(&config, section, "target_app_partition"));
    let Some(table) = table else {
        let flash = toml_string(&config, "flash", "size")
            .and_then(|size| parse_size(&size))
            .unwrap_or(DEFAULT_FLASH);
        return Some(flash.saturating_sub(APP_OFFSET).min(LARGEST_PARTITION));
    };
    let path = dir.join(table);
    let partitions = if path.extension().is_some_and(|e| e == "bin") {
        binary_table(&std::fs::read(path).ok()?)
    } else {
        csv_table(&std::fs::read_to_string(path).ok()?)
    };
    pick(&partitions, label.as_deref())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Partition {
    pub name: String,
    pub kind: String,
    pub subtype: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    pub size: u64,
    pub encrypted: bool,
}

impl Partition {
    pub fn is_app(&self) -> bool {
        self.kind == "app"
    }

    pub fn end(&self) -> Option<u64> {
        self.offset.map(|offset| offset + self.size)
    }
}

fn subtype_name(kind: u8, subtype: u8) -> String {
    match (kind, subtype) {
        (0, 0x00) => "factory".to_string(),
        (0, 0x10..=0x1f) => format!("ota_{}", subtype - 0x10),
        (0, 0x20) => "test".to_string(),
        (1, 0x00) => "ota".to_string(),
        (1, 0x01) => "phy".to_string(),
        (1, 0x02) => "nvs".to_string(),
        (1, 0x03) => "coredump".to_string(),
        (1, 0x04) => "nvs_keys".to_string(),
        (1, 0x05) => "efuse".to_string(),
        (1, 0x06) => "undefined".to_string(),
        (1, 0x80) => "esphttpd".to_string(),
        (1, 0x81) => "fat".to_string(),
        (1, 0x82) => "spiffs".to_string(),
        (1, 0x83) => "littlefs".to_string(),
        _ => format!("{subtype:#04x}"),
    }
}

fn kind_name(kind: u8) -> String {
    match kind {
        0 => "app".to_string(),
        1 => "data".to_string(),
        other => format!("{other:#04x}"),
    }
}

fn pick(partitions: &[Partition], label: Option<&str>) -> Option<u64> {
    let find = |name: &str| partitions.iter().find(|p| p.name == name);
    match label {
        Some(label) => find(label),
        None => find("factory").or_else(|| partitions.iter().find(|p| p.is_app())),
    }
    .map(|p| p.size)
}

pub fn csv_table(text: &str) -> Vec<Partition> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(',').map(str::trim).collect();
            Some(Partition {
                name: fields.first()?.to_string(),
                kind: fields.get(1)?.to_string(),
                subtype: fields.get(2)?.to_string(),
                offset: fields.get(3).and_then(|offset| parse_size(offset)),
                size: parse_size(fields.get(4)?)?,
                encrypted: fields
                    .get(5)
                    .is_some_and(|flags| flags.contains("encrypted")),
            })
        })
        .collect()
}

pub fn binary_table(bytes: &[u8]) -> Vec<Partition> {
    bytes
        .as_chunks::<32>()
        .0
        .iter()
        .take_while(|entry| entry[..2] == [0xAA, 0x50])
        .map(|entry| Partition {
            name: String::from_utf8_lossy(&entry[12..28])
                .trim_end_matches('\0')
                .to_string(),
            kind: kind_name(entry[2]),
            subtype: subtype_name(entry[2], entry[3]),
            offset: Some(u64::from(u32::from_le_bytes([
                entry[4], entry[5], entry[6], entry[7],
            ]))),
            size: u64::from(u32::from_le_bytes([
                entry[8], entry[9], entry[10], entry[11],
            ])),
            encrypted: entry[28] & 1 != 0,
        })
        .collect()
}

pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim().trim_matches('"');
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    let upper = text.to_ascii_uppercase();
    let (number, scale) =
        if let Some(n) = upper.strip_suffix("MB").or_else(|| upper.strip_suffix('M')) {
            (n, 1024 * 1024)
        } else if let Some(n) = upper.strip_suffix("KB").or_else(|| upper.strip_suffix('K')) {
            (n, 1024)
        } else {
            (upper.as_str(), 1)
        };
    number.trim().parse::<u64>().ok().map(|n| n * scale)
}

pub fn read(elf: &Path, target: &str, dir: &Path) -> Result<Size, String> {
    let bytes = std::fs::read(elf).map_err(|e| format!("could not read {}: {e}", elf.display()))?;
    let (flash, ram) =
        measure(&bytes, target).map_err(|e| format!("could not size {}: {e}", elf.display()))?;
    Ok(Size {
        flash,
        ram,
        app_partition: app_partition(dir),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ELF: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/frames-c6.elf"
    );

    #[test]
    fn the_image_counts_loaded_sections_and_ram_skips_the_stack() {
        let bytes = std::fs::read(ELF).unwrap();
        let (flash, ram) = measure(&bytes, "riscv32imac-unknown-none-elf").unwrap();
        assert_eq!(flash, 0x518 + 0x7f8 + 0x1b8 + 0x100 + 0x1a00 + 0x5b76);
        assert_eq!(ram, 0x518 + 0x7f8 + 0x1b8 + 0x204);
        assert!(measure(&bytes, "thumbv7em-none-eabi").is_err());
        assert!(measure(b"not an elf", "riscv32imac-unknown-none-elf").is_err());
    }

    #[test]
    fn the_default_app_partition_follows_the_flash_size() {
        let dir = std::env::temp_dir().join(format!("espx-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(app_partition(&dir), Some(0x3f_0000));
        std::fs::write(dir.join("espflash.toml"), "[flash]\nsize = \"8MB\"\n").unwrap();
        assert_eq!(app_partition(&dir), Some(0x7f_0000));
        std::fs::write(dir.join("espflash.toml"), "[flash]\nsize = \"32MB\"\n").unwrap();
        assert_eq!(app_partition(&dir), Some(LARGEST_PARTITION));
        std::fs::write(
            dir.join("espflash.toml"),
            "[idf_format_args]\npartition_table = \"partitions.csv\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("partitions.csv"),
            "# Name, Type, SubType, Offset, Size, Flags\nnvs, data, nvs, 0x9000, 0x6000,\nota_0, app, ota_0, 0x10000, 1M,\nota_1, app, ota_1, , 1M,\n",
        )
        .unwrap();
        assert_eq!(app_partition(&dir), Some(0x10_0000));
        std::fs::write(
            dir.join("espflash.toml"),
            "[idf]\npartition_table = \"partitions.csv\"\ntarget_app_partition = \"ota_1\"\n",
        )
        .unwrap();
        assert_eq!(app_partition(&dir), Some(0x10_0000));
        std::fs::write(
            dir.join("espflash.toml"),
            "[idf]\npartition_table = \"missing.csv\"\n",
        )
        .unwrap();
        assert_eq!(app_partition(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tables_and_sizes_parse_like_espflash() {
        let table =
            csv_table("factory, app, factory, 0x10000, 0x3F0000\nstorage, data, spiffs, , 64K\n");
        assert_eq!(pick(&table, None), Some(0x3f_0000));
        assert_eq!(pick(&table, Some("storage")), Some(64 * 1024));
        let mut entry = vec![0xAA, 0x50, 0x00, 0x10, 0, 0, 1, 0, 0, 0, 0x3f, 0];
        entry.extend(b"factory\0\0\0\0\0\0\0\0\0");
        entry.extend([0; 4]);
        entry.extend([0xff; 32]);
        let binary = binary_table(&entry);
        assert_eq!(binary.len(), 1);
        assert_eq!(binary[0].name, "factory");
        assert_eq!(binary[0].offset, Some(0x1_0000));
        assert!(binary[0].is_app());
        assert_eq!(pick(&binary, None), Some(0x3f_0000));
        assert_eq!(parse_size("4MB"), Some(4 * 1024 * 1024));
        assert_eq!(parse_size("1M"), Some(1024 * 1024));
        assert_eq!(parse_size("24K"), Some(24 * 1024));
        assert_eq!(parse_size("0x6000"), Some(0x6000));
        assert_eq!(parse_size("big"), None);
        let size = Size {
            flash: 10,
            ram: 1,
            app_partition: Some(9),
        };
        assert!(!size.fits());
        assert!(Size {
            app_partition: None,
            ..size
        }
        .fits());
    }

    #[test]
    fn the_table_read_from_the_board_matches_espflash_s_csv() {
        let bytes = include_bytes!("../../../tests/fixtures/flash-c6-partitions.bin");
        let csv = include_str!("../../../tests/fixtures/partitions-c6.csv");
        let read = binary_table(bytes);
        assert_eq!(read, csv_table(csv));
        assert_eq!(
            read.iter()
                .map(|p| (p.name.as_str(), p.subtype.as_str(), p.offset, p.size))
                .collect::<Vec<_>>(),
            [
                ("nvs", "nvs", Some(0x9000), 0x6000),
                ("phy_init", "phy", Some(0xf000), 0x1000),
                ("factory", "factory", Some(0x1_0000), 0x7f_0000),
            ]
        );
        assert_eq!(read[2].end(), Some(0x80_0000));
    }

    #[test]
    fn reserved_aliases_are_not_counted_as_ram() {
        let bytes = include_bytes!("../../../tests/fixtures/exception-s3.elf");
        let (_, ram) = measure(bytes, "xtensa-esp32s3-none-elf").unwrap();
        assert_eq!(ram, 0x400 + 0x138c + 0x970 + 0x18);
    }
}
