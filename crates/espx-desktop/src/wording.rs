use espx_core::error::{ErrorCode, ErrorReport};
use espx_core::recover::HumanAction;
use espx_core::size::{AppPartition, PartitionBasis, ASSUMED_FLASH};
use espx_core::Error;
use espx_desktop::ui::bytes_text;

pub const DOWNLOAD_MODE: &str =
    "The bootloader did not answer, also at the slower 115200 baud. Hold the BOOT button, tap RESET, then let go of BOOT.";
pub const REPLUG: &str =
    "The board is not on the USB bus. Plug it in, or unplug it and plug it back in, with a data cable.";

pub fn need(action: HumanAction) -> &'static str {
    match action {
        HumanAction::DownloadMode => DOWNLOAD_MODE,
        HumanAction::Replug => REPLUG,
    }
}

pub fn not_flashed(action: HumanAction) -> &'static str {
    match action {
        HumanAction::DownloadMode => {
            "The board's bootloader did not answer, so nothing was flashed."
        }
        HumanAction::Replug => "The board is not plugged in, so nothing was flashed.",
    }
}

pub const UPLOAD_CORRUPTED: &str = "The board answered, but what was sent to it arrived corrupted, so it could not be flashed. Its USB serial chip is probably on the Mac's built-in driver. Install the chip maker's driver and turn it on in System Settings, under General, Login Items & Extensions, Driver Extensions, or plug the cable into the board's other USB port, labelled USB.";

pub fn error(error: &Error) -> String {
    match error {
        Error::NotProject(dir) => format!(
            "{dir} has no Cargo.toml, so it is not a Rust project. Open the project's own folder, or start one with New project."
        ),
        Error::XtensaToolchainMissing { chip } => format!(
            "The {chip} needs Espressif's Rust fork for Xtensa chips, which is not installed. Install it with Install Xtensa toolchain on the Toolchain page."
        ),
        Error::BoardChipMismatch { board, chip } => {
            format!("The {board} does not use the {chip}. Choose the board's own chip.")
        }
        Error::BadProjectName { name, reason } => format!(
            "{name} cannot be a project name: {}. Pick another name.",
            reason.replace('`', "")
        ),
        Error::ToolMissing(tool) => {
            format!("{tool} is not installed. Install the toolchain on the Toolchain page.")
        }
        Error::BoardUnreachable { port, detail } => format!(
            "Could not talk to the board{}: {detail}. Check the cable, and make sure no other app has the port open.",
            port.as_ref()
                .map(|port| format!(" on {port}"))
                .unwrap_or_default()
        ),
        Error::InstallFailed { path, source } => format!("Could not replace {path}: {source}."),
        Error::DeleteFailed { path, source } => format!(
            "Could not delete {path}: {source}. Check that you may change that folder in Finder."
        ),
        Error::Timeout { after, .. } => format!("Timed out after {after}."),
        Error::BuildFailed { errors, .. } => build_failed(*errors),
        Error::ImageTooLarge {
            flash,
            partition,
            basis,
        } => too_large(*flash, *partition, *basis),
        Error::BoardLeased { holder, .. } => format!(
            "The board is in use by {}. Try again once it is done.",
            holder_name(holder).unwrap_or_else(|| "this app".to_string())
        ),
        Error::BoardGone { after, .. } => format!(
            "The board did not come back within {after}. Press its reset button or plug it in again; the app keeps looking for it."
        ),
        Error::PortRequired { ports } if !ports.is_empty() => format!(
            "Several boards are plugged in ({}) and this project is not bound to one. Unplug the others, or put the board's id under [board] in the project's espx.toml.",
            ports.join(", ")
        ),
        Error::BadBoardName(name) => format!(
            "{name} cannot be a board name. Use letters, digits, -, _ and ., starting with a letter or digit."
        ),
        Error::NameTaken { name, .. } => format!(
            "Another board is already called {name}. Pick another name, or rename that board first."
        ),
        Error::PolicyDenied { action, .. } => policy_denied(action),
        Error::PolicyNotEditable { path } => format!(
            "{path} sets the agent permissions as an inline table or with dotted keys, which the app cannot change in place. Move them into an [agent] section, or edit the file by hand."
        ),
        Error::ClientNotFound { program, .. } => {
            format!("{program} was not found on this Mac. Install it, then check again.")
        }
        Error::ClientCommandFailed { detail, .. } => format!("The command failed: {detail}."),
        Error::UploadCorrupted { .. } => UPLOAD_CORRUPTED.to_string(),
        Error::FlashRange {
            address,
            size,
            flash,
        } => flash_range(*address, *size, *flash),
        Error::ProbeUnsupported { chip } => format!(
            "The {chip} has no built-in debug port, so its memory and pins cannot be read while it runs. That needs an external JTAG probe."
        ),
        Error::ProbeFailed { detail } => format!(
            "Could not read the board's memory: {detail}. Try again; if it keeps failing, unplug the board and plug it back in."
        ),
        Error::Remote(report) => said(report),
        _ => worded(error.code(), &error.to_string()),
    }
}

