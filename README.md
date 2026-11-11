# esparc

Rust on ESP32 with zero setup. One binary installs the esp-rs tools,
scaffolds a bare-metal esp-hal project, then builds, flashes and monitors
your board.

esparc never reimplements the toolchain. It downloads `espflash`,
`cargo-espflash` and `esp-generate` into a directory it owns, and drives
them, `cargo` and `rustup` underneath. Every command is one of theirs with
the flags filled in.

## Install

```sh
curl -fsSL https://esparc.arc1.io/install.sh | sh
```

The script verifies the SHA-256 against the release manifest and installs to
`/usr/local/bin`, or `~/.local/bin` when that is not writable. Set
`ESPARC_INSTALL_DIR` to choose, `ESPARC_VERSION` to pin. From source instead:
`cargo install --path crates/esparc`.

Apple silicon macOS, and Linux on arm64 or x86_64. You need
[rustup](https://rustup.rs) with a stable toolchain; esparc installs
everything else.

## Quick start

```sh
esparc setup             # tools into ~/.esparc/bin, RISC-V targets into rustup
esparc new blinky        # an esp-hal project for the ESP32-C6
cd blinky
esparc run               # build, flash and open the serial monitor
```

`esparc new --chip esp32c3` (or any chip from `esparc chips`) picks a different
target. With one board connected no port is ever needed.

## What gets installed

| Tool | Version | Role | Where |
| --- | --- | --- | --- |
| espflash | 4.5.0 | list ports, board info, flash, erase, monitor | `~/.esparc/bin/espflash` |
| cargo-espflash | 4.5.0 | build and flash in one step | `~/.esparc/bin/cargo-espflash` |
| esp-generate | 1.3.0 | scaffold a project from the current esp-hal template | `~/.esparc/bin/esp-generate` |
| rust-src, RISC-V targets | rustup-managed | `riscv32imc`, `riscv32imac` `-unknown-none-elf` | `~/.rustup` |

Only when an Xtensa chip (esp32, esp32s2, esp32s3) is requested:

| Tool | Version | Role | Where |
| --- | --- | --- | --- |
| espup | 0.17.1 | installs Espressif's Rust fork | `~/.esparc/bin/espup` |
| `esp` toolchain | what espup ships | Xtensa-capable rustc, clang and GCC linker, about 1 GB | `~/.rustup/toolchains/esp`, `~/.espup` |
| export file | written by espup | `LIBCLANG_PATH` and `PATH` for the fork | `~/.esparc/export-esp.sh` |

The binaries are mirrored through esparc's own release infrastructure, pinned
to the versions above and verified against a SHA-256 before anything lands on
disk. `ESPARC_HOME` overrides `~/.esparc`. Nothing is written to `~/.cargo/bin`.
`esparc uninstall` takes it all back out.

## Commands

| Command | Runs |
| --- | --- |
| `esparc setup [--chip <list>\|all] [--shell]` | fetch the tools, `rustup component add rust-src`, `rustup target add` for the chips' RISC-V triples, `espup install` for Xtensa chips. Idempotent; the default chip set is every RISC-V chip |
| `esparc new <name> [--chip esp32c6] [--dir .] [--port P] [-o <opt>]... [-i]` | `esp-generate --headless -o log`, plus `espflash_ports.toml` when `--port` is given and a README. `-o` passes esp-generate options through (`wifi`, `embassy`, `alloc`, `defmt`, `probe-rs`, ...); `-o defmt` replaces `log`. `-i` opens esp-generate's terminal UI instead |
| `esparc build [--dir .] [--json] [-- <cargo args>]` | `cargo build --release` |
| `esparc flash [--dir .] [--port P] [--baud B] [--monitor] [-i] [--json] [-- <args>]` | `cargo espflash flash --release`; `-i` lets espflash ask which board when several are connected |
| `esparc run [--dir .] [--port P] [--until RE] [--timeout D] [--json] [-- <args>]` | `cargo espflash flash --release --monitor`; with `--until`, `--timeout` or `--json`, flash first and then read the port with esparc's own monitor |
| `esparc monitor [--dir .] [--port P] [--baud B] [--until RE] [--timeout D] [--json] [--record PATH] [-- <args>]` | in a terminal, `espflash monitor` with `--elf` and `--log-format defmt` as the project calls for. With `--until`, `--timeout`, `--json` or `--record`, esparc reads the port itself: resets the board, decodes defmt frames against the release binary, resolves esp-backtrace panics, and records. Works outside a project |
| `esparc replay <PATH> [--fast] [--until RE] [--timeout D] [--json]` | play a recording back with its original timing (`--fast` to skip the waits); the same events, exit codes and flags as `monitor` |
| `esparc erase [--port P]` | `espflash erase-flash` |
| `esparc clean [--dir .]` | `cargo clean` |
| `esparc devices [--all] [--probe] [--json]` | `espflash list-ports`, naming the USB serial interface (native USB, CP210x/CH34x/FTDI bridge); `--probe` adds `board-info` per port, which resets each board |
| `esparc info [--port P] [--json]` | `espflash board-info` |
| `esparc chips [--json]` | the chip table: id, name, architecture, Rust target, stable or preview |
| `esparc doctor [--json]` | offline check of rustup, cargo, the tools, the RISC-V targets and the optional Xtensa rows |
| `esparc env` | the `export` lines that put the tools (and, for Xtensa, the fork) on your PATH: `eval "$(esparc env)"` |
| `esparc serve [--socket [PATH]]` | JSON-RPC 2.0, one message per line, on stdio or on a Unix socket (`~/.esparc/esparc.sock`). Every command above is a method; board methods take an exclusive lease on the port |
| `esparc update [--check] [--force]` | update esparc itself. Tools are updated by re-running `esparc setup` |
| `esparc uninstall [--home] [--xtensa] [--targets] [--shell] [--self] [--all] [-i]` | remove what `setup` installed: `~/.esparc`, the `esp` toolchain (`espup uninstall`), the RISC-V targets, the shell line, the binary. Flags say what; `-i` asks per item |

Every command takes `--help`. Builds are always `--release`: a debug esp-hal
binary is slow and often too big to flash.

## Scripts and agents

No command ever waits for input unless you pass `-i`. Without it esparc runs
headless: every choice comes from a flag, a missing choice is an error that
names the flag, and espflash is told `--non-interactive` so it never opens its
board picker. `-i` is the opt-in for a human at a terminal: `esparc new -i`
opens esp-generate's UI, `esparc flash -i` lets espflash ask which board,
`esparc uninstall -i` confirms each item. `-i` without a terminal is an error.
The one thing detected rather than requested is the serial monitor: `run`,
`monitor` and `flash --monitor` keep espflash's key handling (`Ctrl+R` resets,
`Ctrl+C` exits) when stdin is a terminal, and turn it off when piped, so
`esparc run | grep` works.

