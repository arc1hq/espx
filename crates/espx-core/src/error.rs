use crate::size::{PartitionBasis, ASSUMED_FLASH};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, Serializer};
use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} has no Cargo.toml. Run `espx new <name>` to start a project, or pass --dir.")]
    NotProject(String),

    #[error("rustup and cargo are required. Install them from https://rustup.rs, then run `espx setup`.")]
    RustNotFound,

    #[error(
        "the {chip} needs the `esp` toolchain (Espressif's Rust fork for Xtensa chips) and rustup has no toolchain named `esp`. Run `espx setup --chip {chip}`."
    )]
    XtensaToolchainMissing { chip: String },

    #[error("unknown chip '{0}'. Run `espx chips` to list them.")]
    UnknownChip(String),

    #[error("unknown board '{0}'. Run `espx boards` to list them.")]
    UnknownBoard(String),

    #[error("board '{board}' does not use chip '{chip}'; omit --chip or choose the board's chip")]
    BoardChipMismatch { board: String, chip: String },

    #[error("`{name}` cannot be a project name: {reason}. Pick another name.")]
    BadProjectName { name: String, reason: &'static str },

    #[error("{0} already exists. Pick another name or location, or move that folder away first.")]
    ProjectExists(String),

    #[error("{0} is not a folder. Pick a folder to create the project in.")]
    NotADirectory(String),

    #[error("cannot resolve dependencies: {0}")]
    Dependencies(String),

    #[error("failed to load the environment from {path}:\n{message}")]
    EnvCapture { path: String, message: String },

    #[error("failed to run {command}: {source}")]
    Spawn { command: String, source: io::Error },

    #[error("{0}")]
    CommandFailed(String),

    #[error("failed to write {path}: {source}")]
    WriteFailed { path: String, source: io::Error },

    #[error("could not delete {path}: {source}. Check that you may change that folder, or delete the file yourself.")]
    DeleteFailed { path: String, source: io::Error },

    #[error("{}", shell_unsupported(.0))]
    ShellUnsupported(String),

    #[error("`{0}` is not installed. Run `espx setup`.")]
    ToolMissing(&'static str),

    #[error("could not talk to the board{}: {detail}. Check the cable, pick the port with `espx devices`, and make sure nothing else has it open.", port.as_ref().map(|p| format!(" on {p}")).unwrap_or_default())]
    BoardUnreachable {
        port: Option<String>,
        detail: String,
    },

    #[error("the board answered, but its bootloader rejected the {command} data espx sent: it arrived corrupted, and a slower baud or BOOT and RESET will not fix that. A USB serial bridge on the wrong driver does this, such as a WCH CH34x or CH9102 on macOS's built-in driver (a /dev/cu.usbmodem… port instead of /dev/cu.wchusbserial…). Install the bridge maker's driver (WCH's: {}) and turn it on in System Settings > General > Login Items & Extensions > Driver Extensions, or plug the cable into the board's native USB port (labelled USB on ESP32-S3 DevKits), then try again.", crate::espflash::WCH_DRIVER)]
    UploadCorrupted { command: String },

    #[error("could not fetch {url}: {detail}")]
    Fetch { url: String, detail: String },

    #[error("unexpected answer from the release API: {0}")]
    Manifest(String),

    #[error("no {tool} build is published for {target}. Install it yourself and put it on the PATH, or open an issue at https://github.com/arc1hq/espx/issues")]
    ToolUnavailable {
        tool: &'static str,
        target: &'static str,
    },

    #[error("{file} did not contain a `{name}` binary. Nothing was installed.")]
    ArchiveMissing { file: String, name: String },

    #[error(
        "checksum mismatch for {file}:\n  expected {expected}\n  actual   {actual}\nNothing was installed."
    )]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },

    #[error(
        "no espx release is published for {0}. Build from source: cargo install --path crates/espx-cli in a checkout of espx"
    )]
    UnsupportedPlatform(String),

    #[error("the release API listed {file} without a signature, so espx will not install it. Nothing was installed; try again later.")]
    SignatureMissing { file: String },

    #[error("{file} does not carry a valid espx release signature: {reason}. Nothing was installed. Try again later, and report it at https://github.com/arc1hq/espx/issues if it keeps happening.")]
    SignatureInvalid { file: String, reason: String },

    #[error("this espx is the command-line tool inside {app}, and it updates with the app. Update the app instead; it checks for updates itself.")]
    ManagedByApp { app: String },

    #[error("this espx ({path}) was installed by cargo. Update it with `cargo install --path crates/espx-cli` in an up-to-date checkout of espx, or switch to the released espx with `curl -fsSL https://www.espx.dev/install.sh | sh`.")]
    ManagedByCargo { path: String },

    #[error("the downloaded app {path} failed its integrity check: {detail}. Nothing was replaced; try the update again.")]
    BundleInvalid { path: String, detail: String },

    #[error("{0} is not an installed app (it runs from a build folder), so it cannot update itself. Install espx with `curl -fsSL https://www.espx.dev/install.sh | sh -s -- --desktop`.")]
    NotBundled(String),

    #[error("could not replace {path}: {source}. Re-run where you can write that file, or reinstall with `curl -fsSL https://www.espx.dev/install.sh | sh`")]
    InstallFailed { path: String, source: io::Error },

    #[error("`{0}` needs a terminal. Run it in one, or drop -i and say what you want with flags.")]
    NotATty(&'static str),

    #[error("nothing selected. Pass --home, --xtensa, --targets, --shell, --self or --all, or -i to choose in a terminal.")]
    NothingSelected,

    #[error("invalid pattern `{pattern}` (--until, --expect, --reject): {message}")]
    BadPattern { pattern: String, message: String },

    #[error("invalid --timeout `{0}`: use a number of seconds, or a number with s, m or h, like 30s or 2m")]
    BadDuration(String),

    #[error("{}", pattern.as_ref().map_or_else(|| format!("timed out after {after}"), |p| format!("no line matched `{p}` in {after}")))]
    Timeout {
        after: String,
        pattern: Option<String>,
    },

    #[error("the monitor exited before a line matched `{0}`")]
    MonitorClosed(String),

    #[error("a line matched --reject `{pattern}`: {line}")]
    Rejected { pattern: String, line: String },

    #[error("{}", if *errors == 0 { format!("cargo build failed (exit code {code}); its output above says why") } else { format!("cargo build failed with {errors} error{}. Fix {} and build again.", if *errors == 1 { "" } else { "s" }, if *errors == 1 { "it" } else { "them" }) })]
    BuildFailed { errors: usize, code: i32 },

    #[error("{}", too_large(*flash, *partition, *basis))]
    ImageTooLarge {
        flash: u64,
        partition: u64,
        basis: PartitionBasis,
    },

    #[error(
        "could not read the firmware {path}: {detail}. Build the project again with `espx build`."
    )]
    ElfUnreadable { path: String, detail: String },

    #[error("{0} has no release build yet. Run `espx build` first.")]
    NotBuilt(String),

    #[error("could not tell which chip {0} is for: the target in its .cargo/config.toml and the esp-hal feature in its Cargo.toml decide it. Check both, or create the project with `espx new`.")]
    UnknownProjectChip(String),

    #[error("the {chip} has no memory region named '{region}'. Pick one of: {known}.")]
    UnknownRegion {
        chip: String,
        region: String,
        known: String,
    },

    #[error("no symbol of the firmware comes from a crate named '{name}'. Pick one of: {known}.")]
    UnknownCrate { name: String, known: String },

    #[error("{}", flash_range(*address, *size, *flash))]
    FlashRange {
        address: u64,
        size: u64,
        flash: Option<u64>,
    },

    #[error("probe-rs is not installed; espx uses it to read a running board's memory and pins. Run `espx setup --probe`.")]
    ProbeMissing,

    #[error("no debug probe answered for {board}. Its built-in USB-JTAG is reached over the chip's own USB port: plug the board in by that port, not by a USB-to-UART bridge, and try again.")]
    ProbeNotFound { board: String },

    #[error("the {chip} has no built-in USB-JTAG, so espx cannot read its memory or pins while it runs. Only the ESP32-C3, C5, C6, C61, H2 and S3 have one.")]
    ProbeUnsupported { chip: String },

    #[error("another program has the debug port of {board} open (OpenOCD, probe-rs or a debugger). Close it and try again.")]
    ProbeBusy { board: String },

    #[error("probe-rs stopped answering and was stopped. Try again; if it keeps happening, unplug the board and plug it back in.")]
    ProbeTimeout,

    #[error("probe-rs could not read the board: {detail}. Try again; if it keeps failing, unplug the board and plug it back in.")]
    ProbeFailed { detail: String },

    #[error("the firmware {elf} has no symbol named '{name}'. `espx memory size --region RAM` lists its statics; build the project again if you just added it.")]
    UnknownSymbol { name: String, elf: String },

    #[error(
        "could not tell which chip {board} has. Run this in the board's project, or pass --chip."
    )]
    BoardChipUnknown { board: String },

    #[error("espx does not know the {chip}'s GPIO registers yet, so it cannot read its pins. Pins are read on the ESP32-C6 and ESP32-S3; memory can be read on every chip with a USB-JTAG.")]
    PinsUnknown { chip: String },

    #[error("{}", memory_range(chip, *address, *length))]
    MemoryRange {
        chip: String,
        address: u64,
        length: u64,
    },

    #[error("{board} is leased by {holder}. Wait for it to be released, or pick another board from `espx devices`.")]
    BoardLeased { board: String, holder: String },

    #[error("{board} did not come back within {after}. Press its reset button or replug it; espx keeps looking for it.")]
    BoardGone { board: String, after: String },

    #[error("nothing is monitoring {0}. Attach to it first.")]
    NotAttached(String),

    #[error("monitor session {0} is closed. Attach to the board again.")]
    SessionClosed(u64),

    #[error("{}", if ports.is_empty() { "no board found. Connect one, or pass --port.".to_string() } else { format!("several boards are connected ({}). Pass --port, or pin one in espflash_ports.toml.", ports.join(", ")) })]
    PortRequired { ports: Vec<String> },

    #[error("arguments after -- are for espflash monitor, which --until, --expect, --reject, --timeout, --json, --record and --input do not run: espx reads the port itself. Drop them, or drop those flags.")]
    MonitorExtraArgs,

    #[error("could not read the recording {path}: {detail}")]
    Recording { path: String, detail: String },

    #[error("{path}: {message}. Fix the file, or delete it to go back to the defaults.")]
    Config { path: String, message: String },

    #[error("board `{0}` is not connected. Plug it in, or pick another with --port from `espx devices`; a project's default board is `[board] id` in espx.toml.")]
    BoardNotAttached(String),

    #[error("`{0}` cannot be a board name: use letters, digits, `-`, `_` or `.`, starting with a letter or digit.")]
    BadBoardName(String),

    #[error("the name `{name}` already belongs to board {id}. Pick another name, or rename that board first with `espx boards name {id} <new-name>`.")]
    NameTaken { name: String, id: String },

    #[error("espx.toml does not let an agent {action} board {board}. A person can run the command, or allow it in the project's espx.toml with [agent] boards = [\"{board}\"]{}.", if *action == "reset" { String::new() } else { format!(" and {action} = true") })]
    PolicyDenied { action: &'static str, board: String },

    #[error("{path} sets the agent policy as an inline table or with dotted keys, which espx cannot change in place. Move it into an `[agent]` section, or edit the file by hand.")]
    PolicyNotEditable { path: String },

    #[error("{path} {problem}. Fix or move it, then try again.")]
    ClientConfig { path: String, problem: String },

    #[error("`{program}` is not on the PATH, in ~/.local/bin or in Homebrew's bin. Install it, or run `{command}` in a terminal where it is.")]
    ClientNotFound { program: String, command: String },

    #[error("`{command}` failed: {detail}. Run it in a terminal to see why.")]
    ClientCommandFailed { command: String, detail: String },

    #[error("the espx command-line tool is not in {bin}, beside this app or on the PATH, and MCP clients start espx through it. Install it (`cargo install --path crates/espx-cli` in a checkout of espx), then try again.")]
    EspxNotFound { bin: String },

    #[error("lost the board hub on {path}: {detail}. The espx process serving it (the desktop app, `espx mcp` or `espx monitor`) may have quit; run the command again.")]
    HubUnreachable { path: String, detail: String },

    #[error(
        "another espx process already serves the board hub on {0}. Use that one, or quit it first."
    )]
    HubServed(String),

    #[error("{}", .0.message)]
    Remote(ErrorReport),

    #[error("interrupted")]
    Interrupted,

    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotProject,
    RustNotFound,
    XtensaToolchainMissing,
    UnknownChip,
    UnknownBoard,
    BoardChipMismatch,
    BadProjectName,
    ProjectExists,
    NotADirectory,
    Dependencies,
    EnvCapture,
    Spawn,
    CommandFailed,
    WriteFailed,
    DeleteFailed,
    ShellUnsupported,
    ToolMissing,
    BoardUnreachable,
    UploadCorrupted,
    Fetch,
    Manifest,
    ToolUnavailable,
    ArchiveMissing,
    ChecksumMismatch,
    UnsupportedPlatform,
    SignatureMissing,
    SignatureInvalid,
    ManagedByApp,
    ManagedByCargo,
    BundleInvalid,
    NotBundled,
    InstallFailed,
    NotATty,
    NothingSelected,
    BadPattern,
    BadDuration,
    Timeout,
    MonitorClosed,
    Rejected,
    BuildFailed,
    ImageTooLarge,
    ElfUnreadable,
    NotBuilt,
    UnknownProjectChip,
    UnknownRegion,
    UnknownCrate,
    FlashRange,
    ProbeMissing,
    ProbeNotFound,
    ProbeUnsupported,
    ProbeBusy,
    ProbeTimeout,
    ProbeFailed,
    UnknownSymbol,
    BoardChipUnknown,
    PinsUnknown,
    MemoryRange,
    BoardLeased,
    BoardGone,
    NotAttached,
    SessionClosed,
    PortRequired,
    MonitorExtraArgs,
    Recording,
    Config,
    BoardNotAttached,
    BadBoardName,
    NameTaken,
    PolicyDenied,
    PolicyNotEditable,
    ClientConfig,
    ClientNotFound,
    ClientCommandFailed,
    EspxNotFound,
    HubUnreachable,
    HubServed,
    Interrupted,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct ErrorReport {
    pub code: ErrorCode,
    pub message: String,
}