fn too_large(flash: u64, partition: u64, basis: PartitionBasis) -> String {
    let sizes = format!(
        "The firmware is {} and the app partition holds only {}",
        bytes_text(flash),
        bytes_text(partition)
    );
    let smaller = "Make the firmware smaller, with opt-level = \"z\" or fewer features";
    match basis {
        PartitionBasis::ProjectTable => format!(
            "{sizes}, in the project's partition table. {smaller}, or give the app a bigger partition in that table."
        ),
        PartitionBasis::ProjectFlash | PartitionBasis::BoardFlash => format!(
            "{sizes}. {smaller}, or give it a partition table in espflash.toml that leaves the app more of the flash."
        ),
        PartitionBasis::Assumed => format!(
            "{sizes} if the board has {} of flash, which the app assumes until it knows the board's. If the board's flash is bigger, read the board on the Memory page's Flash tab or set its flash size in espflash.toml, then build again. Otherwise make the firmware smaller, with opt-level = \"z\" or fewer features.",
            flash_text(ASSUMED_FLASH)
        ),
    }
}

fn flash_text(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes.is_multiple_of(MIB) {
        format!("{} MB", bytes / MIB)
    } else {
        bytes_text(bytes)
    }
}

pub fn partition_size(flash: u64, partition: AppPartition) -> String {
    let sizes = format!("{} of {}", bytes_text(flash), bytes_text(partition.size));
    match partition.basis {
        PartitionBasis::Assumed => format!(
            "{sizes}, if the board has {} of flash",
            flash_text(ASSUMED_FLASH)
        ),
        PartitionBasis::ProjectTable
        | PartitionBasis::ProjectFlash
        | PartitionBasis::BoardFlash => sizes,
    }
}

pub fn measured_against(
    partition: AppPartition,
    board_flash: Option<u64>,
    board: Option<&str>,
) -> String {
    match partition.basis {
        PartitionBasis::ProjectTable => {
            "The app partition comes from the partition table in the project's espflash.toml."
                .to_string()
        }
        PartitionBasis::ProjectFlash => {
            "The app partition follows the flash size set in the project's espflash.toml."
                .to_string()
        }
        PartitionBasis::BoardFlash => match (board_flash, board) {
            (Some(flash), Some(board)) => format!(
                "The app partition is the one espflash makes for the {} of flash on {board}.",
                flash_text(flash)
            ),
            _ => "The app partition is the one espflash makes for the board's flash.".to_string(),
        },
        PartitionBasis::Assumed => format!(
            "The board's flash size is not known yet, so this assumes {}. {}",
            flash_text(ASSUMED_FLASH),
            if board.is_some() {
                "Read the board on the Flash tab to measure against its own."
            } else {
                "Plug in the board and read it on the Flash tab to measure against its own."
            }
        ),
    }
}

pub fn said(report: &ErrorReport) -> String {
    worded(report.code, &report.message)
}

pub fn result<T>(result: Result<T, Error>) -> Result<T, String> {
    result.map_err(|failure| error(&failure))
}

fn build_failed(errors: usize) -> String {
    match errors {
        0 => "The build failed. The output says why.".to_string(),
        1 => "The build failed with 1 error. The Problems tab shows it.".to_string(),
        count => format!("The build failed with {count} errors. The Problems tab lists them."),
    }
}

fn policy_denied(action: &str) -> String {
    format!(
        "The project's espx.toml does not let agents {action} this board. Allow it on the AI agents page."
    )
}

fn flash_range(address: u64, size: u64, flash: Option<u64>) -> String {
    if size == 0 {
        return "Enter how many bytes to read.".to_string();
    }
    match flash {
        Some(flash) => format!(
            "{address:#x} and {} after it run past the end of the board's {} of flash. Read below {flash:#x}.",
            bytes_text(size),
            bytes_text(flash)
        ),
        None => format!(
            "{address:#x} and {} after it run past the end of any ESP32's flash. Read below 0x1000000.",
            bytes_text(size)
        ),
    }
}