Uninstall is `esparc uninstall --all`, or `rm -rf ~/.esparc` if you only want
the tools gone.

## Scripts and agents

Every choice is a flag and nothing prompts, so esparc runs unattended. Three
things make the loop closable without a human watching the monitor:

```sh
esparc run --until 'ready|panicked' --timeout 2m   # flash, then wait for a line
esparc monitor --json --timeout 10s                # one JSON event per line
esparc build -- --features wifi                    # anything after -- goes to cargo
```

`--until` is a regex tested against each monitor line; the first match exits
`0`. `--timeout` takes `30s`, `2m` or `1h` and exits `124` when it runs out
(the coreutils convention), with the output up to that point still printed.
Both work on `run`, `monitor` and `replay`. With either flag, or with
`--json` or `--record`, esparc reads the serial port itself instead of running
`espflash monitor`: `run` flashes first and then opens the port, so the clock
starts when the board boots, not when the build does.

That owned monitor resets the board on open (an `event: reset`), turns bytes
into `line` events, and when the project has a release binary it decodes
defmt frames (`level`, `module` and `location` on the line) and resolves
esp-backtrace panics into a `panic` event with a message and one frame per
address (function, file, line). Without the binary the bytes pass through
unchanged and a `warning` event says so once. `--record PATH` writes every
event plus the raw bytes (`event: bytes`, hex) to a newline-delimited JSON
file, which `esparc replay PATH` plays back through the same code path with
the original timing, so a recording is a bug report, a test fixture and a
demo in one file.

`--json` puts one JSON document on stdout for `devices`, `info`, `chips` and
`doctor`, and newline-delimited events for `build`, `flash`, `run`,
`monitor` and `replay`: `{"ts":1789180727730,"event":"line","text":"..."}` per
monitor line, then `matched`, `timeout` or `done`. `ts` is host milliseconds
since the epoch. Progress and warnings stay on stderr either way, and child
processes never get stdout in `--json` mode, so stdout parses line by line.

Everything after `--` on `build`, `flash`, `run` and `monitor` is appended to
the underlying tool's command line unchanged (`esparc flash -- --erase-parts
otadata`). esparc validates none of it; cargo or espflash reports mistakes.
The owned monitor runs no espflash, so `monitor -- <args>` together with
`--until`, `--timeout`, `--json` or `--record` is an error.

## Daemon

`esparc serve` speaks JSON-RPC 2.0, one message per line. On stdio it serves
the process that launched it, the way an editor or agent runtime starts a
language server. With `--socket` it listens on `~/.esparc/esparc.sock` (or the
path you give) for any number of clients on the machine, and that is where
port leases matter: several agents sharing one board stop fighting over it.

```sh
esparc serve --socket &
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"hello","params":{"client":"agent-a"}}' \
  '{"jsonrpc":"2.0","id":2,"method":"run","params":{"dir":"/work/blinky","port":"/dev/cu.usbmodem101","until":"ready","timeout":"2m"}}' \
  | nc -U ~/.esparc/esparc.sock