impl Error {
    pub fn code(&self) -> ErrorCode {
        match self {
            Error::NotProject(..) => ErrorCode::NotProject,
            Error::RustNotFound => ErrorCode::RustNotFound,
            Error::XtensaToolchainMissing { .. } => ErrorCode::XtensaToolchainMissing,
            Error::UnknownChip(..) => ErrorCode::UnknownChip,
            Error::UnknownBoard(..) => ErrorCode::UnknownBoard,
            Error::BoardChipMismatch { .. } => ErrorCode::BoardChipMismatch,
            Error::BadProjectName { .. } => ErrorCode::BadProjectName,
            Error::ProjectExists(..) => ErrorCode::ProjectExists,
            Error::NotADirectory(..) => ErrorCode::NotADirectory,
            Error::Dependencies(..) => ErrorCode::Dependencies,
            Error::EnvCapture { .. } => ErrorCode::EnvCapture,
            Error::Spawn { .. } => ErrorCode::Spawn,
            Error::CommandFailed(..) => ErrorCode::CommandFailed,
            Error::WriteFailed { .. } => ErrorCode::WriteFailed,
            Error::DeleteFailed { .. } => ErrorCode::DeleteFailed,
            Error::ShellUnsupported(..) => ErrorCode::ShellUnsupported,
            Error::ToolMissing(..) => ErrorCode::ToolMissing,
            Error::BoardUnreachable { .. } => ErrorCode::BoardUnreachable,
            Error::UploadCorrupted { .. } => ErrorCode::UploadCorrupted,
            Error::Fetch { .. } => ErrorCode::Fetch,
            Error::Manifest(..) => ErrorCode::Manifest,
            Error::ToolUnavailable { .. } => ErrorCode::ToolUnavailable,
            Error::ArchiveMissing { .. } => ErrorCode::ArchiveMissing,
            Error::ChecksumMismatch { .. } => ErrorCode::ChecksumMismatch,
            Error::UnsupportedPlatform(..) => ErrorCode::UnsupportedPlatform,
            Error::SignatureMissing { .. } => ErrorCode::SignatureMissing,
            Error::SignatureInvalid { .. } => ErrorCode::SignatureInvalid,
            Error::ManagedByApp { .. } => ErrorCode::ManagedByApp,
            Error::ManagedByCargo { .. } => ErrorCode::ManagedByCargo,
            Error::BundleInvalid { .. } => ErrorCode::BundleInvalid,
            Error::NotBundled(..) => ErrorCode::NotBundled,
            Error::InstallFailed { .. } => ErrorCode::InstallFailed,
            Error::NotATty(..) => ErrorCode::NotATty,
            Error::NothingSelected => ErrorCode::NothingSelected,
            Error::BadPattern { .. } => ErrorCode::BadPattern,
            Error::BadDuration(..) => ErrorCode::BadDuration,
            Error::Timeout { .. } => ErrorCode::Timeout,
            Error::MonitorClosed(..) => ErrorCode::MonitorClosed,
            Error::Rejected { .. } => ErrorCode::Rejected,
            Error::BuildFailed { .. } => ErrorCode::BuildFailed,
            Error::ImageTooLarge { .. } => ErrorCode::ImageTooLarge,
            Error::ElfUnreadable { .. } => ErrorCode::ElfUnreadable,
            Error::NotBuilt(..) => ErrorCode::NotBuilt,
            Error::UnknownProjectChip(..) => ErrorCode::UnknownProjectChip,
            Error::UnknownRegion { .. } => ErrorCode::UnknownRegion,
            Error::UnknownCrate { .. } => ErrorCode::UnknownCrate,
            Error::FlashRange { .. } => ErrorCode::FlashRange,
            Error::ProbeMissing => ErrorCode::ProbeMissing,
            Error::ProbeNotFound { .. } => ErrorCode::ProbeNotFound,
            Error::ProbeUnsupported { .. } => ErrorCode::ProbeUnsupported,
            Error::ProbeBusy { .. } => ErrorCode::ProbeBusy,
            Error::ProbeTimeout => ErrorCode::ProbeTimeout,
            Error::ProbeFailed { .. } => ErrorCode::ProbeFailed,
            Error::UnknownSymbol { .. } => ErrorCode::UnknownSymbol,
            Error::BoardChipUnknown { .. } => ErrorCode::BoardChipUnknown,
            Error::PinsUnknown { .. } => ErrorCode::PinsUnknown,
            Error::MemoryRange { .. } => ErrorCode::MemoryRange,
            Error::BoardLeased { .. } => ErrorCode::BoardLeased,
            Error::BoardGone { .. } => ErrorCode::BoardGone,
            Error::NotAttached(..) => ErrorCode::NotAttached,
            Error::SessionClosed(..) => ErrorCode::SessionClosed,
            Error::PortRequired { .. } => ErrorCode::PortRequired,
            Error::MonitorExtraArgs => ErrorCode::MonitorExtraArgs,
            Error::Recording { .. } => ErrorCode::Recording,
            Error::Config { .. } => ErrorCode::Config,
            Error::BoardNotAttached(..) => ErrorCode::BoardNotAttached,
            Error::BadBoardName(..) => ErrorCode::BadBoardName,
            Error::NameTaken { .. } => ErrorCode::NameTaken,
            Error::PolicyDenied { .. } => ErrorCode::PolicyDenied,
            Error::PolicyNotEditable { .. } => ErrorCode::PolicyNotEditable,
            Error::ClientConfig { .. } => ErrorCode::ClientConfig,
            Error::ClientNotFound { .. } => ErrorCode::ClientNotFound,
            Error::ClientCommandFailed { .. } => ErrorCode::ClientCommandFailed,
            Error::EspxNotFound { .. } => ErrorCode::EspxNotFound,
            Error::HubUnreachable { .. } => ErrorCode::HubUnreachable,
            Error::HubServed(..) => ErrorCode::HubServed,
            Error::Remote(report) => report.code,
            Error::Interrupted => ErrorCode::Interrupted,
            Error::Io(..) => ErrorCode::Io,
        }
    }