const PROBE_MISSING: &str =
    "Reading a running board's memory and pins needs probe-rs. Install it on the Toolchain page.";
const PROBE_NOT_FOUND: &str =
    "The board's debug port did not answer. Plug the board in by the chip's own USB port, not by a USB-to-UART bridge.";
const PROBE_UNSUPPORTED: &str =
    "This chip has no built-in debug port, so its memory and pins cannot be read while it runs.";
const PROBE_BUSY: &str =
    "Another app has the board's debug port open, such as OpenOCD or a debugger. Close it and try again.";
const PROBE_TIMEOUT: &str =
    "Reading the board's memory stopped answering. Try again; if it keeps happening, unplug the board and plug it back in.";
const PROBE_FAILED: &str =
    "Could not read the board's memory. Try again; if it keeps failing, unplug the board and plug it back in.";
const MEMORY_RANGE: &str = "That address is not memory the app reads from a running board.";
const UNKNOWN_SYMBOL: &str =
    "The firmware has no static by that name. Build the project again if you just added it.";
const BOARD_CHIP_UNKNOWN: &str =
    "Could not tell which chip this board has. Pick the board's project above.";
const PINS_UNKNOWN: &str =
    "The app does not know this chip's pin registers yet. Pins can be read on the ESP32-C6 and ESP32-S3.";
const TOOL_MISSING: &str =
    "A tool espx needs is not installed. Install the toolchain on the Toolchain page.";
const BUNDLE_INVALID: &str =
    "The downloaded update failed its integrity check, so nothing was replaced. Try again later.";
const NOT_BUNDLED: &str =
    "espx is running from a build folder, not as an installed app, so it cannot update itself.";
const RUST_NOT_FOUND: &str =
    "rustup and cargo are not installed. Install them from rustup.rs, then check the toolchain again.";
const XTENSA_TOOLCHAIN_MISSING: &str =
    "This chip needs Espressif's Rust fork for Xtensa chips. Install it with Install Xtensa toolchain on the Toolchain page.";
const BOARD_UNREACHABLE: &str =
    "Could not talk to the board. Check the cable, and make sure no other app has the port open.";

