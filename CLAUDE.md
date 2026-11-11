# CLAUDE.md

Guidance for working in this repository.

## What this is

`esparc` is a Rust CLI for bare-metal Rust (esp-hal) on ESP32 chips. The
crate, the binary, the GitHub repo (`arc1hq/esparc`) and the site
(esparc.arc1.io) all carry that name. A local checkout may still sit in a
directory called `coresp`; that is not the binary name and never belongs in a
user-facing string.

The core idea: **esparc never reimplements the toolchain**. It installs pinned
`espflash`, `cargo-espflash` and `esp-generate` binaries into `~/.esparc/bin`
(and `espup` for Xtensa chips), and delegates to them, to `cargo` and to
`rustup`. When a feature could be added either by parsing more output or by
passing a flag through, pass it through. The one deliberate exception is the
serial monitor (`core::monitor`): esparc reads the port itself so the byte
stream is data it owns (see "The owned monitor" below). Flashing and code
generation stay upstream.

## Commands

```sh
cargo build
cargo test                                  # unit tests, all hardware-free
cargo clippy --all-targets -- -D warnings   # what CI runs
cargo fmt
cargo run -- <args>                         # e.g. cargo run -- devices

# with a board attached (see tests/e2e.rs):
ESPARC_E2E_PORT=/dev/cu.usbmodem101 ESPARC_E2E_CHIP=esp32c6 \
  cargo test --test e2e -- --ignored --nocapture
```

`cargo install --path crates/esparc` builds the binary from source; the root
is a virtual workspace and `--path .` does not work.

`cargo test` must stay runnable without a board attached. Everything
hardware-facing is unit-tested through its parser against a fixture in
`tests/fixtures/` captured from the real tool. The e2e suite is `#[ignore]`d
for that reason and is the only place that flashes hardware; keep new e2e
tests behind the `BOARD` mutex, they share one serial port.

## Layout

A cargo workspace of two crates. `esparc-core` is the library: it returns
data, never prints, never reads stdin. `esparc` is the binary: clap, the
ops, and every line of output.

```
Cargo.toml             workspace: members, [workspace.package] version, lints
crates/esparc-core/
  Cargo.toml
  src/
    lib.rs         pub mod for each module below, pub use error::Error
    error.rs       the one Error enum (thiserror), ErrorCode, ErrorReport
    event.rs       the Event enum every streaming command and the daemon emit
    doctor.rs      Check and Status, plus checks() that fills them in
    schema.rs      document(): every wire type as one JSON Schema
    chips.rs       Chip table and lookups (id, name, arch, rust_target, stable)
    paths.rs       ESPARC_HOME, bin dir, export file, update cache, socket
    rpc.rs         JSON-RPC envelope, Method, the *Params structs, Session
    env.rs         the process environment every cargo/rustup call gets
    exec.rs        capture / run (with a Sink) / spawn_detached / check_status
    fetch.rs       curl + sha256 + tar + rename, shared by update and tools
    lease.rs       Lease (wire) and Leases, the daemon's port table
    tools.rs       Tool enum, versions, install, esp-generate and espup calls
    rustup.rs      toolchain/target/component lists, add, version parsers
    cargo.rs       Project (open, chip, release binary), build/clean/flash
    espflash.rs    list-ports / board-info parsers, Device, monitor/erase/info calls
    manifest.rs    parse latest.txt and tools.txt (flat key=value), is_newer
    update.rs      self-update check, cache, background check
    monitor.rs     the owned monitor: open (serialport), reset, reader thread, Session, Recorder, replay
    decode.rs      Decoder: bytes -> Events (lines, defmt frames, panic grouping, symbolization)
    defmt.rs       esp-println frame Delimiter, Frames (defmt-decoder Table + Locations)
    backtrace.rs   Symbols (addr2line Loader), the esp-backtrace panic Tracker
crates/esparc/
  Cargo.toml
  src/
    main.rs        module decls, run() dispatch, exit-code mapping
    cli.rs         clap derive (Cli, Command); the only /// in the workspace
    output.rs      all printing (emit() stamps an Event with ts)
    ops/
      mod.rs       resolve_dir
      setup.rs new.rs build.rs flash.rs run.rs monitor.rs replay.rs erase.rs clean.rs
      devices.rs info.rs doctor.rs update.rs env.rs uninstall.rs
    serve/
      mod.rs       esparc serve: stdio and socket transports, one thread per connection
      methods.rs   the JSON-RPC methods, one function each, and the Held lease guard
  tests/
    common/mod.rs  the Rpc test client and Daemon spawner shared by rpc.rs and e2e.rs
    rpc.rs         conformance suite: esparc serve against shell-script tools
    e2e.rs         ignored-by-default hardware suite
tests/
  fixtures/        captured tool output, shared by both crates' unit tests;
                   recording-c6-*.jsonl are `monitor --record` files from the C6,
                   frames-c6.elf is the binary recording-c6-panic.jsonl was made with
schema/
  esparc.json      generated from the core types by cargo test; never edited

web/                   esparc.arc1.io (Cloudflare Worker + static assets)
  wrangler.jsonc       config: assets dir, R2 binding, custom domain
  src/index.ts         the Worker: /v1, markdown negotiation, 404s
  public/              index.html and its .md twin, llms.txt, sitemap.xml
.github/
  workflows/           ci, release (tag-driven), tools (mirror), web (deploy)
  scripts/manifest.mjs builds the release manifest (release and tools modes)
  scripts/mirror.sh    repackages upstream tool binaries as tar.gz
```