    pub fn from_report(report: ErrorReport) -> Error {
        match report.code {
            ErrorCode::Interrupted => Error::Interrupted,
            ErrorCode::NothingSelected => Error::NothingSelected,
            ErrorCode::MonitorExtraArgs => Error::MonitorExtraArgs,
            ErrorCode::RustNotFound => Error::RustNotFound,
            ErrorCode::ProbeMissing => Error::ProbeMissing,
            ErrorCode::ProbeTimeout => Error::ProbeTimeout,
            _ => Error::Remote(report),
        }
    }

    pub fn leased_by(&self) -> Option<String> {
        match self {
            Error::BoardLeased { holder, .. } => Some(holder.clone()),
            Error::Remote(report) if report.code == ErrorCode::BoardLeased => Some(
                report
                    .message
                    .split_once(" is leased by ")
                    .and_then(|(_, rest)| rest.split_once(". Wait"))
                    .map_or_else(String::new, |(holder, _)| holder.to_string()),
            ),
            _ => None,
        }
    }

    pub fn report(&self) -> ErrorReport {
        ErrorReport {
            code: self.code(),
            message: self.to_string(),
        }
    }
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.report().serialize(serializer)
    }
}

fn shell_unsupported(shell: &str) -> String {
    if cfg!(windows) && shell.is_empty() {
        return "espx does not edit PowerShell profiles: add the lines `espx env` prints to yours, or add espx's bin folder to your PATH in Windows Settings".to_string();
    }
    format!("unsupported shell '{shell}': add `eval \"$(espx env)\"` (or the lines `espx env` prints) to your shell config yourself")
}

