use crate::size::{self, Partition};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const TABLE_OFFSET: u64 = 0x8000;
pub const TABLE_SIZE: u64 = 0xC00;
pub const APP_HEAD: u64 = 0x1000;
pub const IMAGE_MAGIC: u8 = 0xE9;
pub const DESCRIPTOR_MAGIC: u32 = 0xABCD_5432;
const HEADER: usize = 24;
const SEGMENT_HEADER: usize = 8;
const DESCRIPTOR: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct AppImage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chip: Option<String>,
    pub segments: u8,
    pub entry: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flash_size: Option<u64>,
    pub hash_appended: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descriptor: Option<AppDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct AppDescriptor {
    pub project: String,
    pub version: String,
    pub time: String,
    pub date: String,
    pub idf_version: String,
    pub secure_version: u32,
    pub elf_sha256: String,
}

impl AppDescriptor {
    pub fn has_hash(&self) -> bool {
        self.elf_sha256.bytes().any(|digit| digit != b'0')
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "identity")]
pub enum Identity {
    CurrentBuild,
    OtherBuild { project: String, version: String },
    Other { project: String, version: String },
    NoDescriptor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct BoardFlash {
    pub partitions: Vec<Partition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_partition: Option<Partition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<AppImage>,
    #[serde(flatten)]
    pub identity: Identity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flash_size: Option<u64>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn text(bytes: &[u8], at: usize, length: usize) -> String {
    let field = bytes.get(at..at + length).unwrap_or_default();
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).trim().to_string()
}

pub fn chip_of(id: u16) -> Option<&'static str> {
    Some(match id {
        0 => "esp32",
        2 => "esp32s2",
        5 => "esp32c3",
        9 => "esp32s3",
        12 => "esp32c2",
        13 => "esp32c6",
        16 => "esp32h2",
        20 => "esp32c61",
        23 => "esp32c5",
        _ => return None,
    })
}

fn flash_size_of(code: u8) -> Option<u64> {
    (code <= 7).then(|| (1024 * 1024) << code)
}

pub fn parse_descriptor(bytes: &[u8]) -> Option<AppDescriptor> {
    if word(bytes, 0)? != DESCRIPTOR_MAGIC || bytes.len() < DESCRIPTOR {
        return None;
    }
    Some(AppDescriptor {
        secure_version: word(bytes, 4)?,
        version: text(bytes, 16, 32),
        project: text(bytes, 48, 32),
        time: text(bytes, 80, 16),
        date: text(bytes, 96, 16),
        idf_version: text(bytes, 112, 32),
        elf_sha256: crate::fetch::hex(bytes.get(144..176)?),
    })
}

pub fn parse_app(bytes: &[u8]) -> Option<AppImage> {
    if bytes.len() < HEADER || bytes[0] != IMAGE_MAGIC {
        return None;
    }
    let descriptor = bytes
        .get(HEADER + SEGMENT_HEADER..)
        .and_then(parse_descriptor);
    Some(AppImage {
        chip: chip_of(u16::from_le_bytes([bytes[12], bytes[13]])).map(str::to_string),
        segments: bytes[1],
        entry: u64::from(word(bytes, 4)?),
        flash_size: flash_size_of(bytes[3] >> 4),
        hash_appended: bytes[23] == 1,
        descriptor,
    })
}

pub fn app_partition(partitions: &[Partition]) -> Option<&Partition> {
    partitions
        .iter()
        .find(|partition| partition.is_app() && partition.subtype == "factory")
        .or_else(|| partitions.iter().find(|partition| partition.is_app()))
}

pub fn identify(descriptor: Option<&AppDescriptor>, project: Option<(&str, &str)>) -> Identity {
    let Some(descriptor) = descriptor else {
        return Identity::NoDescriptor;
    };
    let named = || (descriptor.project.clone(), descriptor.version.clone());
    match project {
        Some((_, sha256)) if descriptor.has_hash() && descriptor.elf_sha256 == sha256 => {
            Identity::CurrentBuild
        }
        Some((name, _)) if descriptor.project == name => {
            let (project, version) = named();
            Identity::OtherBuild { project, version }
        }
        _ => {
            let (project, version) = named();
            Identity::Other { project, version }
        }
    }
}