Both crates take `version` from `[workspace.package]`, so a release bumps one
line in the root `Cargo.toml`; `update::current_version` reads
`CARGO_PKG_VERSION` from the core crate and matches the binary for that
reason. Core unit tests reach fixtures with
`include_str!("../../../tests/fixtures/…")`; the binary's monitor tests build
the path from `CARGO_MANIFEST_DIR`. `cargo run`, `cargo test` and
`cargo test --test e2e` all work from the root because only one crate has a
binary or an `e2e` target.

### Layering

One direction only:

```
esparc:      main → ops → output
               ↓      ↑
             serve ───┘ (ops::monitor::observe, ops::new::finish only)
                     ↓
esparc-core: (tools, cargo, espflash, rustup, update, chips, lease, rpc, monitor) → (env, fetch, exec)
                              ↓                                              ↓
                       error, paths, manifest                    decode → (defmt, backtrace)
```

The binary depends on the core; the core knows nothing about the binary.

- `ops/*` orchestrate: resolve args, call a domain module, print. They hold
  the user-facing flow and nothing else. Ops never spell a tool flag.
- `serve/*` is a second front end beside `ops`: it calls the same core
  functions with a `Sink` that turns output into notifications, and borrows
  two non-printing helpers from ops (`monitor::observe`, `new::finish`). It
  never calls `output.rs`; its stdout is the wire.
- Domain modules return data and never print.
- `output.rs` is the only module that writes to stdout/stderr, apart from
  `main.rs`'s final `error:` line and the daemon's transport. If you need new
  output, add a function there.
- `exec.rs` is the only module that spawns processes, and `monitor.rs` the
  only one that opens a serial port. Child output goes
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
  error + lease) in `espflash.rs`, the JSON-RPC envelope and every `*Params`
  in `rpc.rs`. All of them are in the core; the binary defines no type that
  crosses the wire.

## Boards and grounding

`boards.rs` owns a static board table, revision-specific pin facts and
conservative USB identification. `Port.board_id` is omitted when unknown;
the existing `Device.board` remains probed silicon information. Shared
native and bridge USB IDs do not identify a model. `new --board` and RPC
`new {board}` select the chip and add the board ID to the README, with no
pin code generation.

`deps.rs` reads repeated Cargo.lock package sections with `cargo::toml_string`
and reports the API crates, preserving duplicate versions and source IDs.
`examples.rs` requires one crates.io esp-hal version and uses
`fetch::source_archive` to cache its exact release tag. The cache is staged
under ESPARC_HOME/cache and renamed only after extraction, with a completion
marker. Concurrent callers use separate staging directories; a completed
tag is never fetched again. Example traversal ignores symlinks and only
selects listed source files. Both legacy CHIPS comments and newer manifest
chip features restrict results. These four data commands are also RPC
methods and their new wire types are part of the generated schema.

## Conventions

**No comments.** Code carries no comments: no `//`, no `///`, no `//!`. The
one exception is `cli.rs`, where `///` on a variant or field is clap's
`--help` text, not a comment. The core crate is a library with no doc
comments either; the allow list above is what makes clippy accept that. Rationale that a reader needs lives in this
file, under Conventions or Gotchas, not next to the code. If a line is unclear
without a comment, rename or restructure it instead.

