# CLAUDE.md

Guidance for working in this repository.

## What this is

`espx` is a toolkit for bare-metal Rust (esp-hal) on ESP32 chips. It is
one product on three surfaces: the `espx` CLI, the espx desktop app, and
espx.dev in the browser, all on one core. This repository (`arc1hq/espx`)
holds the core (`espx-core`) and the CLI; the desktop app and the website
are not built yet. espx was imported from esparc 1.3.0 (`arc1hq/esparc`)
and renamed; `esparc` survives only where it names real external things: the
tool mirror at esparc.arc1.io and paths recorded in test fixtures.

Keep `espx-core` free of anything a CLI-only, desktop-only or web-only
client would not want. It returns data and never prints; the binary owns
presentation.

The core idea: **espx never reimplements the toolchain**. It installs pinned
`espflash`, `cargo-espflash` and `esp-generate` binaries into `~/.espx/bin`
(and `espup` for Xtensa chips), and delegates to them, to `cargo` and to
`rustup`. When a feature could be added either by parsing more output or by
passing a flag through, pass it through. The one deliberate exception is the
serial monitor (`core::monitor`): espx reads the port itself so the byte
stream is data it owns (see "The owned monitor" below). Flashing and code
generation stay upstream.

Current work is planned in `ROADMAP.md`: the decisions, the four
workstreams and the files each owns. Anything that touches the attached board
runs under `scripts/with-board`, which serializes access across worktrees.

## Commands

```sh
cargo build --workspace
cargo test --workspace                                  # every crate, all hardware-free
cargo clippy --workspace --all-targets -- -D warnings   # keep this clean
cargo fmt --all
cargo run -- <args>                                     # the CLI, e.g. cargo run -- devices

# with a board attached (see tests/e2e.rs):
ESPX_E2E_PORT=/dev/cu.usbmodem101 ESPX_E2E_CHIP=esp32c6 \
  cargo test --test e2e -- --ignored --nocapture
```

`cargo install --path crates/espx-cli` builds the `espx` binary from source;
the root is a virtual workspace and `--path .` does not work.

`cargo test` must stay runnable without a board attached. Everything
hardware-facing is unit-tested through its parser against a fixture in
`tests/fixtures/` captured from the real tool. The e2e suite is `#[ignore]`d
for that reason and is the only place that flashes hardware; keep new e2e
tests behind the `BOARD` mutex, they share one serial port.

## Layout

A Rust monorepo: one cargo workspace, every crate under `crates/`, every
dependency version in the root `[workspace.dependencies]`. The core holds
all behavior; each interface is a thin crate on top of it.

```
crates/espx-core      library: every behavior, as data; never prints, never reads stdin
crates/espx-cli       binary `espx`: clap, terminal prompts, every line of output
```

A future UI (also Rust) is another interface crate beside `espx-cli`,
depending on `espx-core` and sharing one `hub::Hub` between its views.
It must never need code from `espx-cli`: if the UI would have to copy
something from `crates/espx-cli`, that thing belongs in the core.

```
Cargo.toml             workspace: members = crates/*, default-members = espx-cli,
                       [workspace.package] version, [workspace.dependencies], lints
crates/espx-core/
  src/
    lib.rs         pub mod for each module below, pub use error::Error
    error.rs       the one Error enum (thiserror), ErrorCode, ErrorReport
    event.rs       the Event enum every streaming command and the hub emit
    doctor.rs      Check and Status, plus checks() that fills them in
    schema.rs      document(): every wire type as one JSON Schema
    chips.rs       Chip table and lookups (id, name, arch, rust_target, stable)
    boards.rs      board table, pin facts, USB identification
    deps.rs        Cargo.lock reader for the esp-hal crate family
    examples.rs    version-matched esp-hal examples from the release tag
    paths.rs       ESPX_HOME, bin dir, export file, update cache, boards.toml, agent.log, sessions/, resolve_dir
    config.rs      espx.toml (ProjectConfig), ~/.espx/boards.toml (Names), resolve_board, AgentPolicy
    audit.rs       the agent audit log: Entry, Outcome, Call, record, read
    env.rs         the process environment every cargo/rustup call gets
    exec.rs        capture / run (with a Sink) / spawn_detached / check_status
    fetch.rs       curl + sha256 + tar + rename, shared by update and tools
    lease.rs       Lease (wire) and Leases, the hub's table of board leases
    tools.rs       Tool enum, versions, install, esp-generate and espup calls
    rustup.rs      toolchain/target/component lists, add, version parsers
    cargo.rs       Project (open, chip, release binary), build (JSON messages -> Diagnostic, Size)/clean/flash
    size.rs        Size: image and static RAM from the ELF sections, the app partition from espflash.toml
    espflash.rs    Usb, Port, Device, board-info and flash-output parsers, monitor/erase/info calls
    board.rs       BoardId, port enumeration (serialport), resolve, the hotplug watch
    manifest.rs    parse latest.txt and tools.txt (flat key=value), is_newer
    update.rs      self-update check, cache, background check
    monitor.rs     the serial Link (serialport), DTR/RTS reset, Session, Recorder, replay
    hub/           the board hub: mod.rs (Hub, Backend, System, options, stream),
                   ring.rs (Ring, Cursor, Batch, Sequenced, Filter), reader.rs (the
                   per-board reader thread), tests.rs (fake backend over the fixtures)
    watch.rs       Watch (expect, reject, timeout, cancel), open_board, flash_and_open, observe
    decode.rs      Decoder: bytes -> Events (lines, defmt frames, panic grouping, boots, symbolization)
    defmt.rs       esp-println frame Delimiter, Frames (defmt-decoder Table + Locations)
    backtrace.rs   Symbols (addr2line Loader), the esp-backtrace panic Tracker, exception parsing
    boot.rs        BootReason, Rom family, the `rst:0x..` banner parser and code table
    scaffold.rs    resolve (chip/board/toolchain checks) and create: the `new` flow
    setup.rs       setup::run with typed Progress: tools, rustup targets, Xtensa fork
    uninstall.rs   Item, Inventory, remove with typed Progress
    shell.rs       the `eval "$(espx env)"` rc line: find, add, remove
crates/espx-cli/
  src/
    main.rs        module decls, run() dispatch, exit-code mapping
    cli.rs         clap derive (Cli, Command); the only /// in the workspace
    output.rs      all printing (emit() stamps an Event with ts)
    ops/
      setup.rs new.rs build.rs flash.rs run.rs monitor.rs replay.rs erase.rs clean.rs
      devices.rs info.rs doctor.rs update.rs env.rs uninstall.rs grounding.rs
      boards.rs (`boards name`) log.rs
  tests/
    e2e.rs         ignored-by-default hardware suite
tests/
  fixtures/        captured tool output, shared by every crate's tests;
                   recording-c6-*.jsonl are `monitor --record` files from the C6,
                   frames-c6.elf is the binary recording-c6-panic.jsonl was made with;
                   recording-c6-{swreset,watchdog,panicreset,exception}.jsonl are the
                   boot-reason and exception captures, the last two with their ELFs
                   (panicreset-c6.elf, exception-c6.elf), recorded from /private/tmp/espx-b/sig;
                   cargo-build-c6-{error,ok}.jsonl are trimmed cargo JSON message streams
schema/
  espx.json        generated from the core types by cargo test; never edited
```