fn too_large(flash: u64, partition: u64, basis: PartitionBasis) -> String {
    let shrink = "Shrink the firmware (opt-level = \"z\", fewer features)";
    match basis {
        PartitionBasis::ProjectTable => format!("the image is {flash} bytes and the app partition in espflash.toml's partition table holds {partition}. {shrink}, or give the app a bigger partition in that table."),
        PartitionBasis::ProjectFlash => format!("the image is {flash} bytes and the app partition for the flash size in espflash.toml holds {partition}. {shrink}, or give it a partition table with a bigger app partition in espflash.toml."),
        PartitionBasis::BoardFlash => format!("the image is {flash} bytes and the app partition espflash makes for the board's flash holds {partition}. {shrink}, or give it a partition table in espflash.toml that gives the app more of the flash."),
        PartitionBasis::Assumed => format!("the image is {flash} bytes and the app partition holds {partition} on a {} MB flash, which espx assumes because espflash.toml names no flash size and the board's is not known. If the board's flash is bigger, set `[flash] size` in espflash.toml (`espx info` prints it); otherwise {}.", ASSUMED_FLASH / (1024 * 1024), shrink.to_lowercase()),
    }
}

fn memory_range(chip: &str, address: u64, length: u64) -> String {
    if length > crate::probe::MAX_READ {
        return format!(
            "a live read takes at most {} bytes at a time, and {length} were asked for. Read less, or read the parts one after another.",
            crate::probe::MAX_READ
        );
    }
    format!("{address:#x} plus {length} bytes is not word-aligned RAM or a register block espx reads on the {chip}, so it is not read. Pick a static from the firmware or an address in RAM.")
}

