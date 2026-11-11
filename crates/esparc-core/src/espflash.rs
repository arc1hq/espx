use crate::error::Error;
use crate::exec::{self, Sink};
use crate::lease::Lease;
use crate::tools::Tool;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Usb {
    pub vid: u16,
    pub pid: u16,
}

impl Usb {
    pub fn interface(self) -> Option<&'static str> {
        match self.vid {
            0x303A => Some("native USB"),
            0x10C4 => Some("CP210x bridge"),
            0x1A86 => Some("CH34x bridge"),
            0x0403 => Some("FTDI bridge"),
            0x067B => Some("PL2303 bridge"),
            _ => None,
        }
    }

    pub fn describe(self) -> String {
        self.interface().map_or_else(
            || format!("{:04X}:{:04X}", self.vid, self.pid),
            str::to_string,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Port {
    pub path: String,
    pub usb: Option<Usb>,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct BoardInfo {
    pub chip: String,
    pub revision: Option<String>,
    pub crystal: Option<String>,
    pub flash_size: Option<String>,
    pub features: Option<String>,
    pub mac: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Device {
    pub port: Port,
    pub board: Option<BoardInfo>,
    pub error: Option<String>,
    pub lease: Option<Lease>,
}

pub fn parse_list_ports(stdout: &str) -> Vec<Port> {
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if !line.starts_with('/') {
                return None;
            }
            let (path, rest) = match line.split_once(char::is_whitespace) {
                Some((path, rest)) => (path, rest.trim()),
                None => (line, ""),
            };
            let (usb, description) = split_usb(rest);
            Some(Port {
                path: path.to_string(),
                usb,
                description: description.to_string(),
                board_id: usb
                    .and_then(crate::boards::identify)
                    .map(|board| board.id.to_string()),
            })
        })
        .collect()
}

fn split_usb(rest: &str) -> (Option<Usb>, &str) {
    let Some((head, tail)) = rest.split_once(char::is_whitespace) else {
        return (None, rest);
    };
    let Some((pid, vid)) = head.split_once(':') else {
        return (None, rest);
    };
    match (u16::from_str_radix(pid, 16), u16::from_str_radix(vid, 16)) {
        (Ok(pid), Ok(vid)) => (Some(Usb { vid, pid }), tail.trim()),
        _ => (None, rest),
    }
}

pub fn parse_board_info(text: &str) -> Option<BoardInfo> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix(key)?.strip_prefix(':')?.trim();
            (!rest.is_empty()).then(|| rest.to_string())
        })
    };

    let chip_line = value("Chip type")?;
    let (chip, revision) = match chip_line.split_once('(') {
        Some((chip, rest)) => (
            chip.trim().to_string(),
            Some(
                rest.trim_end_matches(')')
                    .trim_start_matches("revision")
                    .trim()
                    .to_string(),
            ),
        ),
        None => (chip_line.trim().to_string(), None),
    };

    Some(BoardInfo {
        chip,
        revision: revision.filter(|r| !r.is_empty()),
        crystal: value("Crystal frequency"),
        flash_size: value("Flash size"),
        features: value("Features"),
        mac: value("MAC address"),
    })
}

fn port_args<'a>(port: Option<&'a str>, args: &mut Vec<&'a str>) {
    if let Some(port) = port {
        args.push("--port");
        args.push(port);
    }
}

