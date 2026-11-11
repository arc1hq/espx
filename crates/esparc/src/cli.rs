use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "esparc",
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
        /// Chip to target (see `esparc chips`)
        #[arg(long)]
        chip: Option<String>,
        /// Board to target (see `esparc boards`)
        #[arg(long)]
        board: Option<String>,
        /// Directory to create the project in
        #[arg(long, default_value = ".")]
        dir: String,
        /// Pin the board's serial port in espflash_ports.toml
        #[arg(long)]
        port: Option<String>,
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
        /// Serial port (auto-detected when one board is connected, or read from espflash_ports.toml)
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
        /// Serial port (auto-detected when one board is connected, or read from espflash_ports.toml)
        #[arg(long)]
        port: Option<String>,
        /// Exit 0 once a monitor line matches this regex
        #[arg(long)]
        until: Option<String>,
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
    /// Watch a board's serial output (espflash monitor; Ctrl+R resets, Ctrl+C exits). With --until, --timeout, --json or --record esparc reads the port itself
    Monitor {
        /// Project directory; its release binary, if built, resolves backtraces
        #[arg(long, default_value = ".")]
        dir: String,
        /// Serial port (auto-detected when one board is connected, or read from espflash_ports.toml)
        #[arg(long)]
        port: Option<String>,
        /// Serial speed (115200, or MONITOR_BAUD, when omitted)
        #[arg(long)]
        baud: Option<u32>,
        /// Exit 0 once a line matches this regex
        #[arg(long)]
        until: Option<String>,
        /// Stop after this long (30s, 2m) and exit 124
        #[arg(long)]
        timeout: Option<String>,
        /// Newline-delimited JSON events on stdout
        #[arg(long)]
        json: bool,
        /// Write every event and the raw bytes to this file, for `esparc replay`
        #[arg(long, value_name = "PATH")]
        record: Option<String>,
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
    /// List supported boards
    Boards {
        #[arg(long)]
        json: bool,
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
    /// Read examples from the project's exact esp-hal release
    Examples {
        name: Option<String>,
        #[arg(long, default_value = ".")]
        dir: String,
    },
    /// Check rustup, cargo, the tools and the Rust targets, offline
    Doctor {
        /// One JSON document on stdout
        #[arg(long)]
        json: bool,
    },
    /// Install the esp-rs tools into ~/.esparc/bin and the Rust targets for your chips
    Setup {
        /// Chips to set up, comma-separated, or `all`. Default: every RISC-V chip. Xtensa
        /// chips (esp32, esp32s2, esp32s3) also install Espressif's Rust fork via espup
        #[arg(long)]
        chip: Option<String>,
        /// Append `eval "$(esparc env)"` to your shell config so plain cargo finds the tools
        #[arg(long)]
        shell: bool,
    },
    /// Remove what esparc setup installed; say what with flags, or choose with -i
    Uninstall {
        /// Remove ~/.esparc (the tools, the export file, the update cache)
        #[arg(long)]
        home: bool,
        /// Remove Espressif's Rust fork: espup uninstall, ~/.espup, the export file
        #[arg(long)]
        xtensa: bool,
        /// Remove the RISC-V Rust targets from rustup
        #[arg(long)]
        targets: bool,
        /// Remove the `eval "$(esparc env)"` line from your shell config
        #[arg(long)]
        shell: bool,
        /// Remove the esparc binary itself
        #[arg(long = "self")]
        binary: bool,
        /// Everything above
        #[arg(long)]
        all: bool,
        /// Ask about each item in the terminal
        #[arg(short = 'i', long)]
        interactive: bool,
    },
    /// Print the shell exports that put esparc's tools on the PATH: eval "$(esparc env)"
    Env,
    /// Speak JSON-RPC 2.0, one message per line, on stdio or on a Unix socket
    Serve {
        /// Listen on a Unix socket for several clients instead of stdio; default path ~/.esparc/esparc.sock
        #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "")]
        socket: Option<String>,
    },
    /// Update esparc itself to the latest release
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_selection_preserves_an_explicit_chip() {
        let cli =
            Cli::try_parse_from(["esparc", "new", "hello", "--board", "xiao-esp32c6"]).unwrap();
        assert!(
            matches!(cli.command, Command::New { chip: None, board: Some(board), .. } if board == "xiao-esp32c6")
        );
        let cli = Cli::try_parse_from([
            "esparc",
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
    fn everything_after_the_separator_is_passed_through() {
        let cli = Cli::try_parse_from(["esparc", "build", "--", "--features", "wifi"]).unwrap();
        let Command::Build { extra, json, .. } = cli.command else {
            panic!("not build");
        };
        assert_eq!(extra, ["--features", "wifi"]);
        assert!(!json);

        let cli = Cli::try_parse_from([
            "esparc",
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

        assert!(Cli::try_parse_from(["esparc", "build", "--features", "wifi"]).is_err());
    }

    #[test]
    fn serve_takes_an_optional_socket_path() {
        let cli = Cli::try_parse_from(["esparc", "serve"]).unwrap();
        assert!(matches!(cli.command, Command::Serve { socket: None }));
        let cli = Cli::try_parse_from(["esparc", "serve", "--socket"]).unwrap();
        assert!(matches!(cli.command, Command::Serve { socket: Some(path) } if path.is_empty()));
        let cli = Cli::try_parse_from(["esparc", "serve", "--socket", "/tmp/x.sock"]).unwrap();
        assert!(
            matches!(cli.command, Command::Serve { socket: Some(path) } if path == "/tmp/x.sock")
        );
    }

    #[test]
    fn run_and_monitor_take_until_and_timeout() {
        let cli = Cli::try_parse_from([
            "esparc",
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
            timeout,
            extra,
            ..
        } = cli.command
        else {
            panic!("not run");
        };
        assert_eq!(until.as_deref(), Some("ready|panic"));
        assert_eq!(timeout.as_deref(), Some("2m"));
        assert_eq!(extra, ["--features", "wifi"]);

        let cli = Cli::try_parse_from([
            "esparc",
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
    fn replay_takes_a_path_and_the_watch_flags() {
        let cli =
            Cli::try_parse_from(["esparc", "replay", "boot.jsonl", "--fast", "--json"]).unwrap();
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
        assert!(Cli::try_parse_from(["esparc", "replay"]).is_err());
    }
}