**Lints.** `[workspace.lints.clippy]` in the root `Cargo.toml` denies `all`
and warns on `pedantic`; both crates inherit it and CI runs with
`-D warnings`, so pedantic findings fail the build. The allow list is
`cast_precision_loss` (the human-readable size formatter), `doc_markdown` (it
would put backticks in `--help` text), and `missing_errors_doc`,
`missing_panics_doc` and `must_use_candidate`, which fire on every public
function of a library crate and would demand the doc comments this codebase
does not write. Add to the list only when a lint is noise across the
codebase, not to silence one site.

**Errors.** One `Error` enum in `error.rs`, all variants carrying a message
that tells the user what to do next (`"Run \`esparc setup\`"`). Add a variant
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

**Headless by default, `-i` to prompt.** esparc is built for scripts and AI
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

**Watching the monitor.** `--until <regex>`, `--timeout <duration>`, `--json`
and `--record <path>` on `monitor` (and the first three on `run`, `--json` on
`flash --monitor`) switch from `espflash monitor` to the owned monitor:
`ops::monitor::observe_board` picks the port, opens `core::monitor::Session`
and hands it to `ops::monitor::observe`, which receives `Event`s, prints or
emits each, tests the regex against `Line.text`, and stops the session on a
match, at the deadline, or when `Watch.cancel` is set (the daemon sets it to
the client's `closed` flag so a disconnect stops a quiet monitor). `run` and
`flash --monitor` become two steps, `cargo espflash flash` then the owned
monitor, so the timeout clock starts at boot. Exit codes: match `0`,
`Error::Timeout` `124`, killed by a signal `130`, the stream ending before a
match `MonitorClosed` (`1`). `Watch` lives in `ops/monitor.rs`; its unit
tests replay `tests/fixtures/recording-c6-hello.jsonl`, so they need no
board. The interactive path (a terminal, none of those flags) still runs
`espflash monitor` because it has key handling (`Ctrl+R`, `Ctrl+C`) that the
owned monitor does not; that is the remaining parity gap before the CLI can
drop espflash for monitoring entirely. Everything after `--` on `monitor` is
for espflash, so combining it with the owned-monitor flags is
`Error::MonitorExtraArgs`.

**The owned monitor.** `core::monitor::open` opens the port with `serialport`
(100 ms read timeout, retried for 2 s unless the device does not exist, then
`BoardUnreachable`), resets the board through DTR/RTS the way espflash's
`reset_after_flash` does (input buffer cleared first, so stale bytes from a
previous boot are dropped), and spawns one reader thread. The thread reads
chunks, records them, runs them through `decode::Decoder`, records and sends
the resulting `Event`s over an `mpsc` channel, and exits when the `stop` flag
is set or the receiver is gone. A read error other than a timeout means the
port went away (native USB re-enumerating); the thread reopens it in a loop
and emits `Event::Reset` when it succeeds. `Session::stop` sets the flag and
joins; `Drop` does the same. The port is opened exclusively, so two monitors
on one port fail fast. `MONITOR_BAUD` is honoured when `--baud` is absent.
`Options.root` is the project directory; file paths under it are made
relative in `location` and in panic frames.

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
with unresolved frames. The captured fixture is `recording-c6-panic.jsonl`
plus `frames-c6.elf`: a `-o defmt -o esp-backtrace` project that logs hello
and panics; `decode::fixture_tests` re-decodes its `bytes` events and expects
the recorded events back, byte for byte.

**Recordings.** A recording is `Stamped` events (`{"ts", ..Event}`) one per
line: `bytes` chunks (`hex`) interleaved with the decoded events, so the file
is byte-exact and readable. `core::monitor::replay` reads it back and sends
the decoded events (never `bytes`) over the same channel with the original
gaps (`fast` skips them; the sleep is sliced so `stop` is prompt). Replay does
not re-decode, so it needs no ELF and a defmt recording plays back decoded
anywhere. `esparc replay` and the daemon's `replay` method use `observe`
unchanged, so `--until`, `--timeout`, `--json` and the exit codes match
`monitor`. The conformance suite streams through `replay` because a fake
espflash cannot stand in for a serial port; its `monitor` and `run` calls use
a port that never exists and expect `board_unreachable`.

**The daemon.** `esparc serve` is JSON-RPC 2.0, one object per line, no
batches. Without a flag it serves stdin/stdout (one client, the process that
spawned it); `--socket [PATH]` listens on `paths::socket()` for many. Sync
only: an accept loop, one reader thread per connection, one writer thread
fed by an `mpsc::Sender<String>`, and one handler thread per request, so a
client can call `devices` while its `monitor` streams. Methods are the
commands with the CLI flags as parameter names (`rpc::Method`, the `*Params`
structs, `deny_unknown_fields`); `dir` and `port` are required where the CLI
defaults them, because the daemon has no cwd of the client's and must know
which port to lease. `setup`, `update` and `uninstall` are not methods: they
change the installation the daemon runs from. Results are the core types
serialized with `serde_json::to_value`; errors are `Response::from_error`,
code `-32000` with the `ErrorReport` as `data`, and the standard codes for a
bad envelope (`rpc::parse_request`, `rpc::params`). Streaming methods send
`Notification::event(id, event)` (`method: "event"`, params `Notice {id, ts,
..Event}`) through `Client::notify` before the response; the `Event`
variants are shared with `--json`. `Client::send` fails with
`Error::Interrupted` once the peer is gone (reader saw EOF, or the writer's
receiver was dropped after a write error), and `ops::monitor::observe` kills
espflash when its sink fails, so a disconnect stops a running monitor.
`main.rs` skips the update announce for `Command::Serve`.

**Leases.** `lease::Leases` is the daemon's only state: a `Mutex<Vec>` of
`{owner: connection id, Lease {port, client name}}`. `port.lease` and
`port.release` are explicit; `flash`, `run`, `monitor`, `info`, `erase` and
each probe in `devices` take one implicitly through `methods::Held`, whose
`Drop` releases it only if the call acquired it (an explicit lease survives
the call). `connection()` calls `release_all(id)` on EOF. Ports are compared
as the strings the client passed; `/dev/cu.X` and `/dev/tty.X` are two
leases. No queues, no timeouts, no priorities: a busy port is
`Error::PortLeased` naming the holder, and `devices` shows every lease in
`Device.lease`. The CLI's `devices --probe --json` prints the same `Device`
rows with `lease: null`.

**`--json`.** Data commands (`devices`, `info`, `chips`, `doctor`) print one
pretty JSON document through `output::print_json`; streaming commands
(`build`, `flash`, `run`, `monitor`, `replay`) print one `event::Stamped` per
line through `output::emit` (`Event` plus `ts`, host milliseconds). `Event` is
also what the daemon sends as notifications and what a recording holds:
variants are named for what happened (`line`, `reset`, `warning`, `panic`,
`bytes`, `matched`, `timeout`, `done`), never for who printed them. `Line`'s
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
`ErrorReport`, `ErrorCode`) derives `Serialize` and `schemars::JsonSchema`
with `rename_all = "snake_case"`, and `Deserialize` too unless it holds a
`&'static` (`Chip`, and `Project` through its chip). There is no IDL and no
hand-written TypeScript. `schema::document` collects them into one
draft 2020-12 document with `$defs`; the test in `schema.rs` writes
`schema/esparc.json` when it differs from the types and then fails, so a type
change shows up as a diff to commit, and the file is never edited by hand.
Adding a wire type means deriving the three traits, adding a
`subschema_for` line in `schema::document`, and committing the regenerated
file. Flattened types (`Status`) are inlined into their parent by schemars
and have no `$defs` entry of their own. Tagging: `Event` uses `tag =
"event"`, `Status` and `Sync` are adjacently tagged (`tag`/`content` =
`status`/`detail`, `sync`/`detail`).