pub fn parse_error(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let described = lines
        .iter()
        .find_map(|line| line.strip_prefix('\u{d7}'))
        .map(str::trim);
    let coded = lines
        .iter()
        .find_map(|line| line.strip_prefix("Error:"))
        .map(str::trim);
    described
        .or(coded)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn board_error(port: Option<&str>, output: &std::process::Output) -> Error {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    Error::BoardUnreachable {
        port: port.map(str::to_string),
        detail: parse_error(&text)
            .unwrap_or_else(|| format!("espflash exited with {}", output.status)),
    }
}

pub fn parse_pinned_port(ports_toml: &str) -> Option<String> {
    crate::cargo::toml_string(ports_toml, "connection", "serial")
}

pub fn pinned_port(project: &Path) -> Option<String> {
    std::fs::read_to_string(project.join("espflash_ports.toml"))
        .ok()
        .and_then(|text| parse_pinned_port(&text))
}

pub fn dev_ports(ports: Vec<Port>) -> Vec<Port> {
    let paths: Vec<String> = ports.iter().map(|p| p.path.clone()).collect();
    ports
        .into_iter()
        .filter(|port| port.usb.is_some())
        .filter(|port| {
            port.path
                .strip_prefix("/dev/tty.")
                .is_none_or(|name| !paths.iter().any(|p| p == &format!("/dev/cu.{name}")))
        })
        .collect()
}

pub fn pick_port(project: Option<&Path>) -> Result<String, Error> {
    if let Some(port) = project.and_then(pinned_port) {
        return Ok(port);
    }
    let ports = dev_ports(list_ports(false)?);
    match ports.as_slice() {
        [one] => Ok(one.path.clone()),
        _ => Err(Error::PortRequired {
            ports: ports.into_iter().map(|p| p.path).collect(),
        }),
    }
}

pub fn list_ports(all: bool) -> Result<Vec<Port>, Error> {
    let mut args = vec!["list-ports"];
    if all {
        args.push("--list-all-ports");
    }
    let output = exec::capture(Tool::Espflash.path(), &args, None, None)?;
    exec::check_status(output.status, "espflash list-ports")?;
    Ok(parse_list_ports(&String::from_utf8_lossy(&output.stdout)))
}

pub fn board_info(port: Option<&str>) -> Result<BoardInfo, Error> {
    let mut args = vec!["board-info", "--non-interactive"];
    port_args(port, &mut args);
    let output = exec::capture(Tool::Espflash.path(), &args, None, None)?;
    if !output.status.success() {
        if output.status.code().is_none() {
            return Err(Error::Interrupted);
        }
        return Err(board_error(port, &output));
    }
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_board_info(&text).ok_or_else(|| board_error(port, &output))
}

pub fn erase_flash(port: Option<&str>, sink: Sink) -> Result<(), Error> {
    let mut args = vec!["erase-flash", "--non-interactive"];
    port_args(port, &mut args);
    let status = exec::run(Tool::Espflash.path(), &args, None, None, sink)?;
    exec::check_status(status, "espflash erase-flash")
}

fn monitor_args(
    port: Option<&str>,
    baud: Option<u32>,
    elf: Option<&Path>,
    defmt: bool,
    interactive: bool,
    extra: &[String],
) -> Vec<String> {
    let mut args = vec!["monitor".to_string()];
    if let Some(baud) = baud {
        args.extend(["--monitor-baud".to_string(), baud.to_string()]);
    }
    if let Some(port) = port {
        args.extend(["--port".to_string(), port.to_string()]);
    }
    if !interactive {
        args.push("--non-interactive".to_string());
    }
    if let Some(elf) = elf {
        args.extend(["--elf".to_string(), elf.display().to_string()]);
    }
    if defmt {
        args.extend(["--log-format".to_string(), "defmt".to_string()]);
    }
    args.extend(extra.iter().cloned());
    args
}

pub fn monitor(
    port: Option<&str>,
    baud: Option<u32>,
    elf: Option<&Path>,
    defmt: bool,
    interactive: bool,
    extra: &[String],
) -> Result<(), Error> {
    let args = monitor_args(port, baud, elf, defmt, interactive, extra);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let status = exec::run(Tool::Espflash.path(), &args, None, None, Sink::Inherit)?;
    exec::check_status(status, "espflash monitor")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_ports_with_no_board_is_empty() {
        let none = include_str!("../../../tests/fixtures/list-ports-none.txt");
        assert!(parse_list_ports(none).is_empty());
        assert!(parse_list_ports("").is_empty());
    }

    #[test]
    fn list_ports_splits_the_usb_ids_from_the_description() {
        let board = parse_list_ports(include_str!("../../../tests/fixtures/list-ports-board.txt"));
        assert_eq!(board.len(), 2);
        assert_eq!(
            board[0],
            Port {
                path: "/dev/cu.usbmodem101".to_string(),
                usb: Some(Usb {
                    vid: 0x303A,
                    pid: 0x1001
                }),
                description: "Espressif  USB JTAG/serial debug unit".to_string(),
                board_id: None,
            }
        );
        assert_eq!(board[1].path, "/dev/tty.usbmodem101");

        let all = include_str!("../../../tests/fixtures/list-ports-all.txt");
        let ports = parse_list_ports(all);
        assert_eq!(ports.len(), 4);
        assert_eq!(ports[0].path, "/dev/cu.Bluetooth-Incoming-Port");
        assert_eq!(ports[0].usb, None);
        assert_eq!(ports[3].description, "PCI serial port");
    }

    #[test]
    fn usb_vendors_name_the_serial_interface() {
        let usb = |vid| Usb { vid, pid: 0x1001 };
        assert_eq!(usb(0x303A).interface(), Some("native USB"));
        assert_eq!(usb(0x10C4).interface(), Some("CP210x bridge"));
        assert_eq!(usb(0x1A86).interface(), Some("CH34x bridge"));
        assert_eq!(usb(0x0403).interface(), Some("FTDI bridge"));
        assert_eq!(usb(0x067B).interface(), Some("PL2303 bridge"));
        assert_eq!(usb(0xBEEF).interface(), None);
        assert_eq!(usb(0x303A).describe(), "native USB");
        assert_eq!(usb(0xBEEF).describe(), "BEEF:1001");
    }

    #[test]
    fn a_line_without_hex_ids_keeps_its_whole_description() {
        let ports = parse_list_ports("/dev/ttyUSB0  Some  vendor string\n");
        assert_eq!(ports[0].usb, None);
        assert_eq!(ports[0].description, "Some  vendor string");
        assert!(parse_list_ports("/dev/ttyUSB0\n")[0].description.is_empty());
    }

    #[test]
    fn board_info_reads_the_c6_block() {
        let info =
            parse_board_info(include_str!("../../../tests/fixtures/board-info-c6.txt")).unwrap();
        assert_eq!(info.chip, "esp32c6");
        assert_eq!(info.revision.as_deref(), Some("v0.2"));
        assert_eq!(info.crystal.as_deref(), Some("40 MHz"));
        assert_eq!(info.flash_size.as_deref(), Some("8MB"));
        assert_eq!(info.features.as_deref(), Some("WiFi 6, BT 5"));
        assert_eq!(info.mac.as_deref(), Some("58:8c:81:53:ad:2c"));
    }

    #[test]
    fn board_info_reads_the_s3_block() {
        let info =
            parse_board_info(include_str!("../../../tests/fixtures/board-info-s3.txt")).unwrap();
        assert_eq!(info.chip, "esp32s3");
        assert_eq!(info.features.as_deref(), Some("WiFi, BLE, Embedded Flash"));
        assert_eq!(info.flash_size.as_deref(), Some("16MB"));
    }

    #[test]
    fn errors_prefer_the_description_over_the_code() {
        let none = include_str!("../../../tests/fixtures/board-info-none.txt");
        assert_eq!(
            parse_error(none).as_deref(),
            Some("No serial ports could be detected")
        );
        assert_eq!(
            parse_error("Error: espflash::timeout\n").as_deref(),
            Some("espflash::timeout")
        );
        assert_eq!(parse_error("all good\n"), None);
    }

    #[test]
    fn monitor_args_spell_the_flags_and_keep_extras_last() {
        let args = monitor_args(
            Some("/dev/x"),
            Some(9600),
            Some(Path::new("target/app")),
            true,
            false,
            &["--no-reset".to_string()],
        );
        assert_eq!(
            args,
            [
                "monitor",
                "--monitor-baud",
                "9600",
                "--port",
                "/dev/x",
                "--non-interactive",
                "--elf",
                "target/app",
                "--log-format",
                "defmt",
                "--no-reset",
            ]
        );
        assert_eq!(
            monitor_args(None, None, None, false, true, &[]),
            ["monitor"]
        );
    }

    #[test]
    fn the_pinned_port_and_the_single_board_are_the_only_automatic_picks() {
        assert_eq!(
            parse_pinned_port("[connection]\nserial = \"/dev/cu.usbmodem101\"\n").as_deref(),
            Some("/dev/cu.usbmodem101")
        );
        assert_eq!(parse_pinned_port("[[usb_device]]\nvid = \"303a\"\n"), None);
        let board = parse_list_ports(include_str!("../../../tests/fixtures/list-ports-board.txt"));
        let picked = dev_ports(board);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].path, "/dev/cu.usbmodem101");
        let all = parse_list_ports(include_str!("../../../tests/fixtures/list-ports-all.txt"));
        let picked = dev_ports(all);
        assert!(picked.iter().all(|p| p.usb.is_some()));
        assert!(dev_ports(Vec::new()).is_empty());
        let lone_tty = parse_list_ports("/dev/tty.usbserial-0001  EA60:10C4  Silicon Labs\n");
        assert_eq!(dev_ports(lone_tty).len(), 1);
    }

    #[test]
    fn board_info_without_a_chip_line_is_none() {
        assert!(
            parse_board_info(include_str!("../../../tests/fixtures/board-info-none.txt")).is_none()
        );
        let bare = parse_board_info("Chip type: esp32c3\n").unwrap();
        assert_eq!(bare.chip, "esp32c3");
        assert_eq!(bare.revision, None);
        assert_eq!(bare.mac, None);
    }
}