fn worded(code: ErrorCode, message: &str) -> String {
    let fixed = match code {
        ErrorCode::NotProject => "The folder has no Cargo.toml, so it is not a Rust project.",
        ErrorCode::RustNotFound => RUST_NOT_FOUND,
        ErrorCode::XtensaToolchainMissing => XTENSA_TOOLCHAIN_MISSING,
        ErrorCode::UnknownChip => "espx does not know this chip.",
        ErrorCode::UnknownBoard => "espx does not know this board.",
        ErrorCode::BoardChipMismatch => "The board does not use this chip. Choose the board's own chip.",
        ErrorCode::BadProjectName => "That cannot be a project name. Pick another name.",
        ErrorCode::ToolMissing => TOOL_MISSING,
        ErrorCode::BoardUnreachable => BOARD_UNREACHABLE,
        ErrorCode::UnsupportedPlatform => "No espx release is published for this computer.",
        ErrorCode::SignatureMissing | ErrorCode::SignatureInvalid => {
            "The update did not carry a valid espx signature, so it was not installed. Try again later."
        }
        ErrorCode::ManagedByApp | ErrorCode::ManagedByCargo => {
            "This copy of espx is updated another way."
        }
        ErrorCode::BundleInvalid => BUNDLE_INVALID,
        ErrorCode::NotBundled => NOT_BUNDLED,
        ErrorCode::InstallFailed => "Could not replace an installed file.",
        ErrorCode::DeleteFailed => "Could not delete the file.",
        ErrorCode::ShellUnsupported
        | ErrorCode::NotATty
        | ErrorCode::NothingSelected
        | ErrorCode::BadPattern
        | ErrorCode::BadDuration
        | ErrorCode::MonitorExtraArgs => "The request was not valid.",
        ErrorCode::Timeout => "Timed out.",
        ErrorCode::MonitorClosed => "The monitor stopped before the line it waited for.",
        ErrorCode::Rejected => "The board printed a line that was not expected.",
        ErrorCode::BuildFailed => "The build failed. The output says why.",
        ErrorCode::ImageTooLarge => "The firmware is larger than the app partition.",
        ErrorCode::ElfUnreadable => "Could not read the firmware file. Build the project again.",
        ErrorCode::NotBuilt => "The project has not been built yet. Build it first.",
        ErrorCode::UnknownProjectChip => {
            "Could not tell which chip the project is for. Check the target in .cargo/config.toml."
        }
        ErrorCode::UnknownRegion => "The firmware has no memory region by that name.",
        ErrorCode::UnknownCrate => "No part of the firmware comes from a crate by that name.",
        ErrorCode::FlashRange => "That part of the flash is past its end.",
        ErrorCode::BoardLeased => "The board is in use. Try again once it is done.",
        ErrorCode::BoardGone => {
            "The board did not come back. Press its reset button or plug it in again."
        }
        ErrorCode::NotAttached => "The board's monitor is not open. Start the monitor first.",
        ErrorCode::SessionClosed => "The monitor session ended. Start the monitor again.",
        ErrorCode::PortRequired => "No board is plugged in. Connect one with a USB cable.",
        ErrorCode::BoardNotAttached => {
            "The board is not plugged in. Plug it in with a data cable."
        }
        ErrorCode::BadBoardName => {
            "That cannot be a board name. Use letters, digits, -, _ and ., starting with a letter or digit."
        }
        ErrorCode::NameTaken => "Another board already has that name. Pick another name.",
        ErrorCode::PolicyDenied => {
            "The project's espx.toml does not let agents do that to this board. Allow it on the AI agents page."
        }
        ErrorCode::PolicyNotEditable => {
            "The project's espx.toml sets the agent permissions in a way the app cannot change in place. Edit the file by hand."
        }
        ErrorCode::ClientNotFound => "The agent's app was not found on this Mac. Install it, then check again.",
        ErrorCode::ClientCommandFailed => "The agent's command failed.",
        ErrorCode::EspxNotFound => {
            "The espx command-line tool is not installed, and agents start espx through it."
        }
        ErrorCode::HubUnreachable => "Lost the connection to the boards. Try again.",
        ErrorCode::HubServed => "Another espx app or terminal already has the boards open.",
        ErrorCode::Interrupted => "Stopped.",
        ErrorCode::UploadCorrupted => UPLOAD_CORRUPTED,
        ErrorCode::ProbeMissing => PROBE_MISSING,
        ErrorCode::ProbeNotFound => PROBE_NOT_FOUND,
        ErrorCode::ProbeUnsupported => PROBE_UNSUPPORTED,
        ErrorCode::ProbeBusy => PROBE_BUSY,
        ErrorCode::ProbeTimeout => PROBE_TIMEOUT,
        ErrorCode::ProbeFailed => PROBE_FAILED,
        ErrorCode::MemoryRange => MEMORY_RANGE,
        ErrorCode::UnknownSymbol => UNKNOWN_SYMBOL,
        ErrorCode::BoardChipUnknown => BOARD_CHIP_UNKNOWN,
        ErrorCode::PinsUnknown => PINS_UNKNOWN,
        ErrorCode::ProjectExists
        | ErrorCode::NotADirectory
        | ErrorCode::Dependencies
        | ErrorCode::EnvCapture
        | ErrorCode::Spawn
        | ErrorCode::CommandFailed
        | ErrorCode::WriteFailed
        | ErrorCode::Fetch
        | ErrorCode::Manifest
        | ErrorCode::ToolUnavailable
        | ErrorCode::ArchiveMissing
        | ErrorCode::ChecksumMismatch
        | ErrorCode::Recording
        | ErrorCode::Config
        | ErrorCode::ClientConfig
        | ErrorCode::Io => return sentence(message),
    };
    fixed.to_string()
}

fn sentence(message: &str) -> String {
    let word = message.split_whitespace().next().unwrap_or_default();
    if !word.chars().all(|c| c.is_ascii_lowercase()) {
        return message.to_string();
    }
    let mut chars = message.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub fn holder_name(holder: &str) -> Option<String> {
    if holder == crate::session::HOLDER {
        return None;
    }
    let named = match holder
        .strip_prefix("espx mcp (")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        Some(client) => format!("the agent {client}"),
        None if holder.starts_with("espx") => "espx in a terminal".to_string(),
        None => holder.to_string(),
    };
    Some(named)
}

#[cfg(test)]
mod tests {
    use super::{error, holder_name, measured_against, partition_size, said};
    use espx_core::error::{ErrorCode, ErrorReport};
    use espx_core::recover::{self, HumanAction, NeedsHuman};
    use espx_core::size::{AppPartition, FlashConfig, PartitionBasis};
    use espx_core::Error;

    fn plain(text: &str) {
        assert!(!text.contains('`'), "{text}");
        assert!(!text.contains("espx devices"), "{text}");
        assert!(!text.contains("--"), "{text}");
        assert!(!text.to_lowercase().contains("ask a person"), "{text}");
    }