**Trailing `--`.** `build`, `flash`, `run` and `monitor` take
`#[arg(last = true)] extra: Vec<String>`; everything after `--` is appended
after esparc's own flags to the one tool the command wraps (`cargo build`,
`cargo espflash flash`, `espflash monitor`), unvalidated. `run` hands them to
the flash step only.

**defmt.** `Project.defmt` is true when `defmt` is a key in `[dependencies]`
(`cargo::parse_defmt`, through `toml_string`); a `defmt` feature on esp-hal
does not count. `cargo::flash_args` adds `--log-format defmt` next to
`--monitor`, `espflash::monitor_args` adds it always; those two functions are
the only places the flag is spelled. `esparc new -o defmt` drops the default
`-o log`, because esp-generate refuses the two together.

**A project is a directory with `Cargo.toml`.** That is the whole test.
`cargo::Project::open` also reads `channel` from `rust-toolchain.toml`, `target`
from the `[build]` table of `.cargo/config.toml`, and the first `[[bin]] name`
(falling back to `[package] name`) from `Cargo.toml`, all through
`cargo::toml_string`, a section-aware line reader. Don't add a TOML crate for
this. The chip is derived from the target triple, disambiguated among RISC-V
chips by which chip id appears quoted in `Cargo.toml` (the esp-hal feature).
The chip is informational (output, the `--elf` path); cargo is the authority.

