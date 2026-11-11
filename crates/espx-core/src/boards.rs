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
}

const NATIVE: Usb = Usb::ids(0x303a, 0x1001);
const CP210X: Usb = Usb::ids(0x10c4, 0xea60);

pub const BOARDS: &[Board] = &[
    Board { id: "xiao-esp32c6", name: "Seeed Studio XIAO ESP32C6", chip: "esp32c6", usb: &[NATIVE], led: Some(15), led_kind: "active-low", button: 9, uart_tx: 16, uart_rx: 17, link: "https://wiki.seeedstudio.com/xiao_esp32c6_getting_started/" },
    Board { id: "esp32-c6-devkitc-1", name: "ESP32-C6-DevKitC-1", chip: "esp32c6", usb: &[NATIVE, CP210X], led: Some(8), led_kind: "addressable RGB", button: 9, uart_tx: 16, uart_rx: 17, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32c6/esp32-c6-devkitc-1/user_guide.html" },
    Board { id: "esp32-s3-devkitc-1", name: "ESP32-S3-DevKitC-1 (initial revision)", chip: "esp32s3", usb: &[NATIVE, CP210X], led: Some(48), led_kind: "addressable RGB", button: 0, uart_tx: 43, uart_rx: 44, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s3/esp32-s3-devkitc-1/user_guide.html" },
    Board { id: "esp32-s3-devkitc-1-v1.1", name: "ESP32-S3-DevKitC-1 v1.1", chip: "esp32s3", usb: &[NATIVE, CP210X], led: Some(38), led_kind: "addressable RGB", button: 0, uart_tx: 43, uart_rx: 44, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s3/esp32-s3-devkitc-1/user_guide_v1.1.html" },
    Board { id: "esp32-c3-devkitm-1", name: "ESP32-C3-DevKitM-1", chip: "esp32c3", usb: &[CP210X], led: Some(8), led_kind: "addressable RGB", button: 9, uart_tx: 21, uart_rx: 20, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32c3/esp32-c3-devkitm-1/user_guide.html" },
    Board { id: "esp32-devkitc-v4", name: "ESP32-DevKitC V4", chip: "esp32", usb: &[CP210X], led: None, led_kind: "power LED only", button: 0, uart_tx: 1, uart_rx: 3, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32/esp32-devkitc/user_guide.html" },
    Board { id: "esp32-s2-saola-1", name: "ESP32-S2-Saola-1", chip: "esp32s2", usb: &[CP210X], led: Some(18), led_kind: "addressable RGB", button: 0, uart_tx: 43, uart_rx: 44, link: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s2/esp32-s2-saola-1/index.html" },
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
        assert_eq!(select(None, Some("xiao-esp32c6")).unwrap().id, "esp32c6");
        assert!(select(Some("esp32s3"), Some("xiao-esp32c6")).is_err());
        assert!(find("missing").is_err());
        assert!(identify(&NATIVE).is_none());
        assert!(identify(&CP210X).is_none());
        for (index, board) in BOARDS.iter().enumerate() {
            assert!(chips::find(board.chip).is_some());
            assert!(!BOARDS[..index].iter().any(|other| other.id == board.id));
        }
    }
}
