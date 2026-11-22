use crate::error::Error;
use crate::exec::{self, Sink};
use crate::lease::Lease;
use crate::tools::Tool;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Usb {
    pub vid: u16,
    pub pid: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

impl Usb {
    pub const fn ids(vid: u16, pid: u16) -> Usb {
        Usb {
            vid,
            pid,
            serial_number: None,
            manufacturer: None,
            product: None,
        }
    }

    pub fn same_model(&self, other: &Usb) -> bool {
        self.vid == other.vid && self.pid == other.pid
    }

    pub fn interface(&self) -> Option<&'static str> {
        match self.vid {
            0x303A => Some("native USB"),
            0x10C4 => Some("CP210x bridge"),
            0x1A86 => Some("CH34x bridge"),
            0x0403 => Some("FTDI bridge"),
            0x067B => Some("PL2303 bridge"),
            _ => None,
        }
    }

    pub fn describe(&self) -> String {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<PortWarning>,
}

pub const WCH_DRIVER: &str = "https://www.wch-ic.com/downloads/CH34XSER_MAC_ZIP.html";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PortProblem {
    SystemDriver,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct PortWarning {
    pub problem: PortProblem,
    pub message: String,
    pub driver: String,
}

impl PortWarning {
    pub fn of(usb: Option<&Usb>, path: &str, macos: bool) -> Option<PortWarning> {
        let usb = usb?;
        let apple_driver =
            path.starts_with("/dev/cu.usbmodem") || path.starts_with("/dev/tty.usbmodem");
        (macos && usb.vid == 0x1A86 && apple_driver).then(|| PortWarning {
            problem: PortProblem::SystemDriver,
            message: format!("this CH34x bridge runs on macOS's built-in serial driver ({path}, not /dev/cu.wchusbserial…), which corrupts large writes, so flashing will most likely fail. Install WCH's CH34x driver from {WCH_DRIVER} and turn it on in System Settings > General > Login Items & Extensions > Driver Extensions, or plug the cable into the board's native USB port (labelled USB on ESP32-S3 DevKits)."),
            driver: WCH_DRIVER.to_string(),
        })
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Written {
    pub offset: u32,
    pub done: u32,
    pub total: u32,
}

impl Written {
    pub fn percent(&self) -> u8 {
        if self.total == 0 {
            return 100;
        }
        let done = u64::from(self.done.min(self.total));
        u8::try_from(done * 100 / u64::from(self.total)).unwrap_or(100)
    }

    pub fn finished(&self) -> bool {
        self.done >= self.total
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashLine {
    Size(u64),
    Written(Written),
    Debug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashOutput<'a> {
    Line(&'a str),
    Written(Written),
}

#[derive(Debug, Default)]
pub struct FlashProgress {
    segment: Option<Written>,
    sent: Option<u32>,
    open: i64,
}

impl FlashProgress {
    pub fn line(&mut self, line: &str) -> Option<FlashLine> {
        if self.open > 0 && line.starts_with([' ', '\t', ')', ']', '}']) {
            self.open += depth(line);
            return Some(FlashLine::Debug);
        }
        self.open = 0;
        if let Some(message) = debug_message(line) {
            self.open = depth(message).max(0);
            return Some(
                self.command(message)
                    .map_or(FlashLine::Debug, FlashLine::Written),
            );
        }
        flash_size(line).map(FlashLine::Size)
    }

    fn command(&mut self, message: &str) -> Option<Written> {
        let command = message.strip_prefix("Writing command: ")?;
        let name = command.split([' ', '{']).next()?;
        match name {
            "FlashBegin" | "FlashDeflBegin" => {
                let segment = Written {
                    offset: field(command, "offset")?,
                    done: 0,
                    total: field(command, "blocks")?,
                };
                self.segment = Some(segment);
                self.sent = None;
                Some(segment)
            }
            "FlashData" | "FlashDeflData" => {
                let sequence = field(command, "sequence")?;
                self.sent = Some(sequence);
                self.advance(sequence)
            }
            _ => {
                let answered = self.sent.take()?.saturating_add(1);
                let written = self.advance(answered);
                self.segment = None;
                written
            }
        }
    }

    fn advance(&mut self, done: u32) -> Option<Written> {
        let segment = self.segment.as_mut()?;
        let done = done.min(segment.total);
        if done == segment.done {
            return None;
        }
        segment.done = done;
        Some(*segment)
    }
}

pub fn flash_size(line: &str) -> Option<u64> {
    let rest = line.trim().strip_prefix("App/part. size:")?;
    let used = rest.trim().split('/').next()?.replace(',', "");
    used.trim().parse().ok()
}

fn debug_message(line: &str) -> Option<&str> {
    let (header, message) = line.trim_start().strip_prefix('[')?.split_once("] ")?;
    let level = header.trim_end();
    (level.ends_with(" DEBUG") || level.ends_with(" TRACE")).then_some(message)
}

fn depth(text: &str) -> i64 {
    text.chars()
        .map(|c| match c {
            '(' | '[' | '{' => 1,
            ')' | ']' | '}' => -1,
            _ => 0,
        })
        .sum()
}

fn field(command: &str, name: &str) -> Option<u32> {
    let at = command.rfind(&format!(" {name}: "))? + name.len() + 3;
    let digits: String = command[at..]
        .chars()
        .take_while(char::is_ascii_hexdigit)
        .collect();
    u32::from_str_radix(&digits, 16).ok()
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
        .map(|rest| rest.trim().trim_start_matches('\u{d7}').trim());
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
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    if let Some(corrupted) = crate::recover::upload_corrupted(&lines) {
        return corrupted;
    }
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

pub const FLASH_LIMIT: u64 = 0x100_0000;

pub fn check_range(address: u64, size: u64, flash: Option<u64>) -> Result<(), Error> {
    let end = address.checked_add(size);
    let limit = flash.unwrap_or(FLASH_LIMIT);
    if size == 0 || end.is_none_or(|end| end > limit) {
        return Err(Error::FlashRange {
            address,
            size,
            flash,
        });
    }
    Ok(())
}

pub fn flash_bytes(text: &str) -> Option<u64> {
    parse_board_info(text)?.flash_bytes()
}

impl BoardInfo {
    pub fn flash_bytes(&self) -> Option<u64> {
        size_bytes(self.flash_size.as_deref()?)
    }
}

fn size_bytes(size: &str) -> Option<u64> {
    let digits: String = size.chars().take_while(char::is_ascii_digit).collect();
    let number: u64 = digits.parse().ok()?;
    let unit = size[digits.len()..].trim().to_ascii_uppercase();
    match unit.as_str() {
        "MB" => Some(number * 1024 * 1024),
        "KB" => Some(number * 1024),
        _ => None,
    }
}

pub fn read_flash(port: &str, address: u64, size: u64, file: &Path) -> Result<Option<u64>, Error> {
    check_range(address, size, None)?;
    let address_arg = format!("{address:#x}");
    let size_arg = format!("{size:#x}");
    let file_arg = file.display().to_string();
    let args = [
        "read-flash",
        "--non-interactive",
        "--port",
        port,
        &address_arg,
        &size_arg,
        &file_arg,
    ];
    let output = exec::capture(Tool::Espflash.path(), &args, None, None)?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let flash = flash_bytes(&text);
    if output.status.success() {
        return Ok(flash);
    }
    if output.status.code().is_none() {
        return Err(Error::Interrupted);
    }
    if flash.is_some() {
        check_range(address, size, flash)?;
    }
    Err(board_error(Some(port), &output))
}

static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn read_flash_bytes(
    port: &str,
    address: u64,
    size: u64,
) -> Result<(Vec<u8>, Option<u64>), Error> {
    let number = READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let file = std::env::temp_dir().join(format!(
        "espx-read-flash-{}-{number}.bin",
        std::process::id()
    ));
    let read =
        read_flash(port, address, size, &file).and_then(|flash| Ok((std::fs::read(&file)?, flash)));
    let _ = std::fs::remove_file(&file);
    let (bytes, flash) = read?;
    if u64::try_from(bytes.len()).ok() != Some(size) {
        return Err(Error::BoardUnreachable {
            port: Some(port.to_string()),
            detail: format!(
                "espflash read {} of the {size} bytes asked for",
                bytes.len()
            ),
        });
    }
    Ok((bytes, flash))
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
    fn a_wch_bridge_on_apples_driver_is_warned_about_only_on_macos() {
        let wch = Usb::ids(0x1A86, 0x55D3);
        let warning = PortWarning::of(Some(&wch), "/dev/cu.usbmodem5A7A0451231", true).unwrap();
        assert_eq!(warning.problem, PortProblem::SystemDriver);
        assert_eq!(warning.driver, WCH_DRIVER);
        assert!(warning.message.contains("most likely") && warning.message.contains("native USB"));
        assert_eq!(
            serde_json::to_value(&warning).unwrap()["problem"],
            "system_driver"
        );
        assert!(PortWarning::of(Some(&wch), "/dev/cu.wchusbserial5A7A0451231", true).is_none());
        assert!(PortWarning::of(Some(&wch), "/dev/cu.usbmodem5A7A0451231", false).is_none());
        let native = Usb::ids(0x303A, 0x1001);
        assert!(PortWarning::of(Some(&native), "/dev/cu.usbmodem101", true).is_none());
        assert!(PortWarning::of(None, "/dev/cu.usbmodem101", true).is_none());
    }

    #[test]
    fn usb_vendors_name_the_serial_interface() {
        let usb = |vid| Usb::ids(vid, 0x1001);
        assert_eq!(usb(0x303A).interface(), Some("native USB"));
        assert_eq!(usb(0x10C4).interface(), Some("CP210x bridge"));
        assert_eq!(usb(0x1A86).interface(), Some("CH34x bridge"));
        assert_eq!(usb(0x0403).interface(), Some("FTDI bridge"));
        assert_eq!(usb(0x067B).interface(), Some("PL2303 bridge"));
        assert_eq!(usb(0xBEEF).interface(), None);
        assert_eq!(usb(0x303A).describe(), "native USB");
        assert_eq!(usb(0xBEEF).describe(), "BEEF:1001");
        let mut serial = usb(0x303A);
        serial.serial_number = Some("58:8C:81:53:AD:2C".to_string());
        assert!(serial.same_model(&usb(0x303A)));
        assert_ne!(serial, usb(0x303A));
        assert_eq!(
            serde_json::to_string(&usb(0x303A)).unwrap(),
            r#"{"vid":12346,"pid":4097}"#
        );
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
    fn the_pinned_port_is_read_from_the_connection_table() {
        assert_eq!(
            parse_pinned_port("[connection]\nserial = \"/dev/cu.usbmodem101\"\n").as_deref(),
            Some("/dev/cu.usbmodem101")
        );
        assert_eq!(parse_pinned_port("[[usb_device]]\nvid = \"303a\"\n"), None);
    }

    fn read(progress: &mut FlashProgress, text: &str) -> Vec<FlashLine> {
        text.lines()
            .filter_map(|line| progress.line(line))
            .collect()
    }

    #[test]
    fn piped_cargo_espflash_output_gives_the_size() {
        let lines = read(
            &mut FlashProgress::default(),
            include_str!("../../../tests/fixtures/flash-c6.txt"),
        );
        assert_eq!(lines, [FlashLine::Size(95_776)]);
    }

    #[test]
    fn flash_output_gives_the_size_and_hides_nothing_else() {
        let mut progress = FlashProgress::default();
        assert_eq!(
            progress.line("App/part. size:    41,232/4,128,768 bytes, 1.00%"),
            Some(FlashLine::Size(41_232))
        );
        assert_eq!(
            progress.line("[2026-11-11T13:52:52Z INFO ] Flashing has completed!"),
            None
        );
        assert_eq!(
            progress.line("Chip type:         esp32c6 (revision v0.2)"),
            None
        );
        assert_eq!(progress.line("   Compiling esp-hal v1.1.0 1/2"), None);
        assert_eq!(
            progress.line("[2026-11-13T10:00:00Z DEBUG] Using UsbJtagSerial reset strategy"),
            Some(FlashLine::Debug)
        );
    }

    #[test]
    fn logged_commands_give_each_segment_block_by_block() {
        let log = "\
[2026-11-13T10:00:00Z DEBUG] Writing command: MemBegin { size: 1c40, blocks: 01, block_size: 1800, offset: 40800000, supports_encryption: false }
[2026-11-13T10:00:00Z DEBUG] Writing command: MemData { data: [13, 05], pad_to: 00, pad_byte: 00, sequence: 00 }
[2026-11-13T10:00:01Z DEBUG] Writing command: FlashMd5 { offset: 00, size: 4f70 }
[2026-11-13T10:00:01Z DEBUG] Writing command: FlashDeflBegin { size: 1a2b0, blocks: 03, block_size: 4000, offset: 10000, supports_encryption: false }
[2026-11-13T10:00:01Z DEBUG] Writing command: FlashDeflData { data: [78, da, ec, bd], pad_to: 00, pad_byte: ff, sequence: 00 }
[2026-11-13T10:00:02Z DEBUG] Writing command: FlashDeflData { data: [5f, 0b], pad_to: 00, pad_byte: ff, sequence: 01 }
[2026-11-13T10:00:02Z DEBUG] Writing command: FlashDeflData { data: [ab], pad_to: 00, pad_byte: ff, sequence: 02 }
[2026-11-13T10:00:03Z DEBUG] Writing command: FlashMd5 { offset: 10000, size: 1a2b0 }
[2026-11-13T10:00:03Z DEBUG] Writing command: FlashBegin { size: 1000, blocks: 01, block_size: 400, offset: 8000, supports_encryption: true }
[2026-11-13T10:00:03Z DEBUG] Writing command: FlashData { data: [aa, 50], pad_to: 400, pad_byte: ff, sequence: 00, prior_baud: 00 }
[2026-11-13T10:00:03Z DEBUG] Writing command: FlashEnd { reboot: false }
";
        let written = |offset, done, total| {
            FlashLine::Written(Written {
                offset,
                done,
                total,
            })
        };
        assert_eq!(
            read(&mut FlashProgress::default(), log),
            [
                FlashLine::Debug,
                FlashLine::Debug,
                FlashLine::Debug,
                written(0x10000, 0, 3),
                FlashLine::Debug,
                written(0x10000, 1, 3),
                written(0x10000, 2, 3),
                written(0x10000, 3, 3),
                written(0x8000, 0, 1),
                FlashLine::Debug,
                written(0x8000, 1, 1),
            ]
        );
    }

    #[test]
    fn a_flash_of_an_erased_c6_writes_each_segment_block_by_block() {
        let text = include_str!("../../../tests/fixtures/flash-c6-progress.txt");
        let mut progress = FlashProgress::default();
        let mut shown = Vec::new();
        let mut written = Vec::new();
        for line in text.lines() {
            match progress.line(line) {
                None => shown.push(line),
                Some(FlashLine::Size(bytes)) => assert_eq!(bytes, 95_776),
                Some(FlashLine::Written(segment)) => {
                    written.push((segment.offset, segment.done, segment.total));
                }
                Some(FlashLine::Debug) => {}
            }
        }
        assert_eq!(
            written,
            [
                (0x0, 0, 1),
                (0x0, 1, 1),
                (0x8000, 0, 1),
                (0x8000, 1, 1),
                (0x10000, 0, 2),
                (0x10000, 1, 2),
                (0x10000, 2, 2),
            ]
        );
        assert!(!shown.iter().any(|line| line.contains("DEBUG")));
        assert!(shown.iter().any(|line| line.starts_with("Chip type:")));
        assert!(shown
            .last()
            .is_some_and(|line| line.ends_with("Flashing has completed!")));
    }

    #[test]
    fn a_silent_bootloader_keeps_its_error_and_hides_the_debug_records() {
        let mut progress = FlashProgress::default();
        let text = include_str!("../../../tests/fixtures/connect-nosync-debug.txt");
        let shown: Vec<String> = text
            .lines()
            .filter(|line| progress.line(line).is_none())
            .map(str::to_string)
            .collect();
        assert_eq!(shown.len(), 6, "{shown:?}");
        assert!(shown[0].contains("A new version of espflash"));
        assert!(shown[2].ends_with("Connecting..."));
        assert!(shown[3].contains("Error while connecting to device"));
        assert!(shown[4].contains("Failed to connect to the device"));
        assert!(crate::recover::connection_failed(&shown));
        assert!(!shown.iter().any(|line| line.contains("retrying")));

        let mut progress = FlashProgress::default();
        let unbalanced = "[2026-11-13T10:00:00Z DEBUG] Failed to open \"/tmp/a (b\"";
        assert_eq!(progress.line(unbalanced), Some(FlashLine::Debug));
        assert_eq!(
            progress.line("    still the record"),
            Some(FlashLine::Debug)
        );
        assert_eq!(progress.line("Error: espflash::connection_failed"), None);
    }

    #[test]
    fn a_segment_reports_its_percent() {
        let segment = |done, total| Written {
            offset: 0x10000,
            done,
            total,
        };
        assert_eq!(segment(0, 4).percent(), 0);
        assert_eq!(segment(3, 4).percent(), 75);
        assert_eq!(segment(5, 4).percent(), 100);
        assert_eq!(segment(0, 0).percent(), 100);
        assert!(segment(4, 4).finished() && !segment(3, 4).finished());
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

    #[test]
    fn a_flash_read_names_the_flash_size_and_stays_inside_it() {
        let read = include_str!("../../../tests/fixtures/read-flash-c6.txt");
        assert_eq!(flash_bytes(read), Some(8 * 1024 * 1024));
        let past = include_str!("../../../tests/fixtures/read-flash-past-end-c6.txt");
        assert_eq!(flash_bytes(past), Some(8 * 1024 * 1024));
        assert_eq!(
            parse_error(past).as_deref(),
            Some("Error while connecting to device")
        );
        assert!(check_range(0x8000, 0x9000, Some(8 * 1024 * 1024)).is_ok());
        let past_end = check_range(0x7f_f000, 0x2000, flash_bytes(past)).unwrap_err();
        assert!(matches!(past_end, Error::FlashRange { .. }));
        assert!(past_end.to_string().contains("8 MB"), "{past_end}");
        assert!(check_range(0x8000, 0, None)
            .unwrap_err()
            .to_string()
            .contains("above zero"));
        assert!(check_range(u64::MAX, 2, None).is_err());
        assert!(check_range(0xff_f000, 0x2000, None).is_err());
    }
}