pub fn board_flash(table: &[u8], app: Option<&[u8]>, project: Option<(&str, &str)>) -> BoardFlash {
    let partitions = size::binary_table(table);
    let image = app.and_then(parse_app);
    BoardFlash {
        app_partition: app_partition(&partitions).cloned(),
        identity: identify(
            image.as_ref().and_then(|image| image.descriptor.as_ref()),
            project,
        ),
        flash_size: image.as_ref().and_then(|image| image.flash_size),
        partitions,
        image,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &[u8] = include_bytes!("../../../tests/fixtures/flash-c6-partitions.bin");
    const APP: &[u8] = include_bytes!("../../../tests/fixtures/flash-c6-app-head.bin");
    const SAVED: &[u8] = include_bytes!("../../../tests/fixtures/memtest-c6.bin");
    const ELF_SHA: &str = "afbdd7c0fa50c40f6527b3dd2be147d35b27857823aaf55d22f51d043803e899";

    #[test]
    fn the_board_s_app_header_and_descriptor_parse() {
        let image = parse_app(APP).unwrap();
        assert_eq!(image.chip.as_deref(), Some("esp32c6"));
        assert_eq!(image.segments, 4);
        assert_eq!(image.flash_size, Some(8 * 1024 * 1024));
        assert!(image.hash_appended);
        let descriptor = image.descriptor.unwrap();
        assert_eq!(descriptor.project, "memtest");
        assert_eq!(descriptor.version, "0.1.0");
        assert_eq!(descriptor.date, "2026-11-21");
        assert_eq!(descriptor.idf_version, "0.0.0");
        assert_eq!(descriptor.elf_sha256, ELF_SHA);
        assert!(descriptor.has_hash());
        assert_eq!(parse_app(SAVED).unwrap().flash_size, Some(4 * 1024 * 1024));
        assert!(parse_app(&[0xff; 64]).is_none());
        assert!(parse_descriptor(&[0; 300]).is_none());
    }

    #[test]
    fn the_elf_s_hash_names_the_build_the_board_runs() {
        let elf = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/memtest-c6.elf"),
        )
        .unwrap();
        assert_eq!(crate::fetch::sha256_bytes(&elf), ELF_SHA);
        let flash = board_flash(TABLE, Some(APP), Some(("memtest", ELF_SHA)));
        assert_eq!(flash.identity, Identity::CurrentBuild);
        assert_eq!(flash.app_partition.unwrap().offset, Some(0x1_0000));
        assert_eq!(flash.partitions.len(), 3);
        assert_eq!(flash.flash_size, Some(8 * 1024 * 1024));
        let other = "0".repeat(63) + "1";
        assert_eq!(
            board_flash(TABLE, Some(APP), Some(("memtest", &other))).identity,
            Identity::OtherBuild {
                project: "memtest".into(),
                version: "0.1.0".into()
            }
        );
        assert_eq!(
            board_flash(TABLE, Some(APP), Some(("blinky", &other))).identity,
            Identity::Other {
                project: "memtest".into(),
                version: "0.1.0".into()
            }
        );
        assert_eq!(
            board_flash(TABLE, Some(APP), None).identity,
            Identity::Other {
                project: "memtest".into(),
                version: "0.1.0".into()
            }
        );
        assert_eq!(
            board_flash(TABLE, Some(&[0xff; 4096]), None).identity,
            Identity::NoDescriptor
        );
        let json = serde_json::to_value(board_flash(TABLE, Some(APP), Some(("memtest", ELF_SHA))))
            .unwrap();
        assert_eq!(json["identity"], "current_build");
    }

    #[test]
    fn a_descriptor_without_a_hash_is_matched_by_name() {
        let mut bytes = APP.to_vec();
        bytes[32 + 144..32 + 176].fill(0);
        let descriptor = parse_app(&bytes).unwrap().descriptor.unwrap();
        assert!(!descriptor.has_hash());
        assert_eq!(
            identify(Some(&descriptor), Some(("memtest", &"0".repeat(64)))),
            Identity::OtherBuild {
                project: "memtest".into(),
                version: "0.1.0".into()
            }
        );
    }
}
