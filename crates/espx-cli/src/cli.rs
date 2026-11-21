use clap::{Parser, Subcommand};
use espx_core::peek::ValueKind;

#[derive(Parser)]
#[command(
    name = "espx",
    about = "Rust on ESP32 with zero setup: install the tools, scaffold, build, flash and monitor",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Create a bare-metal Rust project for a chip (esp-generate)
    New {
        /// Project name; the project is created in <dir>/<name>
        name: String,
        /// Chip to target (see `espx chips`)
        #[arg(long)]
        chip: Option<String>,
        /// Board to target (see `espx boards`)
        #[arg(long)]
        board: Option<String>,
        /// Directory to create the project in
        #[arg(long, default_value = ".")]
        dir: String,
        /// Pin the board's serial port in espflash_ports.toml
        #[arg(long)]
        port: Option<String>,
        /// Bind the project to a physical board (its id, port or name) in espx.toml's [board] section
        #[arg(long = "board-id", value_name = "ID")]
        board_id: Option<String>,
        /// Extra esp-generate options (wifi, embassy, alloc, defmt, probe-rs, ...); `log` is on unless `defmt` is
        #[arg(short = 'o', long = "option")]
        options: Vec<String>,
        /// Pick options in esp-generate's terminal UI instead of headless generation
        #[arg(short = 'i', long)]
        interactive: bool,
    },
    /// Build the project (cargo build --release)
    Build {
        /// Project directory
        #[arg(long, default_value = ".")]
        dir: String,
        /// Newline-delimited JSON events on stdout
        #[arg(long)]
        json: bool,
        /// Extra arguments for cargo build, after --
        #[arg(last = true)]
        extra: Vec<String>,
    },
    /// Build and flash the project (cargo espflash flash --release)
    Flash {
        /// Project directory
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
        /// Flashing speed (espflash's default, or espflash.toml, when omitted)
        #[arg(long)]
        baud: Option<u32>,
        /// Open the serial monitor after flashing
        #[arg(long)]
        monitor: bool,
        /// Let espflash ask which board to use when several are connected
        #[arg(short = 'i', long)]
        interactive: bool,
        /// Newline-delimited JSON events on stdout
        #[arg(long)]
        json: bool,
        /// Extra arguments for cargo espflash flash, after --
        #[arg(last = true)]
        extra: Vec<String>,
    },
    /// Build, flash and open the serial monitor (cargo espflash flash --release --monitor)
    Run {
        /// Project directory
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
        /// Exit 0 once a monitor line matches this regex
        #[arg(long)]
        until: Option<String>,
        /// Exit 0 once lines matching each of these regexes have appeared (repeatable; matched in order, one line each)
        #[arg(long, value_name = "REGEX")]
        expect: Vec<String>,
        /// Exit 1 at once when a line matches this regex (repeatable)
        #[arg(long, value_name = "REGEX")]
        reject: Vec<String>,
        /// Stop monitoring after this long (30s, 2m) and exit 124
        #[arg(long)]
        timeout: Option<String>,
        /// Newline-delimited JSON events on stdout
        #[arg(long)]
        json: bool,
        /// Extra arguments for cargo espflash flash, after --
        #[arg(last = true)]
        extra: Vec<String>,
    },
    /// Watch a board's serial output. In a terminal without other flags this is espflash monitor (Ctrl+R resets, Ctrl+C exits); otherwise espx reads the port itself and follows the board through resets
    Monitor {
        /// Project directory; its release binary, if built, resolves backtraces
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
        /// Serial speed (115200, or MONITOR_BAUD, when omitted)
        #[arg(long)]
        baud: Option<u32>,
        /// Exit 0 once a line matches this regex
        #[arg(long)]
        until: Option<String>,
        /// Exit 0 once lines matching each of these regexes have appeared (repeatable; matched in order, one line each)
        #[arg(long, value_name = "REGEX")]
        expect: Vec<String>,
        /// Exit 1 at once when a line matches this regex (repeatable)
        #[arg(long, value_name = "REGEX")]
        reject: Vec<String>,
        /// Stop after this long (30s, 2m) and exit 124
        #[arg(long)]
        timeout: Option<String>,
        /// Newline-delimited JSON events on stdout
        #[arg(long)]
        json: bool,
        /// Write every event and the raw bytes to this file, for `espx replay`
        #[arg(long, value_name = "PATH")]
        record: Option<String>,
        /// Send each line typed on stdin to the board (espx reads the port itself)
        #[arg(long)]
        input: bool,
        /// Extra arguments for espflash monitor, after --
        #[arg(last = true)]
        extra: Vec<String>,
    },
    /// Play back a recording made with `monitor --record`, with its original timing
    Replay {
        /// The recording (newline-delimited JSON)
        path: String,
        /// Ignore the recorded timestamps and play back flat out
        #[arg(long)]
        fast: bool,
        /// Exit 0 once a line matches this regex
        #[arg(long)]
        until: Option<String>,
        /// Exit 0 once lines matching each of these regexes have appeared (repeatable; matched in order, one line each)
        #[arg(long, value_name = "REGEX")]
        expect: Vec<String>,
        /// Exit 1 at once when a line matches this regex (repeatable)
        #[arg(long, value_name = "REGEX")]
        reject: Vec<String>,
        /// Stop after this long (30s, 2m) and exit 124
        #[arg(long)]
        timeout: Option<String>,
        /// Newline-delimited JSON events on stdout
        #[arg(long)]
        json: bool,
    },
    /// Erase the whole flash of a connected board
    Erase {
        /// Serial port (auto-detected when one board is connected)
        #[arg(long)]
        port: Option<String>,
    },
    /// Remove build artifacts (cargo clean)
    Clean {
        /// Project directory
        #[arg(long, default_value = ".")]
        dir: String,
    },
    /// List the serial ports with a dev board on them
    Devices {
        /// List every serial port, not only known dev boards
        #[arg(long)]
        all: bool,
        /// Identify the chip on each port. This connects to and resets every board listed
        #[arg(long)]
        probe: bool,
        /// Keep running and report boards as they are plugged in and unplugged
        #[arg(long, conflicts_with_all = ["probe", "all"])]
        watch: bool,
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// Show chip, revision, crystal, flash size and MAC of a connected board (resets it)
    Info {
        /// Serial port (auto-detected when one board is connected)
        #[arg(long)]
        port: Option<String>,
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// List the supported chips with their architecture and Rust target
    Chips {
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// List supported boards, or name a connected one
    Boards {
        #[arg(long)]
        json: bool,
        #[command(subcommand)]
        action: Option<BoardsAction>,
    },
    /// Print board pins, USB identities and documentation
    Board {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Print resolved API dependency versions from Cargo.lock
    Deps {
        #[arg(long, default_value = ".")]
        dir: String,
        #[arg(long)]
        json: bool,
    },
    /// Inspect the firmware's memory: the release build's flash and RAM, and the board's flash
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },
    /// Check rustup, cargo, the tools and the Rust targets, offline
    Doctor {
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// Install the esp-rs tools into ~/.espx/bin and the Rust targets for your chips
    Setup {
        /// Chips to set up, comma-separated, or `all`. Default: every RISC-V chip. Xtensa
        /// chips (esp32, esp32s2, esp32s3) also install Espressif's Rust fork via espup
        #[arg(long)]
        chip: Option<String>,
        /// Append `eval "$(espx env)"` to your shell config so plain cargo finds the tools
        #[arg(long)]
        shell: bool,
        /// Also install probe-rs, which reads a running board's memory and pins over its USB-JTAG
        #[arg(long)]
        probe: bool,
    },
    /// Remove what espx setup installed; say what with flags, or choose with -i
    Uninstall {
        /// Remove ~/.espx (the tools, the export file, the update cache)
        #[arg(long)]
        home: bool,
        /// Remove Espressif's Rust fork: espup uninstall, ~/.espup, the export file
        #[arg(long)]
        xtensa: bool,
        /// Remove the RISC-V Rust targets from rustup
        #[arg(long)]
        targets: bool,
        /// Remove probe-rs from ~/.espx/bin
        #[arg(long)]
        probe: bool,
        /// Remove the `eval "$(espx env)"` line from your shell config
        #[arg(long)]
        shell: bool,
        /// Remove the espx binary itself
        #[arg(long = "self")]
        binary: bool,
        /// Everything above
        #[arg(long)]
        all: bool,
        /// Ask about each item in the terminal
        #[arg(short = 'i', long)]
        interactive: bool,
    },
    /// Show the agent audit log (~/.espx/agent.log): every tool call an agent made through espx
    Log {
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
        /// Only the last N entries
        #[arg(long, value_name = "N")]
        tail: Option<usize>,
    },
    /// Show what AI agents may do to boards in a project (`[agent]` in espx.toml), or change it
    Agent {
        /// Project directory
        #[arg(long, default_value = ".", global = true)]
        dir: String,
        /// One JSON document on stdout: the resulting policy
        #[arg(long, global = true)]
        json: bool,
        #[command(subcommand)]
        action: Option<AgentAction>,
    },
    /// Print the shell exports that put espx's tools on the PATH: eval "$(espx env)"
    Env,
    /// Print what an agent needs to write firmware here: chip, board pins, esp-hal version and features, the esp-hal examples link for its exact release, attached boards
    Context {
        /// Project directory
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board id (see `espx boards`) when the project does not record one
        #[arg(long)]
        board: Option<String>,
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// Serve the Model Context Protocol on stdio for AI agents (Claude Code, Cursor, Codex, ...)
    Mcp {
        #[command(subcommand)]
        action: Option<McpAction>,
    },
    /// Update espx itself to the latest release
    Update {
        /// Only report whether a newer release exists
        #[arg(long)]
        check: bool,
        /// Reinstall even when already on the latest release
        #[arg(long)]
        force: bool,
        /// Print nothing (used by the daily background check)
        #[arg(long, hide = true)]
        quiet: bool,
    },
}

#[derive(Subcommand)]
pub enum McpAction {
    /// Add espx to an MCP client: write its config file, or print the command that does
    Install {
        /// The client to configure
        #[arg(long, value_enum)]
        client: McpClient,
        /// Print the config instead of writing it
        #[arg(long)]
        print: bool,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum McpClient {
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
    Codex,
    Vscode,
}

#[derive(Subcommand)]
pub enum AgentAction {
    /// Change the policy; keys you leave out stay as they are, comments in espx.toml are kept
    #[command(group(clap::ArgGroup::new("change").required(true).multiple(true).args(["boards", "no_boards", "bound_board", "flash", "erase"])))]
    Set {
        /// The boards agents may touch, by id, name or port, comma-separated
        #[arg(long, value_delimiter = ',', value_name = "BOARDS", conflicts_with_all = ["no_boards", "bound_board"])]
        boards: Option<Vec<String>>,
        /// Let agents touch no board at all
        #[arg(long, conflicts_with = "bound_board")]
        no_boards: bool,
        /// Let agents touch only the project's `[board] id` (the default without `boards`)
        #[arg(long)]
        bound_board: bool,
        /// Whether agents may flash the allowed boards
        #[arg(long, value_enum)]
        flash: Option<Switch>,
        /// Whether agents may erase the allowed boards
        #[arg(long, value_enum)]
        erase: Option<Switch>,
    },
    /// The smallest change that lets agents do one thing to one board
    Allow {
        /// What to allow
        #[arg(value_enum)]
        action: AgentPermission,
        /// The board, by id, name or port; default: the project's board, else the one attached
        #[arg(long)]
        board: Option<String>,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Switch {
    On,
    Off,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum AgentPermission {
    Flash,
    Erase,
    Reset,
}

#[derive(Subcommand)]
pub enum MemoryAction {
    /// Flash and RAM used by the release build, by section, crate and symbol; no board needed
    Size {
        /// Project directory
        #[arg(long, default_value = ".")]
        dir: String,
        /// Only this memory region (Flash, RAM, RTC fast, ...)
        #[arg(long)]
        region: Option<String>,
        /// Only symbols from this crate (`Other` for symbols without one)
        #[arg(long = "crate", value_name = "CRATE")]
        krate: Option<String>,
        /// How many crates and symbols to list
        #[arg(long, value_name = "N", default_value_t = 10)]
        top: usize,
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// The board's partition table, read from its flash; reading resets the board
    Partitions {
        /// Project directory, for its bound board
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// Which firmware the board runs: this project's current build, another build of it, or something else; reading resets the board
    Firmware {
        /// Project directory, whose release build the board's firmware is compared with
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// Read bytes from the board's flash, as hex or into a file; reading resets the board
    Dump {
        /// Where to start, such as 0x8000
        #[arg(value_parser = number)]
        address: u64,
        /// How many bytes, such as 0xc00
        #[arg(value_parser = number)]
        length: u64,
        /// Write the bytes to this file instead of printing them as hex
        #[arg(short = 'o', long, value_name = "FILE")]
        output: Option<String>,
        /// Project directory, for its bound board
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
    },
    /// Read a static or an address of the running board over its USB-JTAG, while it runs
    Peek {
        /// A static of the release build (COUNTER or memtest::COUNTER), or an address such as 0x40800fc0
        what: String,
        /// Show the bytes as u8, u16, u32, u64, i8, i16, i32, i64, f32, f64, bool or hex (default: from the static's size)
        #[arg(long = "as", value_name = "TYPE", value_parser = value_kind)]
        kind: Option<ValueKind>,
        /// How many bytes to read (default: the static's size, else the type's width, else 4)
        #[arg(long, value_parser = number)]
        length: Option<u64>,
        /// Keep reading, one line each time the value changes, until Ctrl+C; a flash pauses it
        #[arg(long)]
        watch: bool,
        /// Reads per second with --watch, 1 to 10
        #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=10), requires = "watch")]
        rate: u32,
        /// The board's chip, when neither the project nor the board's USB ids say it
        #[arg(long)]
        chip: Option<String>,
        /// Project directory, whose release build names the statics and binds the board
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
        /// JSON on stdout: one document, or one line per change with --watch
        #[arg(long)]
        json: bool,
    },
    /// Every GPIO of the running board: level, direction, function and pad, read over its USB-JTAG
    Pins {
        /// Keep reading, one line per pin that changes, until Ctrl+C; a flash pauses it
        #[arg(long)]
        watch: bool,
        /// Reads per second with --watch, 1 to 10
        #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=10), requires = "watch")]
        rate: u32,
        /// The board's chip, when neither the project nor the board's USB ids say it
        #[arg(long)]
        chip: Option<String>,
        /// Project directory, for its chip and its bound board
        #[arg(long, default_value = ".")]
        dir: String,
        /// Board: a port, a board id or a name (default: [board] id in espx.toml, espflash_ports.toml, or the single connected board)
        #[arg(long)]
        port: Option<String>,
        /// JSON on stdout: one document, or one line per change with --watch
        #[arg(long)]
        json: bool,
    },
}

fn value_kind(text: &str) -> Result<ValueKind, String> {
    ValueKind::named(text).ok_or_else(|| {
        let names: Vec<&str> = ValueKind::ALL.iter().map(|kind| kind.name()).collect();
        format!("`{text}` is not a type; pick one of {}", names.join(", "))
    })
}

fn number(text: &str) -> Result<u64, String> {
    espx_core::image::parse_number(text)
        .ok_or_else(|| format!("`{text}` is not a number; write it in decimal or as 0x hex"))
}

#[derive(Subcommand)]
pub enum BoardsAction {
    /// Name a physical board in ~/.espx/boards.toml; `espx devices` shows it
    Name {
        /// The board's id, its port, or its current name
        board: String,
        /// The name: letters, digits, `-`, `_` and `.`
        name: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_selection_preserves_an_explicit_chip() {
        let cli = Cli::try_parse_from(["espx", "new", "hello", "--board", "xiao-esp32c6"]).unwrap();
        assert!(
            matches!(cli.command, Command::New { chip: None, board: Some(board), .. } if board == "xiao-esp32c6")
        );
        let cli = Cli::try_parse_from([
            "espx",
            "new",
            "hello",
            "--board",
            "xiao-esp32c6",
            "--chip",
            "esp32s3",
        ])
        .unwrap();
        assert!(matches!(cli.command, Command::New { chip: Some(chip), .. } if chip == "esp32s3"));
    }

    #[test]
    fn boards_lists_or_names_and_log_takes_a_tail() {
        let cli = Cli::try_parse_from(["espx", "boards", "--json"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Boards {
                json: true,
                action: None
            }
        ));
        let cli = Cli::try_parse_from(["espx", "boards", "name", "/dev/cu.usbmodem2101", "bench"])
            .unwrap();
        assert!(matches!(
            cli.command,
            Command::Boards { action: Some(BoardsAction::Name { board, name }), .. }
                if board == "/dev/cu.usbmodem2101" && name == "bench"
        ));
        let cli = Cli::try_parse_from(["espx", "log", "--tail", "5", "--json"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Log {
                json: true,
                tail: Some(5)
            }
        ));
        let cli = Cli::try_parse_from(["espx", "new", "x", "--board-id", "bench"]).unwrap();
        assert!(matches!(cli.command, Command::New { board_id: Some(id), .. } if id == "bench"));
    }

    #[test]
    fn agent_policy_flags_parse_and_board_lists_split_on_commas() {
        let cli = Cli::try_parse_from(["espx", "agent", "--json"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent {
                json: true,
                action: None,
                ..
            }
        ));
        let cli = Cli::try_parse_from([
            "espx",
            "agent",
            "--dir",
            "x",
            "set",
            "--boards",
            "bench,lab",
            "--flash",
            "off",
        ])
        .unwrap();
        let Command::Agent {
            dir,
            action:
                Some(AgentAction::Set {
                    boards: Some(boards),
                    flash: Some(Switch::Off),
                    erase: None,
                    no_boards: false,
                    bound_board: false,
                }),
            ..
        } = cli.command
        else {
            panic!("not agent set");
        };
        assert_eq!(
            (dir.as_str(), boards),
            ("x", vec!["bench".to_string(), "lab".to_string()])
        );
        assert!(
            Cli::try_parse_from(["espx", "agent", "set", "--boards", "a", "--no-boards"]).is_err()
        );
        assert!(Cli::try_parse_from(["espx", "agent", "set"]).is_err());
        let cli =
            Cli::try_parse_from(["espx", "agent", "allow", "erase", "--board", "bench"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent { action: Some(AgentAction::Allow { action: AgentPermission::Erase, board: Some(board) }), .. }
                if board == "bench"
        ));
    }

    #[test]
    fn everything_after_the_separator_is_passed_through() {
        let cli = Cli::try_parse_from(["espx", "build", "--", "--features", "wifi"]).unwrap();
        let Command::Build { extra, json, .. } = cli.command else {
            panic!("not build");
        };
        assert_eq!(extra, ["--features", "wifi"]);
        assert!(!json);

        let cli = Cli::try_parse_from([
            "espx",
            "flash",
            "--json",
            "--port",
            "/dev/x",
            "--",
            "--erase-parts",
            "otadata",
            "-i",
        ])
        .unwrap();
        let Command::Flash {
            extra, json, port, ..
        } = cli.command
        else {
            panic!("not flash");
        };
        assert_eq!(extra, ["--erase-parts", "otadata", "-i"]);
        assert!(json);
        assert_eq!(port.as_deref(), Some("/dev/x"));

        assert!(Cli::try_parse_from(["espx", "build", "--features", "wifi"]).is_err());
    }

    #[test]
    fn monitor_takes_input_and_devices_takes_watch() {
        let cli = Cli::try_parse_from(["espx", "monitor", "--input", "--port", "bench"]).unwrap();
        assert!(matches!(cli.command, Command::Monitor { input: true, .. }));
        let cli = Cli::try_parse_from(["espx", "devices", "--watch", "--json"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Devices {
                watch: true,
                json: true,
                ..
            }
        ));
        assert!(Cli::try_parse_from(["espx", "devices", "--watch", "--probe"]).is_err());
        assert!(Cli::try_parse_from(["espx", "serve"]).is_err());
    }

    #[test]
    fn mcp_serves_by_default_and_installs_per_client() {
        let cli = Cli::try_parse_from(["espx", "mcp"]).unwrap();
        assert!(matches!(cli.command, Command::Mcp { action: None }));
        let cli =
            Cli::try_parse_from(["espx", "mcp", "install", "--client", "claude-code"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Mcp {
                action: Some(McpAction::Install {
                    client: McpClient::ClaudeCode,
                    print: false
                })
            }
        ));
        assert!(Cli::try_parse_from(["espx", "mcp", "install", "--client", "emacs"]).is_err());
        let cli = Cli::try_parse_from(["espx", "context", "--json"]).unwrap();
        assert!(matches!(cli.command, Command::Context { json: true, .. }));
    }

    #[test]
    fn run_and_monitor_take_until_and_timeout() {
        let cli = Cli::try_parse_from([
            "espx",
            "run",
            "--until",
            "ready|panic",
            "--timeout",
            "2m",
            "--",
            "--features",
            "wifi",
        ])
        .unwrap();
        let Command::Run {
            until,
            expect,
            reject,
            timeout,
            extra,
            ..
        } = cli.command
        else {
            panic!("not run");
        };
        assert_eq!(until.as_deref(), Some("ready|panic"));
        assert!(expect.is_empty() && reject.is_empty());
        assert_eq!(timeout.as_deref(), Some("2m"));
        assert_eq!(extra, ["--features", "wifi"]);

        let cli = Cli::try_parse_from([
            "espx",
            "monitor",
            "--timeout",
            "10s",
            "--record",
            "boot.jsonl",
        ])
        .unwrap();
        let Command::Monitor {
            until,
            timeout,
            baud,
            record,
            extra,
            ..
        } = cli.command
        else {
            panic!("not monitor");
        };
        assert_eq!(until, None);
        assert_eq!(timeout.as_deref(), Some("10s"));
        assert_eq!(baud, None);
        assert_eq!(record.as_deref(), Some("boot.jsonl"));
        assert!(extra.is_empty());
    }

    #[test]
    fn expect_and_reject_repeat() {
        let cli = Cli::try_parse_from([
            "espx", "monitor", "--expect", "boot", "--expect", "ready", "--reject", "PANIC",
            "--reject", "rst:0x7",
        ])
        .unwrap();
        let Command::Monitor { expect, reject, .. } = cli.command else {
            panic!("not monitor");
        };
        assert_eq!(expect, ["boot", "ready"]);
        assert_eq!(reject, ["PANIC", "rst:0x7"]);
        let cli = Cli::try_parse_from(["espx", "replay", "x.jsonl", "--reject", "panic"]).unwrap();
        assert!(matches!(cli.command, Command::Replay { reject, .. } if reject == ["panic"]));
    }

    #[test]
    fn replay_takes_a_path_and_the_watch_flags() {
        let cli =
            Cli::try_parse_from(["espx", "replay", "boot.jsonl", "--fast", "--json"]).unwrap();
        let Command::Replay {
            path,
            fast,
            until,
            json,
            ..
        } = cli.command
        else {
            panic!("not replay");
        };
        assert_eq!(path, "boot.jsonl");
        assert!(fast && json);
        assert_eq!(until, None);
        assert!(Cli::try_parse_from(["espx", "replay"]).is_err());
    }

    #[test]
    fn memory_reads_take_hex_or_decimal() {
        let cli = Cli::try_parse_from(["espx", "memory", "dump", "0x8000", "3072", "-o", "t.bin"])
            .unwrap();
        assert!(matches!(
            cli.command,
            Command::Memory { action: MemoryAction::Dump { address: 0x8000, length: 3072, output: Some(file), .. } } if file == "t.bin"
        ));
        assert!(Cli::try_parse_from(["espx", "memory", "dump", "0x8g", "1"]).is_err());
        let cli =
            Cli::try_parse_from(["espx", "memory", "firmware", "--port", "kitchen", "--json"])
                .unwrap();
        assert!(matches!(
            cli.command,
            Command::Memory { action: MemoryAction::Firmware { port: Some(port), json: true, .. } } if port == "kitchen"
        ));
        let cli = Cli::try_parse_from([
            "espx", "memory", "peek", "COUNTER", "--as", "f32", "--watch", "--rate", "1",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Command::Memory { action: MemoryAction::Peek { what, kind: Some(ValueKind::F32), watch: true, rate: 1, .. } } if what == "COUNTER"
        ));
        assert!(Cli::try_parse_from(["espx", "memory", "peek", "X", "--as", "u128"]).is_err());
        assert!(Cli::try_parse_from(["espx", "memory", "peek", "X", "--rate", "2"]).is_err());
        assert!(
            Cli::try_parse_from(["espx", "memory", "pins", "--watch", "--rate", "11"]).is_err()
        );
        assert!(Cli::try_parse_from(["espx", "memory", "pins", "--watch", "--json"]).is_ok());
    }
}