    #[test]
    fn errors_the_app_shows_name_no_command() {
        let errors = [
            Error::BoardUnreachable {
                port: Some("/dev/cu.usbmodem2101".into()),
                detail: "Device or resource busy".into(),
            },
            Error::BoardNotAttached("58:8C:81:53:AD:2C".into()),
            Error::PortRequired { ports: Vec::new() },
            Error::PortRequired {
                ports: vec!["/dev/a".into(), "/dev/b".into()],
            },
            Error::ToolMissing("cargo-espflash"),
            Error::XtensaToolchainMissing {
                chip: "esp32s3".into(),
            },
            Error::NotProject("/tmp/x".into()),
            Error::RustNotFound,
            Error::BuildFailed {
                errors: 2,
                code: 101,
            },
            Error::ImageTooLarge {
                flash: 2_000_000,
                partition: 1_000_000,
                basis: PartitionBasis::Assumed,
            },
            Error::ImageTooLarge {
                flash: 2_000_000,
                partition: 1_000_000,
                basis: PartitionBasis::BoardFlash,
            },
            Error::BoardLeased {
                board: "x".into(),
                holder: "espx mcp (claude-code)".into(),
            },
            Error::BadBoardName("a b".into()),
            Error::NameTaken {
                name: "lab".into(),
                id: "x".into(),
            },
            Error::PolicyDenied {
                action: "flash",
                board: "x".into(),
            },
            Error::PolicyNotEditable {
                path: "espx.toml".into(),
            },
            Error::BadProjectName {
                name: "a b".into(),
                reason: "use only ASCII letters, digits, `-` and `_`",
            },
            Error::EspxNotFound {
                bin: "~/.espx/bin".into(),
            },
            Error::HubUnreachable {
                path: "hub.sock".into(),
                detail: "gone".into(),
            },
        ];
        for failure in &errors {
            plain(&error(failure));
        }
    }

    #[test]
    fn a_remote_error_is_worded_by_its_code() {
        let report = ErrorReport {
            code: ErrorCode::BoardNotAttached,
            message: "board `x` is not connected. Plug it in, or pick another with --port from `espx devices`".into(),
        };
        let text = error(&Error::Remote(report.clone()));
        plain(&text);
        assert_eq!(text, said(&report));
        let config = ErrorReport {
            code: ErrorCode::Config,
            message: "espx.toml: bad key. Fix the file".into(),
        };
        assert_eq!(said(&config), "espx.toml: bad key. Fix the file");
        let fetch = ErrorReport {
            code: ErrorCode::Fetch,
            message: "could not fetch x".into(),
        };
        assert_eq!(said(&fetch), "Could not fetch x");
    }

    #[test]
    fn needs_are_worded_for_the_person_at_the_window() {
        for action in [HumanAction::DownloadMode, HumanAction::Replug] {
            assert!(NeedsHuman::new(action).message.contains("Ask a person"));
            plain(super::need(action));
        }
        let missing = recover::diagnose(&Error::BoardNotAttached("x".into()), &[], false);
        assert_eq!(missing.map(|needs| needs.action), Some(HumanAction::Replug));
    }

    #[test]
    fn the_app_partition_says_what_it_is_measured_against() {
        let assumed = FlashConfig::Detected.partition(None).unwrap();
        let board = FlashConfig::Detected.partition(Some(8 << 20)).unwrap();
        assert_eq!(partition_size(98_256, board), "96 KB of 7.9 MB");
        assert_eq!(
            partition_size(98_256, assumed),
            "96 KB of 3.9 MB, if the board has 4 MB of flash"
        );
        assert_eq!(
            measured_against(board, Some(8 << 20), Some("ESP32-C6-DevKitC-1")),
            "The app partition is the one espflash makes for the 8 MB of flash on ESP32-C6-DevKitC-1."
        );
        let table = AppPartition {
            size: 1 << 20,
            basis: PartitionBasis::ProjectTable,
        };
        for (partition, board) in [
            (assumed, None),
            (assumed, Some("lab")),
            (board, None),
            (table, None),
        ] {
            plain(&measured_against(partition, None, board));
        }
        assert!(measured_against(assumed, None, None).contains("assumes 4 MB"));
    }

    #[test]
    fn holders_read_as_who_has_the_board() {
        assert_eq!(holder_name(crate::session::HOLDER), None);
        assert_eq!(
            holder_name("espx mcp (claude-code)").as_deref(),
            Some("the agent claude-code")
        );
        assert_eq!(
            holder_name("espx flash").as_deref(),
            Some("espx in a terminal")
        );
    }
}