Every crate takes `version` from `[workspace.package]`, so a release bumps
one line in the root `Cargo.toml`; `update::current_version` reads
`CARGO_PKG_VERSION` from the core crate and matches the binary for that
reason. Add a dependency to `[workspace.dependencies]` first, then
`{ workspace = true }` in the crate. Core unit tests reach fixtures with
`include_str!("../../../tests/fixtures/…")` or a path built from
`CARGO_MANIFEST_DIR`. The CLI package is `espx-cli`; its binary is `espx`
(`[[bin]]`), which is what `CARGO_BIN_EXE_espx` in the tests names.
`default-members` makes `cargo run` and `cargo build` at the root mean the
CLI; `cargo test --workspace` and `cargo clippy --workspace` cover every
crate.

### Layering

One direction only:

```
espx-cli:     main → ops → output
                      ↓
espx-core:    (scaffold, setup, uninstall, watch) → hub → (config, audit, board, tools, cargo, espflash, rustup, update, chips, lease, monitor) → (env, fetch, exec)
                                                          ↓                                                   ↓
                                                 error, paths, manifest, shell, size             decode → (defmt, backtrace, boot)
```

Interfaces depend on the core; the core knows nothing about any interface,
and interfaces never depend on each other.

- `ops/*` translate flags into core calls and core results into terminal
  output. They hold TTY checks, `-i` prompts and wording, nothing else. Ops
  never spell a tool flag and never hold a flow another interface would need.
- Flows with several steps (`setup`, `uninstall`, `new`, watching a monitor)
  live in the core and report through a typed callback (`setup::Progress`,
  `uninstall::Progress`, `Event`) instead of printing. The CLI turns each
  value into a line; a UI renders the same values its own way.
- Domain modules return data and never print.
- `output.rs` is the only module that writes to stdout/stderr, apart from
  `main.rs`'s final `error:` line. If you need new
  output, add a function there.
- `exec.rs` is the only module that spawns processes, `monitor.rs` the only
  one that opens a serial port and `board.rs` the only one that enumerates
  them (decision 2 in ROADMAP: a Windows port stays inside these and `hub/`).
  Child output goes
  where the caller's `Sink` says: `Inherit`, `Stderr` (the `--json` path) or
  `Lines(&mut FnMut(String))`, which pipes stdout and stderr, merges them
  line by line through one channel and calls back on the caller's thread.
- Every external tool has exactly one module that knows its flags: `cargo.rs`
  for cargo and `cargo espflash`, `espflash.rs` for espflash, `rustup.rs` for
  rustup, `tools.rs` for esp-generate and espup.
- Types live next to the module that owns them. `Chip` in `chips.rs`,
  `Project` in `cargo.rs`, `BoardInfo` and `Port` in `espflash.rs`, `Tool` in
  `tools.rs`, `Artifact` in `fetch.rs`, `Check` and `Status` in `doctor.rs`,
  `Event` in `event.rs`, `Lease` in `lease.rs`, `Device` (port + board +
  error + lease) in `espflash.rs`, `BoardId` in `board.rs`, `BoardState`,
  `Batch`, `Sequenced`, `Cursor` and `SessionId` in `hub/`. All of them are in the core; the binary defines no type that
  crosses the wire.

## Boards and grounding

`boards.rs` owns a static board table, revision-specific pin facts and
conservative USB identification. `Port.board_id` is omitted when unknown;
the existing `Device.board` remains probed silicon information. Shared
native and bridge USB IDs do not identify a model. `new --board` selects the chip and add the board ID to the README, with no
pin code generation.

`deps.rs` reads repeated Cargo.lock package sections with `cargo::toml_string`
and reports the API crates, preserving duplicate versions and source IDs.
`examples.rs` requires one crates.io esp-hal version and uses
`fetch::source_archive` to cache its exact release tag. The cache is staged
under ESPX_HOME/cache and renamed only after extraction, with a completion
marker. Concurrent callers use separate staging directories; a completed
tag is never fetched again. Example traversal ignores symlinks and only
selects listed source files. Both legacy CHIPS comments and newer manifest
chip features restrict results. Their wire types are part of the generated
schema.

## Conventions

**No comments.** Code carries no comments: no `//`, no `///`, no `//!`. The
one exception is `cli.rs`, where `///` on a variant or field is clap's
`--help` text, not a comment. The core crate is a library with no doc
comments either; the allow list above is what makes clippy accept that. Rationale that a reader needs lives in this
file, under Conventions or Gotchas, not next to the code. If a line is unclear
without a comment, rename or restructure it instead.

