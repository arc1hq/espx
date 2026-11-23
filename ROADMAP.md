# espx roadmap: phases 1 and 2

Goal: an AI agent develops ESP32 firmware the way it develops a web app. It
writes code, builds, reads compiler errors, flashes, watches logs, sees a
crash with its source line, fixes it and repeats, with no human touching the
board. Phase 1 teaches the core about boards, sessions and what the firmware
did. Phase 2 exposes all of it to agents over MCP.

Read `CLAUDE.md` first. Its rules (no comments, the core never prints, one
module per external tool, hardware-free `cargo test --workspace`, the
dependency rule) apply to every workstream.

## Decisions

1. **Config files exist now.** An optional project `espx.toml` (next to the
   project's `Cargo.toml`) and a global `~/.espx/boards.toml`. Flags override
   both. Parsed with the `toml` crate through serde; it is the one new parser
   dependency, added to `[workspace.dependencies]`.
2. **Windows is a port, not a rewrite.** Everything that opens or enumerates
   ports stays behind `monitor.rs`, `board.rs` and `hub/`, every process
   behind `exec.rs`, and the hub's transport behind `hub/socket.rs`, so each
   difference between Windows and Unix lives in one module. Windows adds no
   dependency of espx's own and no `unsafe`.
3. **`espx-daemon` is deleted in phase 1.** Leases move into the hub. Its
   protocol returns when the desktop app needs a local socket.
4. **MCP uses `rmcp` over stdio.** tokio is allowed only inside
   `crates/espx-mcp`; the core stays synchronous and threaded. MCP calls the
   core through `spawn_blocking`.

## Workstreams

Four parallel branches. Each owns its files; touching another stream's file is
allowed only for wiring (a `pub mod`, a match arm, a dependency line) and must
stay small so merges are trivial. Every stream adds tests that run without a
board, regenerates `schema/espx.json` when wire types change, and updates the
`CLAUDE.md`/`README.md` paragraphs for the modules it owns.

### A. `core-hub`: board identity, hotplug, the hub (1.1, 1.2, 1.3, 1.6)

Owns `espflash.rs` (`Usb`, `Port`), new `board.rs`, new `hub/`, `lease.rs`,
`monitor.rs`, `watch.rs::open_board`, the CLI's `monitor`, `run`, `flash`,
`devices` ops, and the deletion of `crates/espx-daemon` (with `rpc.rs`, the
`serve` command and `tests/rpc.rs`; the e2e's RPC test goes too).

- `Usb` gains `serial_number`, `manufacturer`, `product` (all `Option`), read
  from `serialport::available_ports`. `BoardId` is the serial number when
  present, else the port path. On macOS list only `/dev/cu.*`, never the
  `/dev/tty.*` twin.
- `board::watch(interval, sink)` polls ports and emits `Attached`/`Detached`.
  `espx devices --watch` prints them.
- `Hub`, threaded, `Send + Sync`, shared by `Arc`:
  ```rust
  Hub::new() -> Hub
  hub.boards() -> Vec<BoardState>          // id, port, usb, lease holder, open session
  hub.attach(&BoardId, MonitorOptions) -> Result<SessionId, Error>   // idempotent per board
  hub.read(SessionId, Cursor, max: usize, wait: Duration, &Filter) -> Result<Batch, Error>
  hub.write(&BoardId, &[u8]) -> Result<(), Error>
  hub.flash(&BoardId, &Project, FlashOptions, sink) -> Result<(), Error>  // pause, flash, reconnect, resume
  hub.reset(&BoardId) -> Result<(), Error>
  hub.detach(SessionId)
  hub.lease(&BoardId, holder: &str) / hub.release(&BoardId, holder: &str)
  Batch { events: Vec<Sequenced>, next: Cursor, dropped: u64 }
  Sequenced { seq: u64, ts: u64, event: Event }
  Filter { min_level: Option<Level>, module: Option<String>, pattern: Option<Regex>, since_boot: bool }
  ```
  One reader thread per open board writes into a ring buffer (about 50k
  events or 8 MiB, whichever first) behind a `Mutex` + `Condvar`. Readers hold
  cursors, never channels; a reader that falls behind gets `dropped`.
  Exclusive operations take the board's lease; reads do not. After a flash or
  reset the hub waits up to 10 s for the same `BoardId` to reappear (native
  USB re-enumerates), reopens at the same baud and emits `Reconnected`.
  Optional recording to `~/.espx/sessions/<board>/<ts>.jsonl`.
- `espx monitor --input` forwards stdin lines through `hub.write`.
- The CLI's `monitor`, `run`, `flash --monitor` run on an in-process hub.

New `Event` variants owned here: `Attached { port: Port }`,
`Detached { path: String }`, `Reconnected { path: String }`,
`Flashing { percent: u8 }`, `Flashed { bytes: u64, ms: u64 }`.

### B. `core-signals`: boot reasons, exceptions, builds, expect (1.4, 1.5, 1.7)

Owns `decode.rs`, `backtrace.rs`, `cargo.rs` (build path), new `size.rs`,
`watch.rs` except `open_board`, and the CLI's `build` op.

- `Boot { reason: BootReason, code: Option<u32>, raw: String }` parsed from the
  ROM banner (`rst:0x15 (USB_UART_HPSYS),boot:0x6c …`). `BootReason`:
  `PowerOn`, `Software`, `Watchdog`, `Brownout`, `Panic`, `DeepSleep`,
  `External`, `Usb`, `Unknown`. Map the codes per chip family from
  Espressif's ROM reset reasons; unit-test against captured banners.
- `Exception { kind: String, address: Option<u64>, frames: Vec<Frame> }` from
  esp-backtrace exception output, symbolized like `Panic`.
- Builds run `cargo build --message-format=json-diagnostic-rendered-ansi`;
  emit `Diagnostic { level, code, message, file, line, column, rendered }`
  and finish with `Size { flash: u64, ram: u64, app_partition: Option<u64> }`
  computed from the ELF sections (`object` via `addr2line`'s re-export). The
  CLI prints `rendered` so humans see cargo's usual output. A binary larger
  than the app partition fails before flashing with a named error.
- Expect scripts: `Watch` gains ordered `expect: Vec<Regex>` and
  `reject: Vec<Regex>`. `--expect` repeats, `--reject` repeats, `--until`
  stays as a one-pattern expect. New events `Expected { pattern, index }`,
  `Rejected { pattern }`. Reject fails at once with `Error::Rejected`.

Capture real fixtures from the board under `scripts/with-board` (see
Hardware): a watchdog reset, a panic reset, an exception, a power-on banner,
a build with an error and a warning.

### C. `config-safety`: config, board names, binding, policy, audit (decisions 1; 2.2)

Owns new `config.rs`, new `audit.rs`, new CLI ops `boards name`, `log`.

- `espx.toml`:
  ```toml
  [board]
  id = "58:8C:81:53:AD:2C"   # BoardId this project flashes by default
  baud = 460800              # optional

  [agent]
  boards = ["58:8C:81:53:AD:2C"]   # boards an agent may flash or erase; empty = none
  erase = false
  flash = true
  ```
- `~/.espx/boards.toml`: `[names]` mapping `BoardId` to a name.
  `espx boards name <id-or-port> <name>` writes it; `espx devices` shows names.
- `config::resolve_board(project_dir, explicit_port) -> Option<BoardTarget>`
  turns a flag, a name, a project binding or the single attached board into a
  target. Stream A calls it once both land.
- `config::AgentPolicy::check(action, board) -> Result<(), Error>` with
  `Error::PolicyDenied { action, board }`.
- `audit::record(entry)` appends JSON lines to `~/.espx/agent.log`
  (ts, client, tool, args, board, outcome, ms). `espx log [--json] [--tail N]`.
- `espx new --board-id <id>` writes the `[board]` section.

### D. `mcp`: the agent interface (2.1, 2.3)

Owns new `crates/espx-mcp`, the CLI's `mcp` command, `scaffold.rs`'s
`AGENTS.md`, new `context.rs`.

- `espx mcp` serves MCP over stdio via `espx_mcp::run()`. `espx mcp install
  --client claude-code|claude-desktop|cursor|codex|vscode` writes or prints
  the client config.
- Tools, with `readOnlyHint`/`destructiveHint` annotations: `doctor`,
  `setup`, `chips`, `board_catalog`, `devices`, `board_info`, `project_new`,
  `project_info`, `deps`, `examples_list`, `example_read`, `context`,
  `build`, `flash`, `erase`, `reset`, `run`, `monitor_start`,
  `monitor_read`, `monitor_write`, `monitor_stop`, `job_status`, `job_wait`,
  `job_cancel`. Input schemas come from the core's `schemars` types.
- Long tools are jobs: `wait_s` (default 25) returns the result when done,
  else `{ job, state: "running", tail }`. Client cancellation cancels the job.
  Progress notifications for build, flash and setup.
- Results carry a one-paragraph `summary` plus structured data. Logs are
  capped (events and bytes), filterable, collapse repeats (`×120`), and take
  `since: "boot"`. Panics and exceptions include the source lines around
  each project frame (three either side).
- Resources: `espx://boards`, `espx://boards/{id}/log`,
  `espx://project/context`, `espx://catalog/{board}`, `espx://examples/{name}`.
  Prompts: `new-firmware`, `debug-crash`, `port-example`.
- Safety: every flash/erase/reset goes through `AgentPolicy::check` and
  every tool call through `audit::record` (stream C). Leases are held under
  the MCP client's name. A `NeedsHuman { action }` result when only a person
  can help (hold BOOT and tap RESET, replug), after espx has retried at a
  lower baud.
- `espx new` writes `AGENTS.md` describing the espx loop, the board's pins,
  the esp-hal version and where the matching examples are.
  `espx context` (CLI and MCP) prints the same facts plus live board state.
- Build monitor tools on stream A's `Hub` API above. Until it lands, write
  them against that signature behind a small adapter so the switch is one
  file.

## Hardware

One ESP32-C6 (v0.2, 8 MB, native USB, MAC `58:8c:81:53:ad:2c`) at
`/dev/cu.usbmodem2101`. Several workstreams share it, so every command that
touches it runs under the lock:

```sh
scripts/with-board espx run --until 'Hello world!' --timeout 1m
ESPX_E2E_PORT=/dev/cu.usbmodem2101 ESPX_E2E_CHIP=esp32c6 \
  scripts/with-board cargo test --test e2e -- --ignored --nocapture
```

Hold the lock for one command at a time, never across edits. Scratch
projects go under `/tmp/espx-<stream>/`, never in the repository.

## Integration

Each stream works on its own branch, keeps `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace` green, pushes, and opens a PR against `main`.
Merge order: C, B, A, D. Later streams rebase onto `main` after each merge.
The phase is done when the e2e suite passes on the C6 and the demo below
succeeds through `espx mcp` alone.

## Done means

- Replay fixtures drive the hub with several readers, a flash in the middle, a
  reconnect and a ring overflow, with no board.
- On the C6, `espx run` survives the board's reset, reports the boot reason,
  and a build with errors produces `Diagnostic` events.
- **Demo:** an agent with only the espx MCP server takes "make the C6 log the
  chip temperature every second and blink the LED" from an empty folder to a
  working board, then finds and fixes a planted panic and a planted watchdog
  reset from espx's output alone.

## Status (2026-11-11): phases 1 and 2 complete

Merged: #1 config-safety, #4 core-signals, #2 core-hub, #3 mcp. On `main`,
`cargo test --workspace` passes, and so does the e2e suite on the ESP32-C6
(4 tests).

Demo, run with Claude Code using only the espx MCP server plus file editing
(no shell):

- **From an empty folder:** 22 tool calls, 2 min. The agent created
  `thermo` bound to the board, fixed a compile error (`esp_hal::tsens` needs
  esp-hal's `unstable` feature) from the build diagnostics, flashed, and
  confirmed temperature readings and LED toggles on the monitor.
- **Planted bugs:** 17 tool calls, 2 min. The agent found a `TG0_WDT`
  watchdog reset (a busy-wait that grew longer each loop) from the boot
  reason. With that fixed, it found the out-of-bounds panic the watchdog had
  been hiding (`src/bin/main.rs:60:9`). It fixed both with a ring buffer, and
  the board ran for 20 s with no reset.

Known gaps, carried forward:

- No captured power-on or deep-sleep-wake banner; those boot reasons are
  covered by code-table tests only.
- Patterns are `regex-lite`, so there is no look-around. Agents get a clear
  `bad_pattern` error and rephrase.
- After a deep-sleep wake, roughly the first 0.5 s of output is lost: native
  USB re-enumerates too late to catch it.
- A flash can't be cancelled mid-write.
- Xtensa exception parsing has not been tested on hardware.
- The interactive monitor still uses espflash (key handling).
- No CI, by decision.
