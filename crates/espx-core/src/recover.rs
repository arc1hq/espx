use crate::error::Error;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const RETRY_BAUD: u32 = 115_200;

const NO_SYNC: &[&str] = &[
    "Error while connecting to device",
    "Failed to connect to the device",
    "Download mode successfully detected, but getting no sync reply",
    "Timeout while running",
    "espflash::connection",
    "espflash::flash_connect",
];

const GONE: &[&str] = &[
    "Serial port not found",
    "Failed to open serial port",
    "espflash::serial_not_found",
    "espflash::no_serial",
];

const BUSY: &[&str] = &["Device or resource busy", "Resource busy"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HumanAction {
    DownloadMode,
    Replug,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct NeedsHuman {
    pub action: HumanAction,
    pub message: String,
}

impl NeedsHuman {
    pub fn new(action: HumanAction) -> NeedsHuman {
        let message = match action {
            HumanAction::DownloadMode => "espx could not get the bootloader to answer, also at 115200 baud. Ask a person to hold BOOT, tap RESET, release BOOT, and then flash again.",
            HumanAction::Replug => "the board is not on the USB bus. Ask a person to plug it in (or unplug and replug it) with a data cable, then try again.",
        };
        NeedsHuman {
            action,
            message: message.to_string(),
        }
    }
}

pub struct Flashed {
    pub result: Result<(), Error>,
    pub lines: Vec<String>,
    pub retried: bool,
}

impl Flashed {
    pub fn needs_human(&self) -> Option<NeedsHuman> {
        match &self.result {
            Ok(()) | Err(Error::Interrupted) => None,
            Err(error) => diagnose(error, &self.lines, self.retried),
        }
    }
}

pub fn flash_with_retry(
    baud: Option<u32>,
    before_retry: impl FnOnce() -> bool,
    mut attempt: impl FnMut(Option<u32>, &mut Vec<String>) -> Result<(), Error>,
) -> Flashed {
    let mut lines = Vec::new();
    let mut result = attempt(baud, &mut lines);
    let mut retried = baud == Some(RETRY_BAUD);
    if matches!(&result, Err(error) if !matches!(error, Error::Interrupted))
        && connection_failed(&lines)
        && !retried
        && before_retry()
    {
        lines.clear();
        result = attempt(Some(RETRY_BAUD), &mut lines);
        retried = true;
    }
    Flashed {
        result,
        lines,
        retried,
    }
}

fn mentions(lines: &[String], markers: &[&str]) -> bool {
    lines
        .iter()
        .any(|line| markers.iter().any(|marker| line.contains(marker)))
}

pub fn port_busy(lines: &[String]) -> bool {
    mentions(lines, BUSY)
}

pub fn busy_port(lines: &[String], port: &str) -> Option<Error> {
    BUSY.iter()
        .find(|marker| mentions(lines, &[marker]))
        .map(|marker| Error::BoardUnreachable {
            port: Some(port.to_string()),
            detail: (*marker).to_string(),
        })
}

pub fn connection_failed(lines: &[String]) -> bool {
    mentions(lines, NO_SYNC) && !port_busy(lines)
}

pub fn board_missing(error: &Error, lines: &[String]) -> bool {
    match error {
        Error::PortRequired { ports } => ports.is_empty(),
        Error::BoardNotAttached(_) => true,
        Error::BoardUnreachable { detail, .. } => {
            let detail = std::slice::from_ref(detail);
            !port_busy(detail)
                && (detail[0].contains("not found")
                    || detail[0].contains("No such file")
                    || mentions(detail, GONE))
        }
        _ => mentions(lines, GONE) && !port_busy(lines),
    }
}

pub fn diagnose(error: &Error, lines: &[String], retried: bool) -> Option<NeedsHuman> {
    if board_missing(error, lines) {
        return Some(NeedsHuman::new(HumanAction::Replug));
    }
    (retried && connection_failed(lines)).then(|| NeedsHuman::new(HumanAction::DownloadMode))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn a_silent_bootloader_needs_a_person_only_after_the_retry() {
        let output =
            lines("Error: espflash::connection_failed\n  × Error while connecting to device");
        assert!(connection_failed(&output));
        let error = Error::CommandFailed("cargo espflash flash failed (exit code 1)".into());
        assert_eq!(diagnose(&error, &output, false), None);
        let needs = diagnose(&error, &output, true).unwrap();
        assert_eq!(needs.action, HumanAction::DownloadMode);
        assert!(needs.message.contains("BOOT"));
        assert_eq!(
            serde_json::to_value(&needs).unwrap()["action"],
            "download_mode"
        );
    }

    #[test]
    fn a_silent_bootloader_is_tried_once_more_at_the_retry_baud() {
        let silent = "  × Error while connecting to device";
        let mut bauds = Vec::new();
        let flashed = flash_with_retry(
            Some(921_600),
            || true,
            |baud, lines| {
                bauds.push(baud);
                lines.push(silent.to_string());
                Err(Error::CommandFailed("x".into()))
            },
        );
        assert_eq!(bauds, [Some(921_600), Some(RETRY_BAUD)]);
        assert!(flashed.retried);
        assert_eq!(
            flashed.needs_human().map(|needs| needs.action),
            Some(HumanAction::DownloadMode)
        );
        let mut tries = 0;
        let flashed = flash_with_retry(
            None,
            || false,
            |_, lines| {
                tries += 1;
                lines.push(silent.to_string());
                Err(Error::CommandFailed("x".into()))
            },
        );
        assert_eq!(tries, 1);
        assert_eq!(flashed.needs_human(), None);
        let flashed = flash_with_retry(None, || true, |_, _| Err(Error::Interrupted));
        assert!(!flashed.retried);
        assert_eq!(flashed.needs_human(), None);
        let flashed = flash_with_retry(None, || true, |_, _| Ok(()));
        assert!(flashed.result.is_ok() && flashed.needs_human().is_none());
    }

    #[test]
    fn a_port_another_program_holds_is_neither_retried_nor_a_replug() {
        let output = lines(include_str!("../../../tests/fixtures/flash-busy-c6.txt"));
        assert!(port_busy(&output));
        assert!(!connection_failed(&output));
        let error = Error::CommandFailed("cargo espflash flash failed (exit code 1)".into());
        assert_eq!(diagnose(&error, &output, false), None);
        let mut tries = 0;
        let flashed = flash_with_retry(
            None,
            || true,
            |_, seen| {
                tries += 1;
                seen.extend(output.iter().cloned());
                Err(Error::CommandFailed("x".into()))
            },
        );
        assert_eq!(tries, 1);
        assert_eq!(flashed.needs_human(), None);
        let busy = Error::BoardUnreachable {
            port: Some("/dev/cu.usbmodem2101".into()),
            detail: "Device or resource busy".into(),
        };
        assert_eq!(diagnose(&busy, &[], false), None);
        let explained = busy_port(&output, "/dev/cu.usbmodem2101").unwrap();
        assert_eq!(explained.code(), crate::error::ErrorCode::BoardUnreachable);
        assert!(explained.to_string().contains("Device or resource busy"));
        assert!(busy_port(&lines("  × Error while connecting to device"), "/dev/x").is_none());
    }

    #[test]
    fn a_missing_board_asks_for_a_cable_and_compile_errors_ask_for_nothing() {
        let none = Error::PortRequired { ports: Vec::new() };
        assert_eq!(
            diagnose(&none, &[], false).map(|n| n.action),
            Some(HumanAction::Replug)
        );
        let gone = lines("  × Serial port not found");
        let error = Error::CommandFailed("x".into());
        assert_eq!(
            diagnose(&error, &gone, false).map(|n| n.action),
            Some(HumanAction::Replug)
        );
        let compile = lines("error[E0425]: cannot find value `x` in this scope");
        assert_eq!(diagnose(&error, &compile, true), None);
        assert_eq!(
            diagnose(&Error::BoardNotAttached("58:8C".into()), &[], false).map(|n| n.action),
            Some(HumanAction::Replug)
        );
        let several = Error::PortRequired {
            ports: vec!["/dev/a".into(), "/dev/b".into()],
        };
        assert_eq!(diagnose(&several, &[], true), None);
    }
}