```

The methods are the commands, with the CLI flags as parameter names: `chips`,
`doctor`, `devices {all, probe}`, `info {port}`, `new {name, chip, dir, port,
options}`, `build {dir, extra}`, `flash {dir, port, baud, monitor, extra}`,
`run {dir, port, until, timeout, extra}`, `monitor {dir, port, baud, until,
timeout, record}`, `replay {path, fast, until, timeout}`, `erase {port}`,
`clean {dir}`, `env`, plus `hello {client}` to name the connection and
`port.lease {port}` / `port.release {port}`. The daemon's `monitor` is always
the owned one.
`dir` and `port` are required where the CLI would default to `.` or let
espflash pick, because the daemon has no working directory of yours and must
know which port to lease. `setup`, `update` and `uninstall` stay CLI-only:
they change the installation the daemon runs from.

Results are the same documents `--json` prints, described in
`schema/esparc.json`: `Project` from `new`, `build`, `flash` and `clean`,
`BoardInfo` from `info`, a `Device` list (port, board, error, lease) from
`devices`, and the closing `Event` (`matched` or `done`) from `run`,
`monitor` and `replay`. While `build`, `flash`, `run`, `monitor`, `replay`,
`new` and `erase` work they send notifications,
`{"jsonrpc":"2.0","method":"event","params":{"id":<request
id>,"ts":<ms>,"event":"line","text":"..."}}`, one per output line (plus
`reset`, `warning` and `panic` from the monitor), ending in `matched`,
`timeout` or `done`. Errors come back as JSON-RPC
errors with code `-32000` and the CLI's `{"code","message"}` report in `data`;
malformed requests get the standard `-32700`, `-32600`, `-32601` and `-32602`.

`flash`, `run`, `monitor`, `info` and `erase` take a lease on their port for
the duration of the call and release it after, unless the client already held
one from `port.lease`, which lasts until `port.release` or the connection
closes. A second client asking for a leased port gets `port_leased` naming the
holder, and `devices` shows every lease. Closing the connection releases the
client's leases and kills any monitor it had running. There are no queues and
no timeouts. The CLI does not go through the daemon; both work side by side.

## Boards and the project API

`esparc boards` lists board models; `esparc board xiao-esp32c6` prints the
chip, LED type and GPIO, BOOT button, UART pins, USB IDs and documentation.
Both accept `--json`. The initial table covers XIAO ESP32C6 and Espressif
DevKits for ESP32, C3, C6, S2 and S3, with separate S3 DevKitC revisions.

```sh
esparc new blinky --board xiao-esp32c6
esparc board xiao-esp32c6
cd blinky
esparc build
esparc deps
esparc examples
esparc examples hello_world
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

`examples [name] [--dir .]` downloads the exact `esp-hal-v<version>` tag
into `~/.esparc/cache` (or `$ESPARC_HOME/cache`). A completed tag is reused
without a network request. Without a name it prints repository-relative
source paths; with a path or an unambiguous example name it prints source.
Chip restrictions in upstream comments and manifest features filter both
listing and selection. Git/path dependencies and multiple esp-hal versions
are errors because a release tag cannot reliably represent them.

The daemon exposes `boards`, `board {id}`, `deps {dir}` and
`examples {dir, name?}`; `new` also accepts `board`. Examples return the
same text as the CLI in a JSON string. Board and dependency results are
covered by the generated schema.

## Ports and baud rates

esparc keeps no config file. espflash reads `espflash_ports.toml` from the
project directory or a parent (`[connection] serial = "/dev/cu.usbmodem101"`)
and picks the single connected dev board when there is no file; `esparc new
--port` writes that file for you. Flash speed lives in `espflash.toml`
(`baudrate = 460800`, plus an optional `[flash]` table for mode, size and
frequency). `ESPFLASH_PORT`, `ESPFLASH_BAUD` and `MONITOR_BAUD` override the
files, and command-line flags override everything.

## Xtensa chips

The ESP32, ESP32-S2 and ESP32-S3 need Espressif's fork of the Rust compiler,
which rustup cannot install. `esparc setup --chip esp32s3` fetches `espup` and
runs it; it installs the fork as the `esp` rustup toolchain and writes
`~/.esparc/export-esp.sh`. esparc sources that file itself before every cargo
invocation, so `esparc build` works as-is. For plain `cargo run --release`, run
`eval "$(esparc env)"` in your shell, or `esparc setup --shell` to add it to
your rc file. A project whose `rust-toolchain.toml` says `channel = "esp"` is
refused with the fix named when the toolchain is missing.

