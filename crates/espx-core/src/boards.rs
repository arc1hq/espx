use crate::chips::{self, Chip};
use crate::espflash::Usb;
use crate::Error;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Board {
    pub id: &'static str,
    pub name: &'static str,
    pub chip: &'static str,
    pub usb: &'static [Usb],
    pub led: Option<u8>,
    pub led_kind: &'static str,
    pub button: u8,
    pub uart_tx: u8,
    pub uart_rx: u8,
    pub link: &'static str,
    pub headers: &'static [Header],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Header {
    pub name: &'static str,
    pub pins: &'static [HeaderPin],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct HeaderPin {
    pub label: &'static str,
    pub role: PinRole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinRole {
    Gpio(u8),
    Power,
    Ground,
    Other,
}

impl HeaderPin {
    pub fn gpio(&self) -> Option<u8> {
        match self.role {
            PinRole::Gpio(gpio) => Some(gpio),
            PinRole::Power | PinRole::Ground | PinRole::Other => None,
        }
    }
}

const fn gpio(label: &'static str, gpio: u8) -> HeaderPin {
    HeaderPin {
        label,
        role: PinRole::Gpio(gpio),
    }
}

const fn power(label: &'static str) -> HeaderPin {
    HeaderPin {
        label,
        role: PinRole::Power,
    }
}

const GND: HeaderPin = HeaderPin {
    label: "GND",
    role: PinRole::Ground,
};

const fn other(label: &'static str) -> HeaderPin {
    HeaderPin {
        label,
        role: PinRole::Other,
    }
}

#[rustfmt::skip]
const C6_DEVKITC: &[Header] = &[
    Header { name: "J1", pins: &[
        power("3V3"), other("RST"), gpio("4", 4), gpio("5", 5), gpio("6", 6), gpio("7", 7),
        gpio("0", 0), gpio("1", 1), gpio("8", 8), gpio("10", 10), gpio("11", 11), gpio("2", 2),
        gpio("3", 3), power("5V"), GND, other("NC"),
    ] },
    Header { name: "J3", pins: &[
        GND, gpio("TX", 16), gpio("RX", 17), gpio("15", 15), gpio("23", 23), gpio("22", 22),
        gpio("21", 21), gpio("20", 20), gpio("19", 19), gpio("18", 18), gpio("9", 9), GND,
        gpio("13", 13), gpio("12", 12), GND, other("NC"),
    ] },
];

#[rustfmt::skip]
const XIAO_C6: &[Header] = &[
    Header { name: "Left", pins: &[
        gpio("D0", 0), gpio("D1", 1), gpio("D2", 2), gpio("D3", 21), gpio("D4", 22),
        gpio("D5", 23), gpio("D6", 16),
    ] },
    Header { name: "Right", pins: &[
        power("5V"), GND, power("3V3"), gpio("D10", 18), gpio("D9", 20), gpio("D8", 19),
        gpio("D7", 17),
    ] },
];

#[rustfmt::skip]
const S3_DEVKITC: &[Header] = &[
    Header { name: "J1", pins: &[
        power("3V3"), power("3V3"), other("RST"), gpio("4", 4), gpio("5", 5), gpio("6", 6),
        gpio("7", 7), gpio("15", 15), gpio("16", 16), gpio("17", 17), gpio("18", 18),
        gpio("8", 8), gpio("3", 3), gpio("46", 46), gpio("9", 9), gpio("10", 10),
        gpio("11", 11), gpio("12", 12), gpio("13", 13), gpio("14", 14), power("5V"), GND,
    ] },
    Header { name: "J3", pins: &[
        GND, gpio("TX", 43), gpio("RX", 44), gpio("1", 1), gpio("2", 2), gpio("42", 42),
        gpio("41", 41), gpio("40", 40), gpio("39", 39), gpio("38", 38), gpio("37", 37),
        gpio("36", 36), gpio("35", 35), gpio("0", 0), gpio("45", 45), gpio("48", 48),
        gpio("47", 47), gpio("21", 21), gpio("20", 20), gpio("19", 19), GND, GND,
    ] },
];

const NATIVE: Usb = Usb::ids(0x303a, 0x1001);
const CP210X: Usb = Usb::ids(0x10c4, 0xea60);

pub const BOARDS: &[Board] = &[
    Board { id: "xiao-esp32c6", name: "Seeed Studio XIAO ESP32C6", chip: "esp32c6", usb: &[NATIVE], led: Some(15), led_kind: "active-low", button: 9, uart_tx: 16, uart_rx: 17, link: "https://wiki.seeedstudio.com/xiao_esp32c6_getting_started/", headers: XIAO_C6 },
    Board { id: "esp32-c6-devkitc-1", name: "ESP32-C6-DevKitC-1", chip: "esp32c6", usb: &[NATIVE, CP210X], led: Some(8), led_kind: "addressable RGB", button: 9, uart_tx: 16, uart_rx: 17, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32c6/esp32-c6-devkitc-1/user_guide.html", headers: C6_DEVKITC },
    Board { id: "esp32-s3-devkitc-1", name: "ESP32-S3-DevKitC-1 (initial revision)", chip: "esp32s3", usb: &[NATIVE, CP210X], led: Some(48), led_kind: "addressable RGB", button: 0, uart_tx: 43, uart_rx: 44, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s3/esp32-s3-devkitc-1/user_guide_v1.0.html", headers: S3_DEVKITC },
    Board { id: "esp32-s3-devkitc-1-v1.1", name: "ESP32-S3-DevKitC-1 v1.1", chip: "esp32s3", usb: &[NATIVE, CP210X], led: Some(38), led_kind: "addressable RGB", button: 0, uart_tx: 43, uart_rx: 44, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s3/esp32-s3-devkitc-1/user_guide_v1.1.html", headers: S3_DEVKITC },
    Board { id: "esp32-c3-devkitm-1", name: "ESP32-C3-DevKitM-1", chip: "esp32c3", usb: &[CP210X], led: Some(8), led_kind: "addressable RGB", button: 9, uart_tx: 21, uart_rx: 20, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32c3/esp32-c3-devkitm-1/user_guide.html", headers: &[] },
    Board { id: "esp32-devkitc-v4", name: "ESP32-DevKitC V4", chip: "esp32", usb: &[CP210X], led: None, led_kind: "power LED only", button: 0, uart_tx: 1, uart_rx: 3, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32/esp32-devkitc/user_guide.html", headers: &[] },
    Board { id: "esp32-s2-saola-1", name: "ESP32-S2-Saola-1", chip: "esp32s2", usb: &[CP210X], led: Some(18), led_kind: "addressable RGB", button: 0, uart_tx: 43, uart_rx: 44, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s2/esp32-s2-saola-1/index.html", headers: &[] },
];

pub fn find(id: &str) -> Result<&'static Board, Error> {
    BOARDS
        .iter()
        .find(|board| board.id == id)
        .ok_or_else(|| Error::UnknownBoard(id.into()))
}

pub fn identify(usb: &Usb) -> Option<&'static Board> {
    if usb.same_model(&NATIVE) || matches!(usb.vid, 0x10c4 | 0x1a86 | 0x0403 | 0x067b) {
        return None;
    }
    let mut matches = BOARDS
        .iter()
        .filter(|board| board.usb.iter().any(|known| known.same_model(usb)));
    let board = matches.next()?;
    matches.next().is_none().then_some(board)
}

pub fn select(chip: Option<&str>, board: Option<&str>) -> Result<&'static Chip, Error> {
    let board = board.map(find).transpose()?;
    if let (Some(chip), Some(board)) = (chip, board) {
        if chip != board.chip {
            return Err(Error::BoardChipMismatch {
                board: board.id.into(),
                chip: chip.into(),
            });
        }
    }
    let id = board
        .map(|board| board.chip)
        .or(chip)
        .unwrap_or(chips::DEFAULT);
    chips::find(id).ok_or_else(|| Error::UnknownChip(id.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn board_selection_and_shared_usb_are_unambiguous() {
        let xiao = find("xiao-esp32c6").unwrap();
        assert_eq!(
            xiao.headers
                .iter()
                .map(|h| h.pins.len())
                .collect::<Vec<_>>(),
            [7, 7]
        );
        let devkit = find("esp32-c6-devkitc-1").unwrap();
        assert_eq!(devkit.headers[1].pins[1], gpio("TX", 16));
        assert_eq!(
            devkit.headers.iter().map(|h| h.pins.len()).sum::<usize>(),
            32
        );
        let s3 = find("esp32-s3-devkitc-1-v1.1").unwrap();
        assert_eq!(
            s3.headers.iter().map(|h| h.pins.len()).collect::<Vec<_>>(),
            [22, 22]
        );
        assert_eq!(s3.headers, find("esp32-s3-devkitc-1").unwrap().headers);
        assert!(s3.headers[1].pins.contains(&gpio("38", 38)));
        assert_eq!(select(None, Some("xiao-esp32c6")).unwrap().id, "esp32c6");
        assert!(select(Some("esp32s3"), Some("xiao-esp32c6")).is_err());
        assert!(find("missing").is_err());
        assert!(identify(&NATIVE).is_none());
        assert!(identify(&CP210X).is_none());
        for (index, board) in BOARDS.iter().enumerate() {
            let chip = chips::find(board.chip).unwrap();
            for header in board.headers {
                for pin in header.pins {
                    if let Some(gpio) = pin.gpio() {
                        let map = crate::gpio::map(chip.id).unwrap();
                        assert!(map.exists(gpio), "{} has no GPIO{gpio}", chip.name);
                    }
                }
            }
            assert!(chips::find(board.chip).is_some());
            assert!(!BOARDS[..index].iter().any(|other| other.id == board.id));
        }
    }
}
