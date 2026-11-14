# espx

Rust on ESP32 with zero setup. One binary installs the esp-rs tools,
scaffolds a bare-metal esp-hal project, then builds, flashes and monitors
your board.

espx is one product on three surfaces: the `espx` command in your terminal,
the espx desktop app, and espx.dev in the browser. They share one core. This
repository holds that core, the terminal tool and the start of the desktop
app; espx.dev comes later. espx started as
[esparc](https://github.com/arc1hq/esparc) 1.3.0.

The desktop app (`cargo run -p espx-desktop`) does, in light or dark mode:

- projects: create one from esp-generate's template on Cmd-N, bound to an
  attached board if you like, or open one; open projects come back at the
  next launch
- Run builds, flashes and shows the board's output and problems, with Build,
  Flash and Clean beside it on their own
- each project's crates, a link to the esp-hal examples of its exact release
  and the agent context
  to copy
- the toolchain, installed in one click, Xtensa's too
- attached boards with their pins, espflash's board info, reset, erase, an
  inline rename and a live serial monitor you can type into
- Record on a running project or a live monitor saves the session as a
  recording, from now or from the board's last boot, or Run and record, or
  record every run; a recording in progress shows in the sidebar and the
  status bar until you stop it, and old recordings are deleted past the age
  or space you choose (named ones are kept); the Recordings page groups them
  by day with what happened in each (boots and why, panics, exceptions), and
  renames or deletes them; a recording opens whole, with a timeline to jump
  to a panic or a boot, and plays back with its timing at 1× to 10×, with
  pause
- AI agent clients connected or disconnected in one click, what each
  project's agents may do, and their calls as they happen, with one-click
  Allow for a denied one
- a prompt when a flash needs you to press BOOT or replug the board
- a settings window on Cmd-, saved to `~/.espx/desktop.toml`
- themes: Stone, Fern, Graphite (high contrast), Heather and Tide, each in a
  light and a dark version; Settings > Appearance picks one for light mode
  and one for dark mode, and Select theme… (Cmd-Shift-T) previews them as
  you move through the list; a TOML file in `~/.espx/themes` adds your own,
  for example:

  ```toml
  name = "Harbour"

  [light]
  background = "#f4f2ee"
  text_accent = "#2f6fd0"

  [dark]
  background = "#11161c"
  ```

  Every colour is optional and falls back to Stone's; a mistake shows in the
  settings window.

espx never reimplements the toolchain. It downloads `espflash`,
`cargo-espflash` and `esp-generate` into a directory it owns, and drives
them, `cargo` and `rustup` underneath. Every command is one of theirs with
the flags filled in.

## Install

espx has no published release yet. Install from source:

```sh
cargo install --path crates/espx-cli
```

Apple silicon macOS, and Linux on arm64 or x86_64. You need
[rustup](https://rustup.rs) with a stable toolchain; espx installs
everything else.

## Quick start

```sh
espx setup             # tools into ~/.espx/bin, RISC-V targets into rustup
espx new blinky        # an esp-hal project for the ESP32-C6
cd blinky
espx run               # build, flash and open the serial monitor
```

`espx new --chip esp32c3` (or any chip from `espx chips`) picks a different
target. With one board connected no port is ever needed.

## What gets installed

| Tool | Version | Role | Where |
| --- | --- | --- | --- |
| espflash | 4.5.0 | list ports, board info, flash, erase, monitor | `~/.espx/bin/espflash` |
| cargo-espflash | 4.5.0 | build and flash in one step | `~/.espx/bin/cargo-espflash` |
| esp-generate | 1.3.0 | scaffold a project from the current esp-hal template | `~/.espx/bin/esp-generate` |
| rust-src, RISC-V targets | rustup-managed | `riscv32imc`, `riscv32imac` `-unknown-none-elf` | `~/.rustup` |

Only when an Xtensa chip (esp32, esp32s2, esp32s3) is requested:

| Tool | Version | Role | Where |
| --- | --- | --- | --- |
| espup | 0.17.1 | installs Espressif's Rust fork | `~/.espx/bin/espup` |
| `esp` toolchain | what espup ships | Xtensa-capable rustc, clang and GCC linker, about 1 GB | `~/.rustup/toolchains/esp`, `~/.espup` |
| export file | written by espup | `LIBCLANG_PATH` and `PATH` for the fork | `~/.espx/export-esp.sh` |

The binaries come from a mirror (esparc.arc1.io, shared with esparc until
espx.dev serves its own), pinned to the versions above and verified against a SHA-256 before anything lands on
disk. `ESPX_HOME` overrides `~/.espx`. Nothing is written to `~/.cargo/bin`.
`espx uninstall` takes it all back out.

## Commands

| Command | Runs |
| --- | --- |
| `espx setup [--chip <list>\|all] [--shell]` | fetch the tools, `rustup component add rust-src`, `rustup target add` for the chips' RISC-V triples, `espup install` for Xtensa chips. Idempotent; the default chip set is every RISC-V chip |
| `espx new <name> [--chip esp32c6] [--dir .] [--port P] [--board-id ID] [-o <opt>]... [-i]` | `esp-generate --headless -o log`, plus `espflash_ports.toml` when `--port` is given, `espx.toml` binding the project to a board when `--board-id` is, a README and an `AGENTS.md` for coding agents. `-o` passes esp-generate options through (`wifi`, `embassy`, `alloc`, `defmt`, `probe-rs`, ...); `-o defmt` replaces `log`. `-i` opens esp-generate's terminal UI instead |
| `espx build [--dir .] [--json] [-- <cargo args>]` | `cargo build --release --message-format=json…`: cargo's own output as usual, then the image and RAM size; fails when the image does not fit the app partition |
| `espx flash [--dir .] [--port P] [--baud B] [--monitor] [-i] [--json] [-- <args>]` | `cargo espflash flash --release`, with a progress bar per flash region (bootloader, partition table, app) on a terminal and a `flashing` event per step with `--json`; a bootloader that does not answer is tried once more at 115200 baud, and when only a person can help (BOOT and RESET, or a replug) espx says so. `-i` lets espflash ask which board when several are connected |
| `espx run [--dir .] [--port P] [--until RE] [--expect RE]... [--reject RE]... [--timeout D] [--json] [-- <args>]` | in a terminal, `cargo espflash flash --release --monitor`; with `--until`, `--expect`, `--reject`, `--timeout`, `--json` or piped, espx builds, attaches to the board, flashes, follows it through the reset and reads the port itself |
| `espx monitor [--dir .] [--port P] [--baud B] [--until RE] [--expect RE]... [--reject RE]... [--timeout D] [--json] [--record PATH] [--input] [-- <args>]` | in a terminal, `espflash monitor` with `--elf` and `--log-format defmt` as the project calls for. With `--until`, `--expect`, `--reject`, `--timeout`, `--json`, `--record` or `--input`, or piped, espx reads the port itself: resets the board, reports why it booted, decodes defmt frames against the release binary, resolves esp-backtrace panics and CPU exceptions, records, follows the board when it re-enumerates, and with `--input` sends each stdin line to the board. Works outside a project |
| `espx replay <PATH> [--fast] [--until RE] [--expect RE]... [--reject RE]... [--timeout D] [--json]` | play a recording back with its original timing (`--fast` to skip the waits); the same events, exit codes and flags as `monitor` |
| `espx erase [--port P]` | `espflash erase-flash` |
| `espx clean [--dir .]` | `cargo clean` |
| `espx devices [--all] [--probe] [--watch] [--json]` | the serial ports with a dev board on them, naming the USB serial interface (native USB, CP210x/CH34x/FTDI bridge), the USB serial number and any name from `espx boards name`; `--probe` adds `espflash board-info` per port, which resets each board; `--watch` keeps running and prints `attached`/`detached` as boards come and go; a port whose driver will likely corrupt flashing (a WCH bridge on macOS's built-in driver) gets a warning on stderr and a `warning` in `--json` |
| `espx boards [--json]` | the board catalog: id, chip and name of each supported dev board |
| `espx boards name <id-or-port> <name>` | name a physical board in `~/.espx/boards.toml` |
| `espx board <id> [--json]` | one catalog board: its LED, BOOT button and UART pins, USB ids and documentation link |
| `espx deps [--dir .] [--json]` | the esp-hal crate family versions resolved in the project's `Cargo.lock` |
| `espx context [--dir .] [--board B] [--json]` | what an agent needs to write firmware here: chip, board pins, bound board, esp-hal version and features, the link to the esp-hal examples of that exact release on GitHub, attached boards. The same text `espx new` writes to `AGENTS.md` |
| `espx mcp` | the Model Context Protocol server for AI agents, on stdio (see [AI agents over MCP](#ai-agents-over-mcp)) |
| `espx mcp install --client claude-code\|claude-desktop\|cursor\|codex\|vscode [--print]` | add espx to an MCP client: prints the `claude mcp add` / `codex mcp add` command, or writes the client's config file |
| `espx agent [--dir .] [--json]` | what AI agents may do to boards in the project: the `[agent]` policy in `espx.toml`, boards resolved to ids |
| `espx agent set [--boards B,..\|--no-boards\|--bound-board] [--flash on\|off] [--erase on\|off]` | change that policy in place, keeping the rest of `espx.toml` and its comments; `--bound-board` goes back to the project's `[board] id` |
| `espx agent allow flash\|erase\|reset [--board B]` | the smallest change that lets agents do that to the board (default: the project's board, else the one attached), what the desktop app's Allow does |
| `espx log [--json] [--tail N]` | the agent audit log, `~/.espx/agent.log`: every tool call an agent made, with its board, outcome and duration |
| `espx info [--port P] [--json]` | `espflash board-info` |
| `espx chips [--json]` | the chip table: id, name, architecture, Rust target, stable or preview |
| `espx doctor [--json]` | offline check of rustup, cargo, the tools, the RISC-V targets of the `stable` toolchain (whatever the current directory pins) and the optional Xtensa rows |
| `espx env` | the `export` lines that put the tools (and, for Xtensa, the fork) on your PATH: `eval "$(espx env)"` |
| `espx update [--check] [--force]` | update espx itself. Tools are updated by re-running `espx setup` |
| `espx uninstall [--home] [--xtensa] [--targets] [--shell] [--self] [--all] [-i]` | remove what `setup` installed: `~/.espx`, the `esp` toolchain (`espup uninstall`), the RISC-V targets, the shell line, the binary. Flags say what; `-i` asks per item |

Every command takes `--help`. Builds are always `--release`: a debug esp-hal
binary is slow and often too big to flash.

## Scripts and agents

No command ever waits for input unless you pass `-i`. Without it espx runs
headless: every choice comes from a flag, a missing choice is an error that
names the flag, and espflash is told `--non-interactive` so it never opens its
board picker. `-i` is the opt-in for a human at a terminal: `espx new -i`
opens esp-generate's UI, `espx flash -i` lets espflash ask which board,
`espx uninstall -i` confirms each item. `-i` without a terminal is an error.
The one thing detected rather than requested is the serial monitor: `run`,
`monitor` and `flash --monitor` keep espflash's key handling (`Ctrl+R` resets,
`Ctrl+C` exits) when stdin is a terminal, and read the port themselves when
piped, so `espx run | grep` works.

Uninstall is `espx uninstall --all`, or `rm -rf ~/.espx` if you only want
the tools gone.

## Scripts and agents

Every choice is a flag and nothing prompts, so espx runs unattended. Three
things make the loop closable without a human watching the monitor:

```sh
espx run --until 'ready|panicked' --timeout 2m   # flash, then wait for a line
espx run --expect 'wifi up' --expect 'ready' --reject 'PANIC|rst:0x7' --timeout 1m
espx monitor --json --timeout 10s                # one JSON event per line
espx build -- --features wifi                    # anything after -- goes to cargo
```

`--until` is a regex tested against each monitor line; the first match exits
`0`. `--expect` (repeatable) is an ordered script: each regex must match a
line after the one the previous regex matched, every match is an `expected`
event with its index, and the last one exits `0` like `--until` (which is a
one-pattern `--expect`, appended after any `--expect`s). `--reject`
(repeatable) fails at once on any line it matches, with a `rejected` event
and exit `1`. `--timeout` takes `30s`, `2m` or `1h` and exits `124` when it
runs out (the coreutils convention), with the output up to that point still
printed. All of them work on `run`, `monitor` and `replay`. With any of those
flags, with `--json`, `--record` or `--input`, or without a terminal, espx
reads the serial port itself instead of running `espflash monitor`, through
an in-process board hub. `run` attaches to the board, releases the port for
`cargo espflash flash`, and the clock starts when the flashed board boots,
not when the build does. The events show each step: `flashing` (`percent`,
with the region's `offset` while one is being written),
`flashed` (`bytes`, `ms`), `reconnected` once the board is back, then
`reset` and the boot log. When the board drops off USB (deep sleep, a
replug), the monitor reports `detached` and `reconnected` and keeps going,
following the board by its USB serial number even if the port path changes.

A serial port can be open in only one process at a time, so espx shares
boards between its own processes instead. A running `espx monitor`, `espx
run` or `espx flash --monitor`, and `espx mcp`, serve their board hub on
`~/.espx/hub.sock` (readable and writable by your user only) when nothing
else does, and every other espx command that needs a board goes through
that hub: `espx flash` in a second terminal flashes the board a monitor is
watching, and the monitor shows the new boot; a second `espx monitor` reads
the same stream; `erase`, `info` and `devices --probe` borrow the board for
espflash and give it back. While a board is in use, `devices --probe` and
agents see who holds it (`espx flash`, `espx mcp (claude-code)`). When the
serving process quits, the next command opens the board itself again.

That owned monitor resets the board on open (an `event: reset`), turns bytes
into `line` events, and when the project has a release binary it decodes
defmt frames (`level`, `module` and `location` on the line) and resolves
esp-backtrace panics into a `panic` event with a message and one frame per
address (function, file, line). A CPU exception (a load from an invalid
address, an illegal instruction) is an `exception` event instead, with its
`kind`, the faulting `address` and the faulting instruction as the first
frame. Every ROM banner (`rst:0x15 (USB_UART_HPSYS),boot:…`) becomes a `boot`
event whose `reason` is `power_on`, `software`, `watchdog`, `brownout`,
`panic` (a software reset right after a panic or exception), `deep_sleep`,
`external`, `usb` or `unknown`, with the ROM's `code`. Without the binary the
bytes pass through unchanged and a `warning` event says so once. `--record PATH` writes every
event plus the raw bytes (`event: bytes`, hex) to a newline-delimited JSON
file, which `espx replay PATH` plays back through the same code path with
the original timing, so a recording is a bug report, a test fixture and a
demo in one file.

`--json` puts one JSON document on stdout for `devices`, `info`, `chips` and
`doctor`, and newline-delimited events for `build`, `flash`, `run`,
`monitor` and `replay`: `{"ts":1789180727730,"event":"line","text":"..."}` per
monitor line, then `matched`, `rejected`, `timeout` or `done`. `build` (and
the build step of `flash` and `run`) emits a `diagnostic` per compiler message
(`level`, `code`, `message`, `file`, `line`, `column`, and cargo's `rendered`
text) and a `size` event (`flash` bytes in the image, static `ram`,
`app_partition`) when it succeeds. Without `--json` the rendered diagnostics
print exactly as cargo would. `devices --watch --json` prints
`{"ts":..,"event":"attached","port":{..}}` and `detached` events. `ts` is host milliseconds
since the epoch. Progress and warnings stay on stderr either way, and child
processes never get stdout in `--json` mode, so stdout parses line by line.

Everything after `--` on `build`, `flash`, `run` and `monitor` is appended to
the underlying tool's command line unchanged (`espx flash -- --erase-parts
otadata`). espx validates none of it; cargo or espflash reports mistakes.
The owned monitor runs no espflash, so `monitor -- <args>` together with
`--until`, `--expect`, `--reject`, `--timeout`, `--json`, `--record` or
`--input` is an error. `flash` and `run` build through espx first (so
diagnostics and the partition check apply) only when nothing follows `--`;
with extra arguments `cargo espflash` builds on its own and espflash does
its own size check.

## Boards and the project API

`espx boards` lists board models; `espx board xiao-esp32c6` prints the
chip, LED type and GPIO, BOOT button, UART pins, USB IDs and documentation.
Both accept `--json`. The initial table covers XIAO ESP32C6 and Espressif
DevKits for ESP32, C3, C6, S2 and S3, with separate S3 DevKitC revisions.

```sh
espx new blinky --board xiao-esp32c6
espx board xiao-esp32c6
cd blinky
espx build
espx deps
espx context
```

`new --board` selects the chip and records the board ID in the generated
README. An explicit conflicting `--chip` is an error. Board facts do not
generate pin code. `devices` only includes a `board_id` when a USB pair
identifies one model; native USB `303A:1001` and generic serial bridges never
identify a board model.

`deps [--dir .] [--json]` reads Cargo.lock (including an ancestor workspace
lockfile), reporting every resolved version of esp-hal, esp-radio, esp-rtos,
esp-println, esp-backtrace, esp-alloc, embassy-executor and defmt. JSON also
includes each dependency's source. Build first when no lockfile exists.

espx does not download the esp-hal examples. `context` (and the `AGENTS.md`
`espx new` writes) links to them on GitHub at the exact release in
Cargo.lock, `https://github.com/esp-rs/esp-hal/tree/esp-hal-v<version>/examples`.
The link appears once a build has pinned one crates.io esp-hal version; a
git or path dependency has no release tag to link to.

Board and dependency results are covered by the generated schema.

## Ports and baud rates

espx reads `espflash_ports.toml` in the project directory
(`[connection] serial = "/dev/cu.usbmodem101"`) as one step of its board
choice (below) and passes the chosen port to espflash; `espx new --port`
writes that file for you. `erase` and `info` still leave the choice to
espflash. Flash speed lives in `espflash.toml` (`baudrate = 460800`, plus an
optional `[flash]` table for mode, size and frequency). `ESPFLASH_PORT`,
`ESPFLASH_BAUD` and `MONITOR_BAUD` override the files, and command-line flags
override everything.

## espx.toml and board names

espx has two optional config files of its own. Flags override both, and an
unknown key in either is an error naming the file, line and key.

`espx.toml`, next to the project's `Cargo.toml`:

```toml
[board]
id = "58:8C:81:53:AD:2C"   # the board this project flashes by default: an id, a name or a port
baud = 460800              # flashing speed when --baud is not given

[agent]
boards = ["58:8C:81:53:AD:2C"]   # boards an agent may flash, erase or reset; [] = none
erase = false                    # default false
flash = true                     # default true
```

`espx new blinky --chip esp32c6 --board-id 58:8C:81:53:AD:2C` writes the
`[board]` section. A board's id is its USB serial number, or its port path
when it has none.

`~/.espx/boards.toml` gives boards names:

```sh
espx boards name /dev/cu.usbmodem2101 bench-c6   # or the board's id, or its current name
espx devices                                      # shows bench-c6 next to the port
```

```toml
[names]
"58:8C:81:53:AD:2C" = "bench-c6"
```

espx picks a board in this order: the flag (a port, an id or a name), then
`[board] id` in `espx.toml`, then `espflash_ports.toml`, then the single
connected board. A bound board that is not connected is an error, never a
silent switch to another one. `flash`, `run` and `monitor` pick their board
this way, so `[board] id` is the board they flash and watch, not only the
board an agent may touch; `flash` and `run` also take `[board] baud`.

### Agents

The `[agent]` table is the policy for AI agents driving espx: every flash,
erase and reset an agent asks for is checked against it, and refused with
`policy_denied` otherwise. Without an `[agent]` table an agent may flash (not
erase) the project's `[board] id` and nothing else; with no binding it may
touch no board. Commands you run yourself are never checked.

Every tool call an agent makes is appended to `~/.espx/agent.log`, one JSON
object per line:

```json
{"ts":1762862645123,"client":"claude-code","tool":"flash","args":{"dir":"/work/blinky"},"board":"58:8C:81:53:AD:2C","project":"/work/blinky","outcome":"ok","ms":8400}
```

`outcome` is `ok`, `denied` or `failed`, the last two with the error as
`detail` (`{"code":..,"message":..}`, the same code the tool result carried,
for example `build_failed`). A denied call also names the refused action (`"denied":"erase"`),
and a flash that needs a person carries `needs_human`. `espx log` prints it, `--tail N` the last N entries, `--json` as one
JSON document.

## AI agents over MCP

`espx mcp` lets a coding agent build, flash and debug firmware on the board
on your desk with nothing but espx: it serves the Model Context Protocol on
stdio. Add it to your client once:

```sh
espx mcp install --client claude-code   # prints: claude mcp add espx -- /path/to/espx mcp
espx mcp install --client cursor        # writes ~/.cursor/mcp.json
espx mcp install --client vscode        # writes .vscode/mcp.json in this directory
```

`claude-desktop` and `codex` work the same way; `--print` shows the config
instead of writing it. The desktop app's AI agents page does the same for
your whole account: it finds which of these clients are installed and
whether espx is in each, and Connect or Disconnect runs `claude mcp add
--scope user` / `codex mcp add` (or `remove`) or edits the client's own config file,
touching nothing but espx's entry.

| Tools | |
| --- | --- |
| `doctor` `setup` `chips` `board_catalog` `devices` `board_info` | the toolchain, the chip and board tables, attached boards by id |
| `project_new` `project_info` `deps` `context` | create and describe a project; `context` links to the esp-hal examples of the exact release in Cargo.lock |
| `build` `flash` `erase` `reset` `run` | compiler errors as diagnostics with file and line, the image size against the app partition; `run` is build, flash and watch the boot log with `expect` and `reject` patterns |
| `monitor_start` `monitor_read` `monitor_write` `monitor_stop` | espx's board hub: since boot, filtered by level, module or regex, repeats collapsed, boot reasons named (a watchdog reset says so), panics and CPU exceptions with the source lines around each frame |
| `job_status` `job_wait` `job_cancel` | long tools return `{job, state: "running"}` after `wait_s` (25 s) and keep going |

Every tool carries `readOnlyHint`/`destructiveHint`, every result a short
summary plus structured data, and cancelling a call stops its build.
Resources: `espx://boards`, `espx://boards/{id}/log`,
`espx://project/context`, `espx://catalog/{board}`.
Prompts: `new-firmware`, `debug-crash`, `port-example`. An agent may only
flash, reset or erase a board the project binds in `espx.toml` (see
[Agents](#agents)), so create projects with `project_new {board_id}` or
`espx new --board-id`, and every flash, reset and erase is leased under the
client's name. When espx cannot get the bootloader to answer, even at 115200
baud, the result says `needs_human` and what to ask for (hold BOOT and tap
RESET, or replug). `monitor_start {replay}` plays a `monitor --record` file
through the same tools, for debugging a crash you captured earlier. When the
desktop app or a terminal already watches the board, `monitor_start` joins
that session (`joined: true`): it resets the board if the project's policy
allows a reset, reads from the moment it joined, and gives the session the
project's release binary when it had none, so panics resolve for everyone
watching.

`espx new` writes `AGENTS.md` into every project: the espx loop, the
board's pins, the esp-hal version and the link to its examples, for
agents that read it before they write code.

## Xtensa chips

The ESP32, ESP32-S2 and ESP32-S3 need Espressif's fork of the Rust compiler,
which rustup cannot install. `espx setup --chip esp32s3` fetches `espup` and
runs it; it installs the fork as the `esp` rustup toolchain and writes
`~/.espx/export-esp.sh`. espx sources that file itself before every cargo
invocation, so `espx build` works as-is. For plain `cargo run --release`, run
`eval "$(espx env)"` in your shell, or `espx setup --shell` to add it to
your rc file. A project whose `rust-toolchain.toml` says `channel = "esp"` is
refused with the fix named when the toolchain is missing.

## Updating

```sh
espx update           # download and install the newest release
espx update --check   # just say whether one exists
```

Once a day, after a command finishes, espx asks `espx.dev` for the
newest espx and the tool mirror for the newest tool versions. Until espx.dev
publishes a release, `espx update` reports that it cannot reach one; build
from source to update. The check runs in a detached background
process and only writes a cache file under `~/.espx`, so no command waits on
it. `espx doctor` reads that cache to flag an outdated tool. Set
`ESPX_NO_UPDATE_CHECK=1` to turn the check off.

Every binary download, espx's own or a tool's, is verified against the SHA-256 in
the manifest before it is installed, and installed with a rename, so an
interrupted update cannot leave a half-written binary.

### The release API

espx reads two hosts. espx's own releases (`/v1/latest`) come from espx.dev
(`ESPX_BASE_URL` overrides it). Pinned tools (`/v1/tools`) come from the
mirror at esparc.arc1.io (`ESPX_TOOLS_URL` overrides it, and falls back to
`ESPX_BASE_URL` so one local server can stand in for both). The server is not
in this repository. Every endpoint answers in JSON, and in flat `key=value`
text at the same path with `.txt` appended. The CLI reads the text form.

| Endpoint | Returns |
| --- | --- |
| `GET /v1/latest` | Newest espx release. Takes `?target=`, `?current=`, `?version=` |
| `GET /v1/tools` | Pinned tool versions. `?target=` inlines file, SHA-256 and URL per tool |
| `GET /v1/manifest.json` | Every release, every artifact, the tools section |
| `GET /v1/download/<version>/<file>` | A espx artifact |
| `GET /v1/download/tools/<tool>/<version>/<file>` | A mirrored tool |

## Supported chips

ESP32, ESP32-S2, ESP32-S3 (Xtensa) and ESP32-C2, ESP32-C3, ESP32-C5,
ESP32-C6, ESP32-C61, ESP32-H2 (RISC-V): exactly the chips esp-generate can
scaffold. `espx chips` marks C5 and C61 as preview. The ESP32-P4 joins when
esp-generate supports it.

## Exit codes

`0` on success, including a `--until` or final `--expect` match. `124` when
`--timeout` runs out.
`130` when a child process was interrupted, usually your `Ctrl+C` reaching
cargo or espflash. `1` for any other failure, with one `error:` line on stderr
that says what to do next.

## Development

```sh
cargo build
cargo test --workspace     # unit tests, no hardware needed
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt
```

The repository is a cargo workspace. `crates/espx-core` holds every
behavior and never prints; `crates/espx-cli` (the `espx` binary) sits on
top of it, as do `crates/espx-mcp` (the MCP server) and
`crates/espx-desktop` (the desktop app, built with
[gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui)). They
share one core and its board hub.
The unit tests run every parser against output captured from the real tools
under `tests/fixtures/`, so the suite works without a board attached.

`schema/espx.json` is the JSON Schema of every type the core returns and
every `--json` document the CLI prints. It is generated from the Rust types:
a unit test rewrites it when the types change and fails until the new file is
committed, so never edit it by hand.

The board hub is tested the same way: a fake backend replays the bytes of a
recording captured on the C6, unplugs and replugs the board and fakes a
flash, so several readers, a flash in the middle, a reconnect and a ring
overflow are all checked by `cargo test` without hardware.

`crates/espx-cli/tests/e2e.rs` needs a board and is `#[ignore]`d. It runs `espx setup` twice
and checks the second run installs nothing, then scaffolds a project and
builds, flashes, monitors `--until 'Hello world!'` as text and as `--json`,
checks a `--timeout` exits 124, erases, re-flashes, runs `espx run --until`
as text and as `--json` (checking `flashing`, `flashed` and `reconnected`
come before the hello) and cleans; scaffolds a `-o defmt` project and checks
its frames decode; and checks `devices` (with the USB serial number),
`devices --probe` and `info` name the chip:

```sh
ESPX_E2E_PORT=/dev/cu.usbmodem101 ESPX_E2E_CHIP=esp32c6 \
  cargo test --test e2e -- --ignored --nocapture
```

The chip defaults to `esp32c6`; the port to the single USB serial device
under `/dev`. It must pass on an ESP32-C6 and an ESP32-S3 before a release.

## License

Apache License 2.0. See [LICENSE](LICENSE).