## Updating

```sh
esparc update           # download and install the newest release
esparc update --check   # just say whether one exists
```

Once a day, after a command finishes, esparc asks `esparc.arc1.io` for the
newest esparc and tool versions. The check runs in a detached background
process and only writes a cache file under `~/.esparc`, so no command waits on
it. `esparc doctor` reads that cache to flag an outdated tool. Set
`ESPARC_NO_UPDATE_CHECK=1` to turn the check off.

Every binary download, esparc's own or a tool's, is verified against the SHA-256 in
the manifest before it is installed, and installed with a rename, so an
interrupted update cannot leave a half-written binary.

### The release API

Releases and mirrored tools live in R2 behind a Cloudflare Worker (`web/`).
Every endpoint answers in JSON, and in flat `key=value` text at the same path
with `.txt` appended. The CLI and the install script read the text form.

| Endpoint | Returns |
| --- | --- |
| `GET /v1/latest` | Newest esparc release. Takes `?target=`, `?current=`, `?version=` |
| `GET /v1/tools` | Pinned tool versions. `?target=` inlines file, SHA-256 and URL per tool |
| `GET /v1/manifest.json` | Every release, every artifact, the tools section |
| `GET /v1/download/<version>/<file>` | A esparc artifact |
| `GET /v1/download/tools/<tool>/<version>/<file>` | A mirrored tool |

## Supported chips

ESP32, ESP32-S2, ESP32-S3 (Xtensa) and ESP32-C2, ESP32-C3, ESP32-C5,
ESP32-C6, ESP32-C61, ESP32-H2 (RISC-V): exactly the chips esp-generate can
scaffold. `esparc chips` marks C5 and C61 as preview. The ESP32-P4 joins when
esp-generate supports it.

## Exit codes

`0` on success, including a `--until` match. `124` when `--timeout` runs out.
`130` when a child process was interrupted, usually your `Ctrl+C` reaching
cargo or espflash. `1` for any other failure, with one `error:` line on stderr
that says what to do next.

## Development

```sh
cargo build
cargo test          # unit tests, no hardware needed
cargo clippy --all-targets -- -D warnings
cargo fmt

cd web && pnpm install && pnpm dev
```

The repository is a workspace of two crates: `crates/esparc-core`, the
library that returns data and never prints, and `crates/esparc`, the binary.
The unit tests run every parser against output captured from the real tools
under `tests/fixtures/`, so the suite works without a board attached.

`schema/esparc.json` is the JSON Schema of every type the core returns and
every `--json` document the CLI prints. It is generated from the Rust types:
a unit test rewrites it when the types change and fails until the new file is
committed, so never edit it by hand.

`crates/esparc/tests/rpc.rs` drives `esparc serve` over stdio and over a
socket with every tool replaced by a shell script that prints a fixture, so
the JSON-RPC surface, the streamed events and the lease rules are tested on
every `cargo test` without hardware.

`crates/esparc/tests/e2e.rs` needs a board and is `#[ignore]`d. It runs `esparc setup` twice
and checks the second run installs nothing, then scaffolds a project and
builds, flashes, monitors `--until 'Hello world!'` as text and as `--json`,
checks a `--timeout` exits 124, erases, re-flashes, runs `esparc run --until`
and cleans; scaffolds a `-o defmt` project and checks its frames decode;
checks `devices`, `devices --probe` and `info` name the chip; and repeats the
scaffold, run, probe, erase and flash cycle through `esparc serve`:

```sh
ESPARC_E2E_PORT=/dev/cu.usbmodem101 ESPARC_E2E_CHIP=esp32c6 \
  cargo test --test e2e -- --ignored --nocapture
```

The chip defaults to `esp32c6`; the port to the single USB serial device
under `/dev`. It must pass on an ESP32-C6 and an ESP32-S3 before a release.

### Releasing

Bump `version` under `[workspace.package]` in the root `Cargo.toml` (both
crates inherit it), run `cargo build` so `Cargo.lock` follows, commit, then:

```sh
git tag v1.0.0 && git push origin main v1.0.0
```

The release workflow stops if the tag, the root `Cargo.toml` and `Cargo.lock`
disagree. It builds the three targets, uploads them to R2, writes the merged
`manifest.json` last so it never advertises an artifact that is not there
yet, deploys the Worker, and cuts a GitHub release.

To bump a tool, run the `tools` workflow from the Actions tab with the new
versions. It repackages the upstream binaries for the three targets, uploads
them and rewrites the manifest's `tools` section; the next `esparc setup`
anywhere picks them up. No esparc release is needed.

Both workflows need `CLOUDFLARE_API_TOKEN` (Workers Scripts Edit, Workers R2
Storage Edit, Workers Routes Edit on the `arc1.io` zone) and
`CLOUDFLARE_ACCOUNT_ID` as repository secrets.