**Lints.** `[workspace.lints.clippy]` in the root `Cargo.toml` denies `all`
and warns on `pedantic`; both crates inherit it and the check runs with
`-D warnings`, so pedantic findings fail it. The allow list is
`cast_precision_loss` (the human-readable size formatter), `doc_markdown` (it
would put backticks in `--help` text), and `missing_errors_doc`,
`missing_panics_doc` and `must_use_candidate`, which fire on every public
function of a library crate and would demand the doc comments this codebase
does not write. Add to the list only when a lint is noise across the
codebase, not to silence one site.

**Errors.** One `Error` enum in `error.rs`, all variants carrying a message
that tells the user what to do next (`"Run \`espx setup\`"`). Add a variant
rather than stringifying into `CommandFailed` when the condition is one a
user can act on. Every variant has a twin in `ErrorCode`, the same name
serialized in snake_case; `Error::code` is the exhaustive match between them
and the compiler is what keeps the two enums in step, so add to both. `Error`
serializes as `ErrorReport`, `{"code": .., "message": ..}`, and that code is
the stable error class agents key on; renaming a variant is therefore a
breaking change to the schema.

**`Error::Interrupted`** is special: it means a child was killed by a signal
(usually the user's `Ctrl+C` reaching cargo or espflash). It is never printed.
`main` maps it to exit code 130. `exec::check_status` produces it whenever
`status.code()` is `None`. Anywhere you swallow an error to keep going (see
`ops/devices.rs` probing each port), re-raise `Interrupted` explicitly.

**Output style.** `step()` for progress (stderr, cyan `=>`), `ok()` for
success (stdout, green), `warn()` for non-fatal problems (stderr, yellow).
Progress and warnings go to stderr so results stay pipeable.

**Headless by default, `-i` to prompt.** espx is built for scripts and AI
agents first: no command reads stdin or lets a child prompt unless the user
passed `-i`. Every choice is a flag; a missing choice is an error naming the
flag (`NothingSelected`, `UnknownChip`), never a question. espflash gets
`--non-interactive` everywhere so its board picker cannot appear, esp-generate
gets `--headless`. `-i` is the opt-in for a human: `new -i` drops
`--headless`, `flash -i` drops `--non-interactive`, `uninstall -i` asks per
item through `output::confirm`, the one function that reads stdin. `-i`
without a terminal is `Error::NotATty`. The exception to "detect nothing" is
the serial monitor: `monitor`, `run` and `flash --monitor` check
`stdin().is_terminal()` because espflash's key handling needs a TTY and
`--non-interactive` is what turns it off; in a terminal that also means
espflash may ask which board when several are attached and no `--port` was
given. Keep new commands on this rule: flags for choices, `-i` for prompts,
TTY detection only for terminal features.

**Watching the monitor.** `monitor`, `run` and `flash --monitor` run on an
in-process `hub::Hub` whenever `--until`, `--expect`, `--reject`,
`--timeout`, `--json`, `--record` or `--input` is given (`--record` and
`--input` are `monitor`'s, `--json` alone on `flash --monitor`), or stdin is
not a terminal. The ops resolve the board with `config::resolve_board`, then
`watch::open_board` (attach with a reset, stream from `Cursor::START`) or
`watch::flash_and_open` (attach without a reset, remember `hub.end`,
`hub.flash`, stream from there) hands a channel `Session` to
`watch::observe`, which passes each `Event` to the caller's sink (the CLI
prints or emits it) and tests each `Line.text`. `Watch.expect` is an ordered
list: only the next pending regex is tried, a match sends `Expected {
pattern, index }` and advances, and the last one stops the session with
`Matched`. `--until` is a one-pattern expect, appended after the
`--expect`s (`main::script`). `Watch.reject` is tried first on every line; a
match sends `Rejected` and fails with `Error::Rejected`. The session also
stops at the deadline, or when `Watch.cancel` is set. `Watch::new(until,
timeout)` stays as the one-pattern constructor; `Watch::script(expect,
reject, timeout)` is the general one. Because the stream starts after
`hub.flash` returns, the timeout clock starts at boot. Exit codes: the last
expectation met `0`, `Error::Timeout` `124`, killed by a signal `130`, a
rejected line `Rejected` (`1`), the stream ending with an expectation
pending `MonitorClosed` (`1`), naming the pending pattern. `Watch` lives in
`core::watch`; its unit tests replay `tests/fixtures/recording-c6-hello.jsonl`,
so they need no board. The interactive path (a terminal, none of those
flags) still runs `espflash monitor` (and `cargo espflash flash --monitor`
for `run`) because it has key handling (`Ctrl+R`, `Ctrl+C`) that the hub
does not; that is the remaining parity gap. Everything after `--` on
`monitor` is for espflash, so combining it with the owned-monitor flags is
`Error::MonitorExtraArgs`. `monitor --input` forwards each stdin line plus
`\n` through `hub.write`; `output::forward_stdin` is the one other function
besides `confirm` that reads stdin, and only behind that flag.

**Board identity.** `board::ports(all)` enumerates with
`serialport::available_ports`; `board::port` turns each entry into a `Port`
whose `Usb` carries `serial_number`, `manufacturer` and `product` (omitted
when absent, so a bare `{vid, pid}` still serializes as before). On macOS
only `/dev/cu.*` is listed, never its `/dev/tty.*` twin; without `all` only
ports whose VID has a `Usb::interface` are. `BoardId::of(port)` is the USB
serial number when present (the MAC, on native-USB chips) and else the
path; `config::board_id` returns it, so names, `[board] id` and leases all
key on it. `board::find` matches a path, the `/dev/cu.` twin of a
`/dev/tty.` path, or a board id. `board::watch(interval, sink)` polls the
ports and emits `Attached { port }` / `Detached { path }` from
`board::changes`; `devices --watch` prints them (`--json`: one event per
line) until Ctrl+C.

**The hub.** `hub::Hub` is `Send + Sync` and shared by `Arc`; its state is
one `Slot` per `BoardId` (last known `Port`, an `Arc<Ring>`, an optional open
reader) plus `lease::Leases`. A slot's ring outlives its sessions, so a flash
before `attach` still leaves `Flashing`/`Flashed` for the reader. `attach`
is idempotent per board (a second call returns the same `SessionId`), opens
the port through the `Backend` at `monitor::baud_or_default(baud)` and starts
one `hub::reader::Reader` thread. That thread owns the `monitor::Link`; it
reads chunks (100 ms timeout), records `bytes`, runs `decode::Decoder`,
records and pushes the events into the ring. Writes, resets, flashes and
reconnects go to it over a command channel (`Write`, `Reset`, `Release`,
`Reacquire`), so nothing else touches the port. A read error means the port
went away: the thread pushes `Detached { path }`, polls `Backend::ports` for
the same `BoardId` (the path may change), reopens at the same baud and pushes
`Reconnected { path }`, forever until detached. `hub.flash` takes the lease,
sends `Release` and runs `Backend::flash` (`cargo espflash flash` with the
port), feeding each line to `espflash::parse_flash_line`: the `App/part.
size` line gives `bytes`, progress bars and `Flashing has completed` give
`percent`. The first of those lines pushes `Flashing { percent: 0 }` and
starts the clock, so neither covers the build. Piped, espflash prints no
progress bar, only the size on stdout and the completion on stderr
(`tests/fixtures/flash-c6.txt`), so in practice percent goes 0 then 100. On
success the hub pushes `Flashing { percent: 100 }` if it has not yet and
`Flashed { bytes, ms }`, then sends `Reacquire` with the
project's fresh ELF: the thread waits up to `RECONNECT` (10 s) for the board,
reopens, clears the input and resets it so the boot log is complete, and
answers once the link has been up for 500 ms; a board that never returns is
`Error::BoardGone` (the thread keeps looking). `hub.reset` does the same
settle-then-answer through `Reset`, or opens, resets and closes when nothing
is attached. `hub.write` needs an attached board (`NotAttached`). `detach`
closes the ring for that session (`read` is then `SessionClosed`) and joins
the thread; dropping the hub detaches everything. `hub::stream` adapts a
session to the channel `monitor::Session` that `watch::observe` and the
recorder tests use, turning `dropped` into a `Warning`. The hub's tests
(`hub/tests.rs`) drive it through a fake `Backend` whose links replay the
`bytes` of `recording-c6-hello.jsonl`, unplug and replug, and fake a flash
that re-enumerates the board.

**The ring.** `hub::Ring` is a `VecDeque` behind a `Mutex` + `Condvar`,
bounded by `LIMITS` (50,000 events or 8 MiB of their JSON, whichever comes
first; the oldest go). Every event gets a `seq` from 0 and a host `ts`.
Readers own their `Cursor` (the next `seq` wanted): `read(session, cursor,
max, wait, filter)` returns up to `max` matching events, `next` to pass
back, and `dropped`, the events evicted before this reader saw them. It
blocks up to `wait` for the first match. `Cursor::START` is the oldest kept,
`Cursor::END` clamps to the end (with `max == 0` it returns the current end
and nothing else). `Filter` applies to `Line`s only: `min_level` drops lines
below it (lines without a level pass), `module` keeps lines whose module
starts with it, `pattern` matches `text`; every other event passes.
`since_boot` starts at the last boot marker, `Event::is_boot` (`Reset`,
`Reconnected`, `Boot`). A `Boot` (the ROM's `rst:` line, a few lines into the
banner) right after a `Reset` or `Reconnected` belongs to that same boot and
does not move the marker, so the `ESP-ROM` lines before it stay in; a `Boot`
on its own (a software or watchdog reset with the port still open) is the
marker.

**Leases.** `lease::Leases` maps a `BoardId` to a holder name. `hub.lease`
fails with `BoardLeased` when another holder has it and is idempotent for
the same holder; `hub.release` refuses another holder's lease. `flash` and
`reset` are exclusive: they take the lease for the call under
`FlashOptions.holder` (or `hub::HOLDER`, `espx`, when none is given, which is
also what `reset` uses) and release it afterwards only if they acquired it.
An explicit lease therefore blocks every other holder's flash and every
anonymous reset. Reads and `write` take no lease. `BoardState.lease` shows
the holder.

**Session recordings.** `MonitorOptions.record` is the recorder's path; the
CLI passes `--record`, an agent interface can use `hub::session_file(&id)`,
`~/.espx/sessions/<board id as a file name>/<ms>.jsonl`.

`decode::Decoder` is the only stage that knows about content. Plain bytes are
split at `\n` (`\r` stripped, lossy UTF-8); a partial line is flushed when the
port goes idle for one read timeout. When the project depends on `defmt` and
has a release binary, `defmt::Delimiter` cuts esp-println's `FF 00 … 00`
frames out of the stream (a frame longer than 4 KiB is treated as text so a
stray `FF 00` cannot stall the monitor) and `defmt::Frames` decodes each with
`defmt-decoder` against the ELF's table into a `Line` carrying `level`,
`module` and `location`; text between frames stays plain. No binary, or an
ELF without defmt data, is a single `Warning` event and raw bytes; the first
frame that fails to decode is a `Warning` naming the ELF and a permanent
switch to raw bytes for that session. Every `Line`, decoded or plain, goes
through `backtrace::Tracker`, which recognises esp-backtrace's output (a
`====…PANIC…` banner, message lines, `Backtrace:`, then `0x` addresses) and
yields the block when a non-address line or an idle tick follows the
addresses; `backtrace::Symbols` (addr2line over the ELF) turns each address
into one `Frame` per inlined function, falling back to the symbol table
(assembler `.L` labels dropped). Without an ELF the `Panic` event still fires
with unresolved frames. esp-backtrace 0.19 has no exception handler of its
own: esp-hal's `ExceptionHandler` panics with `Exception '<kind>'
mepc=0x.., mtval=0x..` (RISC-V) or `Exception occurred on <cpu> '<cause>'`
plus a context dump with `PC=`/`EXCVADDR=` (Xtensa). `backtrace::exception`
recognises that message and the decoder emits `Exception { kind, address,
frames }` in place of `Panic`: `address` is `mtval` for access faults and
misaligned accesses (for other kinds `mtval` is not an address, so it is
`None`) or `EXCVADDR`, and the first frame is the faulting `mepc`/`PC`
followed by the backtrace. Each line is also offered to `boot::parse`: a
`rst:0x<code> (…)` line becomes `Boot { reason, code, raw }` just before the
`Line` itself, like `Panic`, so a watch that stops on the `rst:` line has
already delivered the `Boot`. The codes mean different things on the original ESP32 (`ets
…` ROM banner, `Rom::Classic`) and on every later chip (`ESP-ROM:` banner,
`Rom::Modern`, the default), so the decoder remembers which banner it saw
last; the table in `boot::reason` follows Espressif's `RESET_REASON` enums.
The ROM cannot tell a panic from a software reset, so a `Software` boot after
a `Panic` or `Exception` in the same session is reported as `Panic`, the way
ESP-IDF does with its RTC hint. The DTR/RTS reset `monitor::open` does is
`rst:0x15 (USB_UART_HPSYS)` on native USB, so a session's first boot is
`Usb`. The tracker strips ANSI escapes before reading a line, because
esp-backtrace's `colors` feature (on by default) prints `ESC[31m`/`ESC[0m`
lines around the message. The captured fixture is `recording-c6-panic.jsonl`
plus `frames-c6.elf`: a `-o defmt -o esp-backtrace` project that logs hello
and panics; `decode::fixture_tests` re-decodes its `bytes` events and expects
the recorded events back, byte for byte.

**Recordings.** A recording is `Stamped` events (`{"ts", ..Event}`) one per
line: `bytes` chunks (`hex`) interleaved with the decoded events, so the file
is byte-exact and readable. `core::monitor::replay` reads it back and sends
the decoded events (never `bytes`) over the same channel with the original
gaps (`fast` skips them; the sleep is sliced so `stop` is prompt). Replay does
not re-decode, so it needs no ELF and a defmt recording plays back decoded
anywhere. `espx replay` uses `observe` unchanged, so `--until`, `--timeout`, `--json`
and the exit codes match `monitor`.

**`--json`.** Data commands (`devices`, `info`, `chips`, `doctor`, `log`) print one
pretty JSON document through `output::print_json`; streaming commands
(`build`, `flash`, `run`, `monitor`, `replay`) print one `event::Stamped` per
line through `output::emit` (`Event` plus `ts`, host milliseconds). `Event` is
also what the hub's ring and a recording hold: variants are named for what
happened (`line`, `reset`, `warning`, `panic`, `bytes`, `matched`,
`timeout`, `done`, `attached`, `detached`, `reconnected`, `flashing`,
`flashed`), never for who printed them. `Line`'s
`level`, `module` and `location` are omitted when null, so a plain line is
still `{"event":"line","text":..}`. Human output for these lives in
`output::print_event`: `[INFO ] text (location)` for decoded lines, a red
`panic:` block with one frame per line, `reset` and `warning` on stderr.
`Status` is adjacently tagged and flattened into `Check`, so a row reads
`{"name":..,"status":"ok","detail":..}`. `--json` only changes stdout:
`step` and `warn` keep going to stderr, and every child run in `--json` mode
gets its stdout redirected to stderr (`exec::run_interactive_on_stderr`)
because espflash prints board info with `println!`. The manifest parser stays
`key=value`; there is no JSON reader in the CLI.

**The core types are the schema.** Every type the core returns (`Chip`,
`Arch`, `Usb`, `Port`, `BoardInfo`, `Project`, `Artifact`, `Release`,
`ToolRelease`, `Sync`, `UpdateCheck`, `Check`, `Status`, `Event`,
`ErrorReport`, `ErrorCode`, `ProjectConfig`, `BoardTarget`, `Named`,
`AgentPolicy`, `audit::Entry`) derives `Serialize` and `schemars::JsonSchema`
with `rename_all = "snake_case"`, and `Deserialize` too unless it holds a
`&'static` (`Chip`, and `Project` through its chip). There is no IDL and no
hand-written TypeScript. `schema::document` collects them into one
draft 2020-12 document with `$defs`; the test in `schema.rs` writes
`schema/espx.json` when it differs from the types and then fails, so a type
change shows up as a diff to commit, and the file is never edited by hand.
Adding a wire type means deriving the three traits, adding a
`subschema_for` line in `schema::document`, and committing the regenerated
file. Flattened types (`Status`) are inlined into their parent by schemars
and have no `$defs` entry of their own. Tagging: `Event` uses `tag =
"event"`, `Status` and `Sync` are adjacently tagged (`tag`/`content` =
`status`/`detail`, `sync`/`detail`), and so is `audit::Outcome`
(`outcome`/`detail`, flattened into the entry). Where a Rust name is too
generic for one global `$defs` table, `#[schemars(rename)]` gives the schema
a longer one: `config::Action` is `AgentAction`, `audit::Entry` is
`AuditEntry`.

**Trailing `--`.** `build`, `flash`, `run` and `monitor` take
`#[arg(last = true)] extra: Vec<String>`; everything after `--` is appended
after espx's own flags to the one tool the command wraps (`cargo build`,
`cargo espflash flash`, `espflash monitor`), unvalidated. `run` hands them to
the flash step only.

**defmt.** `Project.defmt` is true when `defmt` is a key in `[dependencies]`
(`cargo::parse_defmt`, through `toml_string`); a `defmt` feature on esp-hal
does not count. `cargo::flash_args` adds `--log-format defmt` next to
`--monitor`, `espflash::monitor_args` adds it always; those two functions are
the only places the flag is spelled. `espx new -o defmt` drops the default
`-o log`, because esp-generate refuses the two together.

**A project is a directory with `Cargo.toml`.** That is the whole test.
`cargo::Project::open` also reads `channel` from `rust-toolchain.toml`, `target`
from the `[build]` table of `.cargo/config.toml`, and the first `[[bin]] name`
(falling back to `[package] name`) from `Cargo.toml`, all through
`cargo::toml_string`, a section-aware line reader. The `toml` crate is for
espx's own files (`config.rs`); files other tools own keep going through
`toml_string`, which reads the one key it needs and ignores the rest. The chip is derived from the target triple, disambiguated among RISC-V
chips by which chip id appears quoted in `Cargo.toml` (the esp-hal feature).
The chip is informational (output, the `--elf` path); cargo is the authority.

**Config files.** espx has two, both optional, both TOML read through
serde and the `toml` crate (`config.rs`), and flags override both:

- `espx.toml` next to a project's `Cargo.toml` (`ProjectConfig`):
  `[board] id` (the board this project flashes by default: a board id, a
  name or a port path) and `[board] baud` (the flashing speed when `--baud`
  is absent; `ops::flash` applies it), and `[agent] boards`, `erase`,
  `flash` (the agent policy below). `espx new --board-id <id>` writes the
  `[board]` section and nothing else.
- `~/.espx/boards.toml` (`Names`): `[names]`, board id to a human name.
  `espx boards name <id-or-port> <name>` writes it (staged as
  `boards.toml.new`, then renamed, so hand-written comments do not survive);
  `espx devices` shows the names. Names are unique, ASCII letters, digits,
  `-`, `_` and `.`, up to 64 characters (`Error::BadBoardName`,
  `Error::NameTaken`).

Every table is `deny_unknown_fields`, so a misspelt key is `Error::Config`
naming the file, the line and the key; a missing file is the defaults. Ids
compare case-insensitively (serial numbers are hex), names exactly.

Everything else still lives where its tool reads it: the target in
`.cargo/config.toml`, the port in `espflash_ports.toml`, espflash's own flash
settings in `espflash.toml`, the monitor baud on `--baud` or `MONITOR_BAUD`
(`--monitor-baud` is only passed when `--baud` was given, so the variable is
honoured; the owned monitor reads the variable itself). `flash`, `run` and
`monitor` pick their board through `config::resolve_board` and pass its
`port` to espflash on the espflash-run paths too; `flash -i` alone falls back
to letting espflash ask when several boards are attached. `flash` and `run`
take `[board] baud` from `espx.toml` when `--baud` is absent. `espx new
--port` writes `espflash_ports.toml`; espx never edits files esp-generate
wrote.

**Board resolution.** `config::resolve_board(project_dir, explicit)` is the
one place that turns "which board?" into a `BoardTarget { id, port, name,
selected_by }`; `flash`, `run` and `monitor` call it, and the hub's
`BoardId(target.id)` is what they attach to and flash. The
contract is two strings: `id` is the board id (the USB serial number when
the port has one, else the port path) and `port` is the path to open now.
`config::board_id(&Port)` is the only function that derives an id from a
port; it returns `board::BoardId::of`, and `config::attached` lists the dev
boards through `board::ports(false)`.
`config::resolve` is the pure half, over `Sources { explicit, project,
pinned, names, attached: &[Attached { id, port }] }`, and the order is: the
explicit value (`--port`: a name in `boards.toml` is `Selection::Name`, an
id or port is `Selection::Flag`), then `[board] id` from `espx.toml`, then
`espflash_ports.toml` (both `Selection::Project`), then the single attached
board (`Selection::Single`). A value matches an attached board by id or by
port. A value that matches nothing is used as-is when it is a path (espflash
may still open it; the hub reports `BoardNotAttached` when it is not
enumerated), and is `Error::BoardNotAttached` otherwise:
espx never falls through from a binding that names a missing board to
whichever board happens to be attached. No board or several is
`Error::PortRequired`, the candidates labelled with their names.

**Agent policy.** `config::AgentPolicy` is what an agent (the MCP server)
may do to a board; humans at the CLI are never checked.
`AgentPolicy::load(project_dir)` reads `[agent]` from `espx.toml`, resolving names in `boards`
to ids. `boards` defaults to the project's `[board] id` (so a project bound
with `new --board-id` can be flashed by its agent), an explicit `boards =
[]` allows no board, and no project and no binding allow none. `flash`
defaults to true, `erase` to false; `reset` (`Action::Reset`) needs only the
board to be listed. `check(action, board_id)` returns
`Error::PolicyDenied { action, board }`, whose message says which keys to
set. Every flash, erase and reset an agent asks for goes through it.

