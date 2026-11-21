use espx_core::event::Level;
use schemars::JsonSchema;
use serde::Deserialize;

const DIR: &str = "Project directory (the one with Cargo.toml). Relative paths and the default are the directory `espx mcp` was started in.";
const PORT: &str = "Board to use: a serial port such as /dev/cu.usbmodem101, a board id from devices, or a name given with `espx boards name`. Omit it when the project binds a board in espx.toml, pins a port in espflash_ports.toml, or exactly one board is attached.";
const WAIT: &str = "Seconds to wait for the result (default 25). If the work is not done by then the call returns {job, state: \"running\"} and keeps going; continue with job_wait.";
const EXPECT: &str = "Regexes that must match log lines in this order; the call succeeds once the last one matches. `until` is a one-pattern shorthand that goes first.";
const REJECT: &str = "Regexes that must not match any log line or panic message; the first match stops the read and fails it, for example `panicked|Guru`.";
const CHIP: &str = "The board's chip, such as esp32c6. Omit it when the project's target or the board's USB ids say it.";
const SESSION: &str =
    "Monitor session from monitor_start or run. Optional when exactly one session is open.";

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    #[schemars(
        description = "Chips to set up, comma-separated, or `all`. Default: every RISC-V chip. Xtensa chips (esp32, esp32s2, esp32s3) also install Espressif's Rust fork, about 1 GB."
    )]
    pub chip: Option<String>,
    #[schemars(description = WAIT)]
    pub wait_s: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoardCatalog {
    #[schemars(
        description = "Board id, for example xiao-esp32c6. Omit it to list every board espx knows."
    )]
    pub board: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Board {
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[schemars(description = DIR)]
    pub dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Number {
    Value(u64),
    Text(String),
}

impl Number {
    pub fn value(&self) -> Option<u64> {
        match self {
            Number::Value(value) => Some(*value),
            Number::Text(text) => espx_core::image::parse_number(text),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FlashRead {
    #[schemars(
        description = "Where to start in the board's flash: a number, or a string in decimal or 0x hex, such as \"0x8000\" for the partition table or \"0x10000\" for the usual app."
    )]
    pub address: Number,
    #[schemars(
        description = "How many bytes: a number or a 0x hex string. At most 4096 without path; with path, up to the end of the flash."
    )]
    pub length: Number,
    #[schemars(
        description = "Write the bytes to this file (absolute, or relative to dir) instead of returning them as hex."
    )]
    pub path: Option<String>,
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[schemars(description = DIR)]
    pub dir: Option<String>,
    #[schemars(description = WAIT)]
    pub wait_s: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Erase {
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[schemars(description = DIR)]
    pub dir: Option<String>,
    #[schemars(description = WAIT)]
    pub wait_s: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct New {
    #[schemars(description = "Project name; the project is created in <dir>/<name>.")]
    pub name: String,
    #[schemars(
        description = "Directory to create the project in. Default: the directory `espx mcp` was started in."
    )]
    pub dir: Option<String>,
    #[schemars(description = "Chip id from the chips tool. Default esp32c6, or the board's chip.")]
    pub chip: Option<String>,
    #[schemars(
        description = "Board id from board_catalog; selects the chip and records the board's pins in AGENTS.md."
    )]
    pub board: Option<String>,
    #[schemars(description = "Serial port to pin in espflash_ports.toml.")]
    pub port: Option<String>,
    #[schemars(
        description = "Board id (from devices) to bind in the project's espx.toml. Agents may only flash, reset or erase boards a project binds, so pass the attached board's id."
    )]
    pub board_id: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "esp-generate options such as wifi, embassy, alloc, defmt, esp-backtrace. `log` is on unless defmt is chosen."
    )]
    pub options: Vec<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dir {
    #[schemars(description = DIR)]
    pub dir: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryMap {
    #[schemars(description = DIR)]
    pub dir: Option<String>,
    #[schemars(
        description = "Only this memory region, by the name the regions list gives (Flash, RAM, RTC fast, ...). Omit it for every region."
    )]
    pub region: Option<String>,
    #[serde(rename = "crate")]
    #[schemars(
        rename = "crate",
        description = "Only symbols from this crate, for example esp_hal; `Other` is the symbols with no crate path (C, assembler, no_mangle functions such as main)."
    )]
    pub krate: Option<String>,
    #[schemars(
        description = "How many crates and symbols to return, biggest first (default 20, at most 200)."
    )]
    pub top: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryRead {
    #[schemars(
        description = "A static of the project's release build, by its name (COUNTER) or full path (memtest::COUNTER). Its address and size come from that build, so the board should run it (board_firmware tells)."
    )]
    pub symbol: Option<String>,
    #[schemars(
        description = "Or an address in RAM or RTC memory: a number, or a string in decimal or 0x hex. Give symbol or address, not both."
    )]
    pub address: Option<Number>,
    #[schemars(
        description = "How many bytes to read: the static's size, else the type's width, else 4. At most 1024 are returned."
    )]
    pub length: Option<Number>,
    #[serde(rename = "as")]
    #[schemars(
        rename = "as",
        description = "How to read the bytes: u8, u16, u32, u64, i8, i16, i32, i64, f32, f64, bool or hex. Default: from the size (1, 2, 4 or 8 bytes as unsigned, else hex)."
    )]
    pub kind: Option<String>,
    #[schemars(description = CHIP)]
    pub chip: Option<String>,
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[schemars(description = DIR)]
    pub dir: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinsRead {
    #[schemars(description = "Only these GPIO numbers. Omit it for every GPIO.")]
    pub gpio: Option<Vec<u8>>,
    #[schemars(description = CHIP)]
    pub chip: Option<String>,
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[schemars(description = DIR)]
    pub dir: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Context {
    #[schemars(description = DIR)]
    pub dir: Option<String>,
    #[schemars(description = "Board id from board_catalog when the project does not record one.")]
    pub board: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Build {
    #[schemars(description = DIR)]
    pub dir: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Extra arguments for cargo build, for example [\"--features\", \"wifi\"]."
    )]
    pub extra: Vec<String>,
    #[schemars(description = WAIT)]
    pub wait_s: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Flash {
    #[schemars(description = DIR)]
    pub dir: Option<String>,
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[schemars(
        description = "Bootloader connection speed for flashing. espx retries at 115200 by itself when the board does not answer."
    )]
    pub baud: Option<u32>,
    #[serde(default)]
    #[schemars(description = "Extra arguments for cargo espflash flash.")]
    pub extra: Vec<String>,
    #[schemars(description = WAIT)]
    pub wait_s: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Run {
    #[schemars(description = DIR)]
    pub dir: Option<String>,
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[serde(default)]
    #[schemars(description = "Extra arguments for cargo espflash flash.")]
    pub extra: Vec<String>,
    #[schemars(
        description = "Regex; the run succeeds once a log line matches it, for example `Hello world!`."
    )]
    pub until: Option<String>,
    #[serde(default)]
    #[schemars(description = EXPECT)]
    pub expect: Vec<String>,
    #[serde(default)]
    #[schemars(description = REJECT)]
    pub reject: Vec<String>,
    #[schemars(
        description = "Seconds to watch the log after flashing: until every expected pattern matched (default 30), or with nothing expected how long to collect the boot log (default 5)."
    )]
    pub timeout_s: Option<u64>,
    #[schemars(description = WAIT)]
    pub wait_s: Option<u64>,
    #[schemars(description = "Most events to return (default 200).")]
    pub max_events: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MonitorStart {
    #[schemars(description = PORT)]
    pub port: Option<String>,
    #[schemars(
        description = "Project directory; its release binary decodes defmt frames and symbolizes backtraces. Default: the directory `espx mcp` was started in, when it is a project."
    )]
    pub dir: Option<String>,
    #[schemars(description = "Serial speed (default 115200, or MONITOR_BAUD).")]
    pub baud: Option<u32>,
    #[schemars(
        description = "Reset the board so the log starts at boot (default true). When the session is already open, the reset needs the project's policy to list the board, as the reset tool does."
    )]
    pub reset: Option<bool>,
    #[schemars(
        description = "Play back a recording made with `espx monitor --record` instead of opening a port."
    )]
    pub replay: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Since {
    Boot,
    Start,
    New,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MonitorRead {
    #[schemars(description = SESSION)]
    pub session: Option<u64>,
    #[schemars(
        description = "`new` (default): what arrived since the last read; `boot`: everything since the board last booted; `start`: everything still buffered."
    )]
    pub since: Option<Since>,
    #[schemars(description = "Read from this cursor (the `next` of an earlier read) instead.")]
    pub cursor: Option<u64>,
    #[schemars(description = "Regex; keep reading until a line matches or wait_s runs out.")]
    pub until: Option<String>,
    #[serde(default)]
    #[schemars(description = EXPECT)]
    pub expect: Vec<String>,
    #[serde(default)]
    #[schemars(description = REJECT)]
    pub reject: Vec<String>,
    #[schemars(
        description = "Seconds to wait for output: until the expected patterns match or a rejected one appears (default 25), or for the first new event (default 2)."
    )]
    pub wait_s: Option<u64>,
    #[schemars(description = "Most events to return (default 200). Repeated lines count once.")]
    pub max_events: Option<usize>,
    #[schemars(description = "Most bytes of log text to return (default 16384).")]
    pub max_bytes: Option<usize>,
    #[schemars(
        description = "Drop log lines below this level. Panics, resets and warnings always pass."
    )]
    pub level: Option<Level>,
    #[schemars(description = "Keep only lines whose defmt module contains this text.")]
    pub module: Option<String>,
    #[schemars(description = "Keep only lines matching this regex.")]
    pub pattern: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MonitorWrite {
    #[schemars(description = SESSION)]
    pub session: Option<u64>,
    #[schemars(description = "Text to send to the board's serial input.")]
    pub data: String,
    #[schemars(description = "Append a newline (default true).")]
    pub newline: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MonitorStop {
    #[schemars(description = SESSION)]
    pub session: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Job {
    #[schemars(description = "Job id returned by a long tool, for example `job-3`.")]
    pub job: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobWait {
    #[schemars(description = "Job id returned by a long tool, for example `job-3`.")]
    pub job: String,
    #[schemars(description = WAIT)]
    pub wait_s: Option<u64>,
}