fn flash_range(address: u64, size: u64, flash: Option<u64>) -> String {
    if size == 0 {
        return "a flash read needs a length above zero. Pass the number of bytes to read, such as 0x1000.".to_string();
    }
    let end = address.saturating_add(size);
    match flash {
        Some(flash) => format!(
            "{address:#x} plus {size:#x} bytes ends at {end:#x}, past the end of the board's {} MB of flash at {flash:#x}. Read below {flash:#x}.",
            flash / (1024 * 1024)
        ),
        None => format!(
            "{address:#x} plus {size:#x} bytes ends at {end:#x}, past the 16 MB an ESP32's flash can hold. Read below 0x1000000."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_serialize_as_code_and_message() {
        let error = Error::ToolMissing("espflash");
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"code":"tool_missing","message":"`espflash` is not installed. Run `espx setup`."}"#
        );
        assert_eq!(Error::Interrupted.code(), ErrorCode::Interrupted);
        assert_eq!(
            Error::Io(io::Error::other("x")).report().code,
            ErrorCode::Io
        );
        let xtensa = Error::XtensaToolchainMissing {
            chip: "esp32s3".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&xtensa).unwrap()["code"],
            "xtensa_toolchain_missing"
        );
        assert_eq!(
            Error::BuildFailed {
                errors: 1,
                code: 101
            }
            .to_string(),
            "cargo build failed with 1 error. Fix it and build again."
        );
        assert_eq!(
            Error::BuildFailed {
                errors: 0,
                code: 101
            }
            .to_string(),
            "cargo build failed (exit code 101); its output above says why"
        );
        assert_eq!(
            serde_json::to_value(Error::ImageTooLarge {
                flash: 2,
                partition: 1,
                basis: PartitionBasis::Assumed
            })
            .unwrap()["code"],
            "image_too_large"
        );
        let report: ErrorReport =
            serde_json::from_str(r#"{"code":"timeout","message":"timed out after 30s"}"#).unwrap();
        assert_eq!(report.code, ErrorCode::Timeout);
        let leased = Error::BoardLeased {
            board: "58:8C".to_string(),
            holder: "espx desktop".to_string(),
        };
        let remote = Error::from_report(leased.report());
        assert!(matches!(remote, Error::Remote(_)));
        assert_eq!(remote.report(), leased.report());
        assert_eq!(leased.leased_by().as_deref(), Some("espx desktop"));
        assert_eq!(remote.leased_by().as_deref(), Some("espx desktop"));
        assert_eq!(Error::ProbeTimeout.leased_by(), None);
        assert!(matches!(
            Error::from_report(Error::Interrupted.report()),
            Error::Interrupted
        ));
    }
}