**The audit log.** `audit::record(&Entry)` appends one JSON line to
`~/.espx/agent.log`: `{ts, client, tool, args, board?, outcome, detail?,
ms}`, `outcome` being `ok`, `denied` (a `PolicyDenied`) or `failed`, with the
`ErrorReport` as `detail`. `audit::Call::start(client, tool, args)` stamps
and times a call and `finish(&result)` makes the entry. Each line is one
`write_all` on an `O_APPEND` file, so concurrent writers interleave whole
lines. `audit::read(tail)` skips lines that do not parse (a torn write) and
returns the last `tail` entries. `espx log [--json] [--tail N]` prints them;
`--json` is one pretty document like the other data commands.

**Environment.** `env::get()` builds one environment per process, memoized in
a `OnceLock`: ours, or the result of sourcing `~/.espx/export-esp.sh` in a
throwaway bash when that file exists (`env -0`, the file passed as `$1`, never
interpolated; `BASH_FUNC_*` skipped), then `RUSTUP_TOOLCHAIN` removed and
`~/.espx/bin` prepended to `PATH`. cargo and rustup get this environment;
`exec::build_command` does `env_clear().envs(...)`, full replacement, don't
make it a merge. espflash, esp-generate and espup are run by absolute path
with the plain environment: they need nothing from it, and skipping the
capture keeps `espx devices` from spawning bash.

