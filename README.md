# espx

espx sets up the Rust toolchain for ESP32, creates esp-hal projects, and
builds, flashes and monitors the boards on your desk. It ships as a desktop
app, the `espx` command and an MCP server for coding agents, all on one Rust
core.

It doesn't reimplement the toolchain. espx installs pinned builds of
espflash, cargo-espflash and esp-generate into `~/.espx/bin`, checks each
against a SHA-256, and runs them with the right flags. The full docs are at
[espx.dev](https://www.espx.dev/docs).

## Install

On an Apple silicon Mac, or on Linux for arm64 or x86_64:

```sh
curl -fsSL https://www.espx.dev/install.sh | sh                  # the espx command, into ~/.espx/bin
curl -fsSL https://www.espx.dev/install.sh | sh -s -- --desktop  # and the app, into ~/Applications
```

The app carries its own copy of the command and offers to link it into
`~/.espx/bin`; it updates itself and that copy. `espx update` updates a
standalone `espx`. Every file is signed with the espx release key
(minisign, key `DC7D2A30607CC7E8`), and espx checks the signature and the
SHA-256 before it installs anything. [espx.dev/download](https://www.espx.dev/download)
has the disk image and every file with its checksum.

On Windows (x86_64) espx builds from source with the MSVC toolchain, and
`espx setup` works there. Releases after 0.2.0 install it with
`irm https://www.espx.dev/install.ps1 | iex`.

To build from source you need [rustup](https://rustup.rs) with a stable
toolchain:

```sh
cargo install --path crates/espx-cli   # the espx command
cargo run --release -p espx-desktop    # the desktop app
```

## Quick start

```sh
espx setup          # tools into ~/.espx/bin, RISC-V targets into rustup
espx new blinky     # an esp-hal project for the ESP32-C6
cd blinky
espx run            # build, flash and watch the serial output
```

With one board plugged in you never name a port. `espx new --chip esp32c3`
picks another chip.

## Commands

| Command | What it does |
| --- | --- |
| `espx setup` | install the tools and Rust targets, `--chip esp32s3` for an Xtensa chip, `--probe` for probe-rs |
| `espx new <name>` | create a project with esp-generate, plus an `AGENTS.md` for coding agents |
| `espx build` | release build, with compiler errors and the image size against the app partition |
| `espx flash` | flash the board, and say when it needs BOOT held or a replug |
| `espx run` | build, flash and monitor |
| `espx monitor` | read the serial port with boot reasons, defmt decoded and panics resolved to file and line |
| `espx replay <path>` | play a `monitor --record` file back with its original timing |
| `espx erase` | erase the flash |
| `espx clean` | `cargo clean` |
| `espx devices` | list attached boards, `--watch` to follow plugs and unplugs |
| `espx info` | a board's chip, flash size and MAC |
| `espx boards` | the board catalog, and `boards name` to give a board a name |
| `espx board <id>` | one catalog board's LED, BOOT button and UART pins |
| `espx chips` | the supported chips and their Rust targets |
| `espx deps` | the esp-hal crate versions in `Cargo.lock` |
| `espx memory size` | what the firmware puts in flash and RAM, by section, crate and symbol |
| `espx memory firmware` | whether the board runs this project's current build, read from its flash |
| `espx memory partitions` | the board's partition table, read from its flash |
| `espx memory dump <addr> <len>` | bytes of the board's flash as hex, or into a file with `-o` |
| `espx memory peek <static\|addr>` | a static or an address of the running board, read over its USB-JTAG; `--watch` follows it |
| `espx memory pins` | every GPIO of the running board: level, direction, function and pad; `--watch` follows them |
| `espx context` | what an agent needs to write firmware for this project |
| `espx mcp` | the MCP server, and `mcp install --client <name>` to add it to a client |
| `espx agent` | what agents may do to this project's boards, changed with `agent set` and `agent allow` |
| `espx log` | every tool call an agent made |
| `espx doctor` | check the toolchain, offline |
| `espx env` | the shell lines that put the tools on your `PATH` |
| `espx update` | update espx to the latest signed release (the app's copy updates with the app) |
| `espx uninstall` | remove what `setup` installed |

Every command takes `--help`. Builds are always `--release`, because a debug
esp-hal binary is slow and often too big to flash.

## Scripts and CI

Nothing prompts unless you pass `-i`. A missing choice is an error that names
the flag to pass.

```sh
espx run --until 'ready' --timeout 2m          # exit 0 on the first match
espx run --expect 'wifi up' --expect 'ready' --reject 'PANIC|rst:0x7'
espx monitor --json --record crash.jsonl       # one JSON event per line
espx build -- --features wifi                  # anything after -- goes to cargo
```

`run` and `monitor` exit 0 when the last expected line matches, 1 on a
rejected line or any error, 124 when the timeout runs out and 130 on Ctrl+C.

A serial port opens in one process at a time, so espx processes share boards
through `~/.espx/hub.sock`. Run `espx flash` in a second terminal and the
`espx monitor` in the first shows the new boot.

## Coding agents

```sh
espx mcp install --client claude-code   # prints the `claude mcp add` line
espx mcp install --client cursor        # writes ~/.cursor/mcp.json
```

Codex, VS Code and Claude Desktop work the same way. An agent can build,
flash, reset and read the boot log, but only on the boards the project's
`espx.toml` allows:

```toml
[board]
id = "58:8C:81:53:AD:2C"   # the board this project flashes, by USB serial number

[agent]
boards = ["58:8C:81:53:AD:2C"]
flash = true
erase = false
```

espx refuses anything else with `policy_denied` and logs every call to
`~/.espx/agent.log`. Commands you run yourself are never checked.

Lines of numbers in the log, such as `temp=21.5 hum=40` or `0.5,1.2,3`,
reach the agent as series with their minimum, maximum and last value. The
desktop app plots the same lines next to the output.

## Supported chips

espx supports every chip esp-generate can scaffold. The ESP32-C2, C3, C5,
C6, C61 and H2 are RISC-V and build on stable Rust. The ESP32, S2 and S3 are
Xtensa and need Espressif's Rust fork, about 1 GB, which `espx setup --chip`
installs through espup.

The ESP32-C3, C5, C6, C61, H2 and S3 have a built-in USB-JTAG on the chip's
own USB port. On those, espx can read a running board's memory and pins
through probe-rs, which `espx setup --probe` installs. The ESP32, S2 and C2
have none.

## Development

```sh
scripts/check   # fmt, clippy -D warnings and every test
```

To build the app as a release ships it, an `espx.app` with the CLI inside,
its zip and its dmg (Apple silicon only):

```sh
cargo build --release --locked -p espx-cli
scripts/bundle-desktop --cli target/release/espx --out dist
```

The app updates itself from espx.dev once a day and puts its CLI in
`~/.espx/bin` when you choose Install Command Line Tool in the espx menu.

The tests need no board. Each parser runs against output captured from the
real tools in `tests/fixtures/`. The hardware suite is ignored by default:

```sh
ESPX_E2E_PORT=/dev/cu.usbmodem101 ESPX_E2E_CHIP=esp32c6 \
  cargo test --test e2e -- --ignored --nocapture
```

`crates/espx-core` holds every behavior. `espx-cli`, `espx-mcp` and
`espx-desktop` are thin layers over it. `CLAUDE.md` explains the rest.

## License

Apache-2.0. See [LICENSE](LICENSE).