**No config file.** Everything `.esparc` used to hold has a home the tool
itself reads: the target in `.cargo/config.toml`, the port in
`espflash_ports.toml`, the flash baud in `espflash.toml`, the monitor baud on
`--baud` or `MONITOR_BAUD` (`--monitor-baud` is only passed when `--baud` was
given, so the variable is honoured; the owned monitor reads the variable
itself). For espflash-run commands `--port` is passed through when given and
espflash otherwise reads its files or auto-picks the single known dev board.
The owned monitor has to pick a port itself when `--port` is absent:
`espflash::pick_port` reads `[connection] serial` from the project's
`espflash_ports.toml`, else takes the single USB port from `list-ports`
(`/dev/tty.X` dropped when `/dev/cu.X` exists), else `Error::PortRequired`
listing the candidates. It follows espflash's rules and adds none. `esparc new
--port` writes `espflash_ports.toml`; esparc never edits files esp-generate
wrote.

**Environment.** `env::get()` builds one environment per process, memoized in
a `OnceLock`: ours, or the result of sourcing `~/.esparc/export-esp.sh` in a
throwaway bash when that file exists (`env -0`, the file passed as `$1`, never
interpolated; `BASH_FUNC_*` skipped), then `RUSTUP_TOOLCHAIN` removed and
`~/.esparc/bin` prepended to `PATH`. cargo and rustup get this environment;
`exec::build_command` does `env_clear().envs(...)`, full replacement, don't
make it a merge. espflash, esp-generate and espup are run by absolute path
with the plain environment: they need nothing from it, and skipping the
capture keeps `esparc devices` from spawning bash.

**Always `--release`.** A debug esp-hal binary is slow and often too big to
flash. `cargo::flash` goes through `cargo espflash flash --release` so esparc
never has to locate the ELF; `monitor` does locate it
(`target/<triple>/release/<name>`) but only to pass `--elf`, and omits the
flag when the file is missing. Never fail over it.

**Xtensa.** `Chip.arch` decides everything. RISC-V chips need `rustup target
add`; esp32, esp32s2 and esp32s3 need the `esp` toolchain that only espup can
install. `setup` runs `espup install --targets <xtensa chips> --export-file
~/.esparc/export-esp.sh` and skips it when the toolchain and the file both
exist. `new` (for an Xtensa chip) and `cargo::run_cargo` (for a project whose
channel is `esp`) fail with `XtensaToolchainMissing` naming `esparc setup
--chip <chip>` when `rustup toolchain list` has no `esp`, because rustup's own
failure does not say how to get it. `doctor` shows espup, the `esp` toolchain
and the export file as optional rows: dim when absent, never red.

**Tools.** `tools::Tool` knows each tool's name, path (`~/.esparc/bin/<name>`)
and installed version (`--version`, second word). `setup` reads
`/v1/tools.txt?target=<triple>`, compares, and replaces only what differs.
Every command that spawns a tool calls `tools::ensure` first so a missing tool
fails with `ToolMissing` before anything runs. `fetch::fetch_binary` is the
one download path for tools and self-update: curl, SHA-256 with `sha2`,
`tar`, copy to `<dest>.new`, chmod, rename. A checksum mismatch is fatal, no
override flag. Never skip that step or make a mismatch non-fatal.

**Updates.** `update.rs` talks to esparc.arc1.io through `curl` (via `exec`),
not an HTTP crate, and reads the `.txt` endpoints, which are flat `key=value`
like the update cache, so there is no JSON parser in the CLI. If you add a
field to the API, add it to both the Worker's response and `manifest.rs`. The
daily check runs as a detached `esparc update --check --quiet` child and only
writes `~/.esparc/update-check`, including a `tool.<name>=<version>` line per
mirrored tool. The notice printed on later runs, and doctor's outdated rows,
come from that file, never from the network. `main.rs` skips the announce for
`Command::Update` (so the child cannot respawn itself) and `Command::Doctor`
(it prints its own).

**Releases and the mirror.** The manifest is the source of truth: version,
file names, sizes and checksums come from `.github/scripts/manifest.mjs`, and
the Worker only reads it back. Upload artifacts before the manifest, never the
other way round; `release.yml` and `tools.yml` both do. Target triples appear
in four places that must agree: `fetch::target_triple`, the release
workflow's matrix, `mirror.sh`'s `TARGETS` and `install.sh`'s
`detect_target`. There is no Intel mac build; all reject it. Tool versions
are pinned only in the manifest (and the `tools.yml` input defaults), so
bumping a tool is a workflow run, not a esparc release.

## Adding things

**A new command:** add the variant to `cli.rs`, a `run()` in `src/ops/`,
wire it in `main.rs`'s `match`, and add printing to `output.rs` if it reports
anything structured. Follow `ops/flash.rs` for the project shape and
`ops/info.rs` for the "ensure tool, call, print" shape.

**A new chip:** the table in `chips.rs`. Mark preview silicon `stable: false`,
set `arch` and the bare-metal `rust_target` triple (`riscv32imc` for C2/C3,
`riscv32imac` for C6/H2 class, `xtensa-<chip>-none-elf` for Xtensa). The
table is exactly what esp-generate supports, so check `esp-generate --help`
first; the P4 is omitted until it appears there. New chips also belong in the
README's supported-chips list.

**A new tool:** add a `Tool` variant, its upstream asset URL in `mirror.sh`
and its repo in `manifest.mjs`'s `UPSTREAM`, then run the `tools` workflow.
Capture its output into `tests/fixtures/` before writing a parser.

**A new esp-generate option:** nothing. `esparc new -o` passes options through.

**A new monitor event:** a variant on `Event` (named for what happened), a
case in `output::print_event`, and the regenerated schema. The recorder and
replay need nothing: they carry any `Event`. If the reader thread should
produce it, it comes out of `decode::Decoder`; nothing else in the thread
knows about content.

**A new recording fixture:** flash the project, run `esparc monitor --record
tests/fixtures/<name>.jsonl --dir <project> --until <re>`, and if a test needs
to re-decode the bytes, copy the exact ELF that was on the board next to it.
The root the paths were relative to is baked into the recording, so the
fixture test passes it as `Options.root`.

**Something `setup` installs:** teach `ops/uninstall.rs` to remove it too, as
an `Item` with a flag, an inventory check and a prompt line.

## Gotchas

- `espflash monitor` takes the serial speed as `--monitor-baud`; `--baud` is
  the bootloader connection speed. `--non-interactive` is required when stdin
  is not a TTY (otherwise "Failed to initialize input reader", exit 1); the
  same flag on `cargo espflash flash` covers `--monitor`. `ops::monitor` and
  `cargo::flash` add it via `IsTerminal`.
- `espflash board-info` and `erase-flash` reset the board. So does `esparc
  devices --probe`; plain `esparc devices` only lists ports.
- `espflash list-ports` prints `<path>  <PID>:<VID>  <manufacturer><product>`
  for a USB port — PID first, VID second, both `{:04X}` — and `<path>  PCI serial
  port` (or `Bluetooth serial port`, `Unknown type of port`) with no hex pair for
  everything else. That pair is what `split_usb` keys on to fill `Port.usb`;
  a line without it keeps its whole description. It prints `No known serial
  ports found.` (exit 0) when nothing is attached, and `--list-all-ports`
  includes non-dev-board ports.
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
  version unless `--skip-update-check` is passed; `esparc new` passes it. It
  also prints its own "Checking installed versions" block.
- esp-generate writes `channel = "stable"`, `components = ["rust-src"]` and
  `targets = [...]` for RISC-V chips, which rustup auto-installs, and
  `channel = "esp"` for Xtensa. `.cargo/config.toml` lists
  `[target.<triple>] runner` before `[build] target`, which is why the reader
  is section-aware.
- cargo sets `RUSTUP_TOOLCHAIN` for every process it spawns, and rustup lets
  that variable override a project's `rust-toolchain.toml`. Anything that runs
  esparc from inside cargo (`cargo run -- build`, the e2e tests) would build an
  Xtensa project with the wrong toolchain; `env::compose` removes it and
  `tests/e2e.rs` removes it too.
- Upstream releases ship espflash and cargo-espflash as `.zip` only, and
  publish no checksums; `mirror.sh` unzips and repackages so the CLI has one
  archive format and one trust root.
- `resolve_dir` falls back to the raw path when `canonicalize` fails, so
  non-existent directories still produce a sensible error message downstream.
- The Worker has no build step: wrangler compiles `src/index.ts` directly.
  Keep it dependency-free and keep `npx tsc --noEmit` clean (CI runs it).
- `wrangler dev` rewrites the request host to the configured route, so
  `url.origin` in local dev is `esparc.arc1.io`, not localhost. Download URLs
  in a locally served response therefore point at production.
- `esparc monitor` on a defmt board without `--dir` pointing at the project
  prints the boot log and then raw frame bytes after a `warning`: without the
  release binary there is nothing to decode with. Pass `--dir`.
- The conformance suite in `tests/rpc.rs` points `ESPARC_HOME` at a temp dir
  whose `bin/` holds shell scripts named `espflash`, `cargo`, `rustup` and
  `esp-generate` that `cat` fixtures and record their arguments. `env::get`
  prepends that `bin/` to `PATH`, so the fake `cargo` and `rustup` win over
  the real ones inside the daemon. Streaming is tested through `replay` of
  the recorded fixtures; board-touching methods use `/dev/cu.esparc-conformance`,
  a port that never exists, never the fixture's `/dev/cu.usbmodem101`, which
  may be a real board on the developer's machine. The e2e suite's
  `rpc_drives_the_board` uses the real home (`Daemon::stdio(None, ..)`).
- A stale `esparc.sock` (daemon killed) is removed and rebound on the next
  `serve --socket`; a live one is `Error::SocketBusy`. The test client in
  `tests/common` must `shutdown()` its socket on drop, or the reader clone
  keeps the daemon from seeing EOF.
- No async, no tokio. Dependencies stay minimal (`clap`, `colored`, `dirs`,
  `regex-lite`, `serde`, `serde_json`, `schemars`, `sha2`, `thiserror`, and
  for the owned monitor `serialport` without default features so Linux needs
  no libudev, `defmt-decoder` and `addr2line`); prefer `std` or a hand-rolled
  parser over a new crate.
- esp-generate 1.3 projects have no esp-backtrace unless `-o esp-backtrace`
  is passed; the default panic handler just logs `PanicInfo` and loops, so
  there is no banner and no addresses and the `Panic` event never fires. With
  `-o defmt -o esp-backtrace` the whole panic block arrives as defmt `error`
  frames, which is why decoded lines go through the tracker too.
- defmt frames from esp-println carry absolute file paths and the crate's
  module path (`frames::__risc_v_rt__main`); registry paths stay absolute in
  `location` and in panic frames, only paths under the project root are made
  relative.
- An esp-backtrace RISC-V backtrace often repeats its last address several
  times and resolves to an assembler label; that is the firmware's output,
  not a decoder bug. Frames keep the repeats and drop the label.

## The site

The site is one page. `web/public/index.html` and `index.md` hold the same
content twice; the Worker serves the markdown when a client sends
`Accept: text/markdown`, and sets `Vary: Accept` so a CDN cannot hand the
wrong variant to the next caller. Adding a page means writing both files and
adding the path to `PAGES` in `src/index.ts`, to `run_worker_first`, to
`sitemap.xml` and to `llms.txt`.

`run_worker_first` in `wrangler.jsonc` lists the paths the Worker sees before
the asset server does. A path missing from that list is served straight from
`public/` with no negotiation and no `Vary`.

Colours live in `:root` of `style.css` as `light-dark()` tokens under
`color-scheme: light dark`; use the tokens, never a literal colour in a rule.
The OG card is light only. The mark is the 270° arc with a spark dot at the gap, drawn inline as a 24-unit
SVG (`M12 4a8 8 0 1 0 8 8` plus a circle at 18.4,5.6). It lives in
`favicon.svg`, `index.html`, the Worker's 404 template and `og.html`; change
all four together.

`public/og.png` is generated from `web/og.html` with headless Chrome; the
command is in a comment at the top of that file. Edit the HTML, re-run it,
and commit both.