**Structured builds.** `cargo::build` runs `cargo build --release
--message-format=json-diagnostic-rendered-ansi` (`=json` when the caller says
no colour: `--json`, or stderr not a terminal) through
`exec::run_split`, which pipes stdout to a callback and leaves stderr to the
`Sink`, so cargo's own progress bar and status lines reach the terminal
untouched. `cargo::parse_message` turns each stdout line into a `Diagnostic`
(level as cargo spells it: `error`, `warning`, `note`, `failure-note`, …; the
primary span's file, line and column; `rendered`), an executable path, or a
non-JSON `Line`. The CLI prints `rendered` to stderr, which is exactly what
cargo would have printed. A failed build is `Error::BuildFailed { errors,
code }`. On success `size::read` measures the ELF the artifact message named
(`Project::release_binary` as fallback): `flash` is every `SHF_ALLOC` section
with file contents (what espflash puts in the image, minus its headers and
MMU padding), `ram` every allocated section outside the target's
flash-mapped ranges except `.stack` (esp-hal's linker gives the stack all the
DRAM that is left). `app_partition` follows espflash 4.5's rules: the
`partition_table` in `[idf_format_args]`/`[idf]` of `espflash.toml` (CSV or
`.bin`, `target_app_partition` or `factory` or the first app), else the
default table's factory partition, `[flash] size` (4 MB default) minus
`0x10000`, capped at 16,000 KiB. `Event::Size` is emitted, and an image
larger than the partition fails with `Error::ImageTooLarge` before anything
is flashed. `flash` and `run` build through `ops::build::checked` first when
nothing follows `--`, so diagnostics and the size check apply there too; with
trailing arguments they skip it, because those arguments are for `cargo
espflash`, not `cargo build`, and a build without them could fail or be wasted
(espflash then checks the size itself). The ELF is read with `object` (the
same version addr2line already pulls in; addr2line 0.27 does not re-export
it).

**Always `--release`.** A debug esp-hal binary is slow and often too big to
flash. `cargo::flash` goes through `cargo espflash flash --release` so espx
never has to locate the ELF; `monitor` does locate it
(`target/<triple>/release/<name>`) but only to pass `--elf`, and omits the
flag when the file is missing. Never fail over it.

**Xtensa.** `Chip.arch` decides everything. RISC-V chips need `rustup target
add`; esp32, esp32s2 and esp32s3 need the `esp` toolchain that only espup can
install. `setup` runs `espup install --targets <xtensa chips> --export-file
~/.espx/export-esp.sh` and skips it when the toolchain and the file both
exist. `new` (for an Xtensa chip) and `cargo::run_cargo` (for a project whose
channel is `esp`) fail with `XtensaToolchainMissing` naming `espx setup
--chip <chip>` when `rustup toolchain list` has no `esp`, because rustup's own
failure does not say how to get it. `doctor` shows espup, the `esp` toolchain
and the export file as optional rows: dim when absent, never red.

**Tools.** `tools::Tool` knows each tool's name, path (`~/.espx/bin/<name>`)
and installed version (`--version`, second word). `setup` reads
`/v1/tools.txt?target=<triple>`, compares, and replaces only what differs.
Every command that spawns a tool calls `tools::ensure` first so a missing tool
fails with `ToolMissing` before anything runs. `fetch::fetch_binary` is the
one download path for tools and self-update: curl, SHA-256 with `sha2`,
`tar`, copy to `<dest>.new`, chmod, rename. A checksum mismatch is fatal, no
override flag. Never skip that step or make a mismatch non-fatal.

**Updates.** There are two hosts. `fetch::base_url` (espx.dev,
`ESPX_BASE_URL`) serves espx's own releases at `/v1/latest`;
`fetch::tools_url` (the esparc.arc1.io mirror, `ESPX_TOOLS_URL`, falling back
to `ESPX_BASE_URL`) serves `/v1/tools`. Never point self-update at the
esparc host: its `/v1/latest` is esparc, and `update` would replace the espx
binary with it. espx.dev has no release API yet, so `update` fails until it
does. `update.rs` talks to both through `curl` (via `exec`),
not an HTTP crate, and reads the `.txt` endpoints, which are flat `key=value`
like the update cache, so there is no JSON parser in the CLI. If you add a
field to the API, add it to both the server's response and `manifest.rs`. The
daily check runs as a detached `espx update --check --quiet` child and only
writes `~/.espx/update-check`, including a `tool.<name>=<version>` line per
mirrored tool. The notice printed on later runs, and doctor's outdated rows,
come from that file, never from the network. `main.rs` skips the announce for
`Command::Update` (so the child cannot respawn itself) and `Command::Doctor`
(it prints its own).

**Releases and the mirror.** No release pipeline lives here yet. The tool
mirror and its manifest are built by esparc's `tools` workflow; tool versions
are pinned there, not in this repository. `fetch::target_triple` lists the
three targets the mirror ships (no Intel mac).

## Adding things

**A new command:** put the behavior in `espx-core` first (a function that
returns data, or takes a typed progress callback if it has steps). Then add
the variant to `cli.rs`, a `run()` in `crates/espx-cli/src/ops/` that calls
it, wire it in `main.rs`'s `match`, and add printing to `output.rs` if it
reports anything structured. Follow `ops/flash.rs` for the project shape and
`ops/info.rs` for the "ensure tool, call, print" shape.

**A new chip:** the table in `chips.rs`. Mark preview silicon `stable: false`,
set `arch` and the bare-metal `rust_target` triple (`riscv32imc` for C2/C3,
`riscv32imac` for C6/H2 class, `xtensa-<chip>-none-elf` for Xtensa). The
table is exactly what esp-generate supports, so check `esp-generate --help`
first; the P4 is omitted until it appears there. New chips also belong in the
README's supported-chips list.

**A new tool:** add a `Tool` variant, and get it onto the mirror (today
esparc's `tools` workflow).
Capture its output into `tests/fixtures/` before writing a parser.

**A new esp-generate option:** nothing. `espx new -o` passes options through.

**A new monitor event:** a variant on `Event` (named for what happened), a
case in `output::print_event`, and the regenerated schema. A variant that
carries a struct (`Diagnostic`, `Size`) is a newtype variant; the struct
derives the three traits, gets its own `subschema_for` line, and serializes
flattened next to `event`. The recorder and
replay need nothing: they carry any `Event`. If the reader thread should
produce it, it comes out of `decode::Decoder`; nothing else in the thread
knows about content.

**A new recording fixture:** flash the project, run `espx monitor --record
tests/fixtures/<name>.jsonl --dir <project> --until <re>`, and if a test needs
to re-decode the bytes, copy the exact ELF that was on the board next to it.
The root the paths were relative to is baked into the recording, so the
fixture test passes it as `Options.root`.

**Something `setup` installs:** teach `core::uninstall` to remove it too, as
an `Item` with an inventory check and a `Progress` variant, then give it a
flag in `cli.rs` and a prompt line in `ops/uninstall.rs`.

## Gotchas

- `espflash monitor` takes the serial speed as `--monitor-baud`; `--baud` is
  the bootloader connection speed. `--non-interactive` is required when stdin
  is not a TTY (otherwise "Failed to initialize input reader", exit 1); the
  same flag on `cargo espflash flash` covers `--monitor`. `ops::monitor` and
  `cargo::flash` add it via `IsTerminal`.
- `espflash board-info` and `erase-flash` reset the board. So does `espx
  devices --probe`; plain `espx devices` only lists ports.
- `serialport::available_ports` on macOS lists every device twice, as
  `/dev/cu.X` and `/dev/tty.X`; only the `cu` callout device is usable without
  waiting for carrier, which is why `board::select` drops the `tty` twin.
  Built-in ports (`debug-console`, `Bluetooth-Incoming-Port`) come back as
  `PciPort` and are listed only with `--all`.
- `Usb::interface` maps the VID to the serial interface: `303A` is Espressif's
  own USB (no bridge, no auto-reset quirks), `10C4`/`1A86`/`0403`/`067B` are
  CP210x, CH34x, FTDI and PL2303 bridges. The VID is all that pair can tell you:
  every ESP32 with native USB reports `303A:1001`, so it identifies the
  interface, never the dev board.
- espflash errors are miette-formatted: `Error: espflash::no_serial` then a
  `×` line with the readable message. `espflash::parse_error` prefers the `×`
  line.
- `cargo espflash flash` warns "Monitor options were provided, but --monitor
  isn't set" even when none were. That is espflash's, not ours.
- `esp-generate --output-path DIR NAME` creates `DIR/NAME`, runs `git init`
  through a library (no git binary needed), and checks crates.io for a newer
  version unless `--skip-update-check` is passed; `espx new` passes it. It
  also prints its own "Checking installed versions" block.
- esp-generate writes `channel = "stable"`, `components = ["rust-src"]` and
  `targets = [...]` for RISC-V chips, which rustup auto-installs, and
  `channel = "esp"` for Xtensa. `.cargo/config.toml` lists
  `[target.<triple>] runner` before `[build] target`, which is why the reader
  is section-aware.
- cargo sets `RUSTUP_TOOLCHAIN` for every process it spawns, and rustup lets
  that variable override a project's `rust-toolchain.toml`. Anything that runs
  espx from inside cargo (`cargo run -- build`, the e2e tests) would build an
  Xtensa project with the wrong toolchain; `env::compose` removes it and
  `tests/e2e.rs` removes it too.
- Upstream releases ship espflash and cargo-espflash as `.zip` only, and
  publish no checksums; the mirror unzips and repackages them so the CLI has
  one archive format and one trust root.
- `resolve_dir` falls back to the raw path when `canonicalize` fails, so
  non-existent directories still produce a sensible error message downstream.
- `espx monitor` on a defmt board without `--dir` pointing at the project
  prints the boot log and then raw frame bytes after a `warning`: without the
  release binary there is nothing to decode with. Pass `--dir`.
- On the C6 the native USB port survives a software reset and espflash's
  hard reset after flashing (measured: no `detached`), but vanishes in deep
  sleep and comes back on wake, possibly under another path on other hosts.
  The hub follows the `BoardId`, not the path. After a flash it resets the
  board itself once it has the port again, so the new firmware's boot log is
  complete and a flashed board boots twice. After a spontaneous
  re-enumeration it never resets (that would undo a wake), and the first
  half second or so of output is lost: the chip prints while the host is
  still enumerating it, and esp-println drops USB output nobody drains.
- No async, no tokio. Dependencies stay minimal (`clap`, `colored`, `dirs`,
  `regex-lite`, `serde`, `serde_json`, `schemars`, `sha2`, `thiserror`,
  `toml` for espx's own config files, and
  for the owned monitor `serialport` without default features so Linux needs
  no libudev, `defmt-decoder`, `addr2line` and `object`); prefer `std` or a
  hand-rolled parser over a new crate.
- rustc stops before its late lints when name resolution fails, so a build
  with an unresolved name reports no `unused_variables` warning. The
  `cargo-build-c6-error.jsonl` fixture pairs an early lint (`unused_parens`)
  with a type error (`E0308`) to get both levels in one build.
- esp-generate 1.3 projects have no esp-backtrace unless `-o esp-backtrace`
  is passed; the default panic handler just logs `PanicInfo` and loops, so
  there is no banner and no addresses and the `Panic` event never fires. With
  `-o defmt -o esp-backtrace` the whole panic block arrives as defmt `error`
  frames, which is why decoded lines go through the tracker too.
- defmt frames from esp-println carry absolute file paths and the crate's
  module path (`frames::__risc_v_rt__main`); registry paths stay absolute in
  `location` and in panic frames, only paths under the project root are made
  relative.
- A C6 on native USB in a deep-sleep loop cannot be monitored: the USB
  serial/JTAG port disappears on sleep and comes back after the ROM banner
  and the first logs are gone, so the owned monitor only sees `reset` events.
  It cannot be flashed normally either, only in the ~1.5 s it is awake;
  retry `espx flash` in a loop the moment `/dev/cu.usbmodem*` reappears. The
  `DeepSleep` boot reason is therefore tested by code, not by a recording, and
  so is `PowerOn` (no way to cut the board's power from the host).
- An esp-backtrace RISC-V backtrace often repeats its last address several
  times and resolves to an assembler label; that is the firmware's output,
  not a decoder bug. Frames keep the repeats and drop the label.
