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

fn mentions(lines: &[String], markers: &[&str]) -> bool {
    lines
        .iter()
        .any(|line| markers.iter().any(|marker| line.contains(marker)))
}

pub fn connection_failed(lines: &[String]) -> bool {
    mentions(lines, NO_SYNC)
}

pub fn board_missing(error: &Error, lines: &[String]) -> bool {
    match error {
        Error::PortRequired { ports } => ports.is_empty(),
        Error::BoardNotAttached(_) => true,
        Error::BoardUnreachable { detail, .. } => {
            detail.contains("not found")
                || detail.contains("No such file")
                || mentions(std::slice::from_ref(detail), GONE)
        }
        _ => mentions(lines, GONE),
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
