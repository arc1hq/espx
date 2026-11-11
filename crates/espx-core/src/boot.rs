use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BootReason {
    PowerOn,
    Software,
    Watchdog,
    Brownout,
    Panic,
    DeepSleep,
    External,
    Usb,
    Unknown,
}

impl BootReason {
    pub fn describe(self) -> &'static str {
        match self {
            BootReason::PowerOn => "power-on",
            BootReason::Software => "software reset",
            BootReason::Watchdog => "watchdog reset",
            BootReason::Brownout => "brownout reset",
            BootReason::Panic => "reset after a panic",
            BootReason::DeepSleep => "wake from deep sleep",
            BootReason::External => "external reset",
            BootReason::Usb => "reset over USB",
            BootReason::Unknown => "unknown reset",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rom {
    Classic,
    #[default]
    Modern,
}

impl Rom {
    pub fn announced_by(line: &str) -> Option<Rom> {
        let line = line.trim_start();
        if line.starts_with("ets ") {
            Some(Rom::Classic)
        } else if line.starts_with("ESP-ROM:") {
            Some(Rom::Modern)
        } else {
            None
        }
    }
}

pub fn parse(line: &str, rom: Rom) -> Option<(BootReason, Option<u32>)> {
    let rest = line.trim().strip_prefix("rst:")?;
    let code = rest
        .strip_prefix("0x")
        .or_else(|| rest.strip_prefix("0X"))
        .and_then(|hex| {
            let end = hex
                .find(|c: char| !c.is_ascii_hexdigit())
                .unwrap_or(hex.len());
            u32::from_str_radix(&hex[..end], 16).ok()
        });
    Some((code.map_or(BootReason::Unknown, |c| reason(c, rom)), code))
}

pub fn reason(code: u32, rom: Rom) -> BootReason {
    match (rom, code) {
        (_, 0x01) => BootReason::PowerOn,
        (_, 0x03 | 0x0c) | (Rom::Modern, 0x0e) => BootReason::Software,
        (_, 0x05) => BootReason::DeepSleep,
        (_, 0x06) | (Rom::Classic, 0x0e) | (Rom::Modern, 0x18) => BootReason::External,
        (_, 0x07..=0x09 | 0x0b | 0x0d | 0x10)
        | (Rom::Classic, 0x04)
        | (Rom::Modern, 0x11 | 0x12) => BootReason::Watchdog,
        (_, 0x0f) | (Rom::Modern, 0x17) => BootReason::Brownout,
        (Rom::Modern, 0x15 | 0x16) => BootReason::Usb,
        _ => BootReason::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rom_banner_names_the_reset() {
        assert_eq!(
            parse(
                "rst:0x15 (USB_UART_HPSYS),boot:0x6c (SPI_FAST_FLASH_BOOT)",
                Rom::Modern
            ),
            Some((BootReason::Usb, Some(0x15)))
        );
        assert_eq!(
            parse(
                "rst:0x1 (POWERON_RESET),boot:0x13 (SPI_FAST_FLASH_BOOT)",
                Rom::Classic
            ),
            Some((BootReason::PowerOn, Some(1)))
        );
        assert_eq!(
            parse("rst:??", Rom::Modern),
            Some((BootReason::Unknown, None))
        );
        assert_eq!(parse("I (23) boot: rst:0x1", Rom::Modern), None);
        assert_eq!(parse("load:0x40875730,len:0x175c", Rom::Modern), None);
    }

    #[test]
    fn codes_mean_different_things_on_the_original_esp32() {
        assert_eq!(reason(0x04, Rom::Classic), BootReason::Watchdog);
        assert_eq!(reason(0x04, Rom::Modern), BootReason::Unknown);
        assert_eq!(reason(0x0e, Rom::Classic), BootReason::External);
        assert_eq!(reason(0x0e, Rom::Modern), BootReason::Software);
        assert_eq!(reason(0x15, Rom::Classic), BootReason::Unknown);
        assert_eq!(reason(0x07, Rom::Modern), BootReason::Watchdog);
        assert_eq!(reason(0x10, Rom::Classic), BootReason::Watchdog);
        assert_eq!(reason(0x0f, Rom::Classic), BootReason::Brownout);
        assert_eq!(reason(0x17, Rom::Modern), BootReason::Brownout);
        assert_eq!(reason(0x03, Rom::Modern), BootReason::Software);
        assert_eq!(reason(0x0c, Rom::Classic), BootReason::Software);
        assert_eq!(reason(0x05, Rom::Modern), BootReason::DeepSleep);
        assert_eq!(reason(0x99, Rom::Modern), BootReason::Unknown);
    }

    #[test]
    fn the_first_rom_line_tells_the_family() {
        assert_eq!(
            Rom::announced_by("ESP-ROM:esp32c6-20220919"),
            Some(Rom::Modern)
        );
        assert_eq!(
            Rom::announced_by("ets Jun  8 2016 00:22:57"),
            Some(Rom::Classic)
        );
        assert_eq!(Rom::announced_by("Build:Sep 19 2022"), None);
        assert_eq!(BootReason::Usb.describe(), "reset over USB");
    }
}
