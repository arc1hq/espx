# CLAUDE.md

Guidance for working in this repository.

@AGENTS.md

## What this is

`espx` is a toolkit for bare-metal Rust (esp-hal) on ESP32 chips. It is
one product on three surfaces: the `espx` CLI, the espx desktop app, and
espx.dev in the browser, all on one core. This repository (`arc1hq/espx`)
holds the core (`espx-core`), the CLI and the desktop app
(`espx-desktop`, a gpui window that shows the toolchain, attached boards,
opened projects and agent activity, and can install the toolchain); the website is not
built yet. espx was imported from esparc 1.3.0 (`arc1hq/esparc`)
and renamed; `esparc` survives only in paths recorded in test fixtures.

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

The rules below that a machine can check are checked; see "Enforcement" under
Conventions. `scripts/check` must pass before you hand work back.

## Commands

```sh
cargo build --workspace
cargo test --workspace                                  # every crate, all hardware-free
cargo clippy --workspace --all-targets -- -D warnings   # keep this clean
cargo fmt --all
cargo run -- <args>                                     # the CLI, e.g. cargo run -- devices
cargo run -p espx-desktop                               # the desktop app
scripts/check                                           # fmt --check, clippy -D warnings, test, node --test: the gate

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
crates/espx-mcp       library: the MCP server (`espx mcp`) for AI agents, an interface over the core
crates/espx-cli       binary `espx`: clap, terminal prompts, every line of output
crates/espx-desktop   binary `espx-desktop`: the gpui desktop app, an interface over the core;
                      its library is the design system, its `gallery` example shows it
```

The desktop app is an interface crate beside `espx-cli`, depending on
`espx-core` and, once it has features, sharing one `hub::Hub` between its
views. It must never need code from `espx-cli`: if the UI would have to copy
something from `crates/espx-cli`, that thing belongs in the core. gpui is
allowed only in `espx-desktop` (`tidy.rs` checks it, like tokio in
`espx-mcp`).

```
Cargo.toml             workspace: members = crates/*, default-members = espx-cli,
                       [workspace.package] version, [workspace.dependencies], lints
.cargo/config.toml     the main thread's stack and the static C runtime on Windows (see Windows)
.gitattributes         LF in every checkout; tests/fixtures byte for byte
rust-toolchain.toml    the pinned Rust (and so clippy) every agent builds with
clippy.toml            disallowed-methods: which module may spawn, open ports, read stdin
scripts/check          the gate: fmt, clippy, tests, the release-index test; run by the hooks below
scripts/release        publishes a release to espx.dev's bucket (see Releases and the mirror)
scripts/release-index.mjs  the release indexes: version compare, check, add a release, deprecate one, list keys
scripts/release-index.test.mjs  node --test for it, run by scripts/check
scripts/mirror-tools   publishes the tool archives espx setup installs to the same bucket
                       (see Releases and the mirror)
.github/workflows/release.yml  the tag-triggered release build of the CLI targets and the Windows app, artifacts only
CHANGELOG.md           release notes; scripts/release dates `## Unreleased` into a release heading
scripts/bundle-desktop builds espx.app around a given espx CLI, signs it ad hoc, and writes
                       the release zip and dmg (see The app bundle)
scripts/bundle-desktop-windows  builds the Windows app's zip around a given espx.exe, in Git Bash
                       (see Windows)
scripts/make-icon-windows  regenerates crates/espx-desktop/resources/espx.res, the .exe icon, from
                       espx.icns
scripts/make-icon      regenerates crates/espx-desktop/resources/espx.icns from espx.dev's mark
.githooks/pre-push     runs scripts/check (core.hooksPath, set by the SessionStart hook)
.claude/settings.json  agent hooks: format.sh, guard.sh, stop.sh in .claude/hooks/
AGENTS.md              the rules no linter can check, for every coding agent
crates/espx-core/
  src/
    lib.rs         pub mod for each module below, pub use error::Error
    error.rs       the one Error enum (thiserror), ErrorCode, ErrorReport
    event.rs       the Event enum every streaming command and the hub emit
    doctor.rs      Check and Status, plus checks() that fills them in
    schema.rs      document(): every wire type as one JSON Schema
    chips.rs       Chip table and lookups (id, name, arch, rust_target, stable, usb_jtag; find by
                   id, named by name; reads_pause: a probe read stalls the CPU, the S3)
    boards.rs      board table, pin facts, USB identification, the headers (Header: HeaderPin
                   label and PinRole Gpio, Power, Ground or Other, in physical order)
    deps.rs        Cargo.lock reader for the esp-hal crate family
    paths.rs       program (a tool's file name, .exe on Windows), canonical (without Windows'
                   verbatim prefix), within (a path inside a root, with slashes), spelled,
                   ESPX_HOME, bin dir, export file, update cache, boards.toml, agent.log, sessions/,
                   hub.sock, probe_locks (probe/, a lock file per board), cargo_bin and fallback_bins (the bin folders an app launch lacks),
                   resolve_dir
    plot.rs        lines of numbers as data: parse (Sample: a name, a value and a unit, from
                   Arduino's value and label:value lines, name=value pairs and units, after
                   esp-println's level prefix), samples, Plot (a Series of Points per name,
                   capped, the names past the cap left out; Summary: count, min, max, last)
    config.rs      espx.toml (ProjectConfig), ~/.espx/boards.toml (Names), resolve_board, AgentPolicy,
                   set_agent and edit_agent (the [agent] table rewritten in place),
                   AgentConfig::allowing and allow_agent (the change that lets a denied call through),
                   AgentChange and change_agent (`espx agent set`), agent_board (a policy's board)
    audit.rs       the agent audit log: Entry (and its arguments as text), Outcome, Call, record,
                   read, Tail (reads only what was appended since the last poll)
    clients.rs     MCP clients (Claude Code, Codex, Cursor, VS Code, Claude Desktop): Machine
                   (where their files and programs are), State (installed, espx's entry),
                   connect/disconnect as a Change (command or file), apply, the espx binary
    context.rs     Context (project, chip, board, bound board, crates, features, the examples link, attached), gather,
                   examples_url, markdown
    recover.rs     NeedsHuman and HumanAction: when only a person can get the board talking, RETRY_BAUD,
                   flash_with_retry and Flashed (one retry at RETRY_BAUD, then diagnose;
                   board_flash, the flash size espflash reported)
    env.rs         the process environment every cargo/rustup call gets, LIST_SEPARATOR, join, take
                   (a variable whatever its case, on Windows), program_in, apply_powershell (espup's
                   export file on Windows), shell_lines (POSIX, Git Bash or PowerShell)
    exec.rs        capture / run (with a Sink) / spawn_detached / check_status / spawn_guarded
                   (Piped: a long-lived child with its pipes in its own process group, under a
                   watchdog, sh or on Windows PowerShell, that kills it when this process dies;
                   Group kill; finish), exit_code (Interrupted for a signal or Ctrl+C),
                   hide_console_windows, remove_after_exit
    fetch.rs       curl + sha256 + tar + rename, shared by update and tools; install and
                   remove_program (a running .exe is moved aside on Windows); sha256_bytes, hex
    lease.rs       Lease (wire) and Leases, the hub's table of board leases
    tools.rs       Tool enum (ProbeRs on demand), versions, install, esp-generate and espup calls
    rustup.rs      toolchain/target/component lists (targets and components of
                   RISCV_TOOLCHAIN, `stable`), add, version parsers
    cargo.rs       Project (open, chip, release binary), build (JSON messages -> Diagnostic, Size)/clean/flash,
                   flash_logged (piped, with espflash's connection log for progress)
    size.rs        Size: image and static RAM from the ELF sections (flash per memory::flash_windows),
                   the app partition and its PartitionBasis; FlashConfig (flash_config: what
                   espflash.toml says) and its partition (AppPartition: espflash.toml's table or
                   flash size, else the board's flash, else ASSUMED_FLASH), app_partition;
                   Partition (name, kind, subtype, offset, size, encrypted) from a CSV or binary table
    memory.rs      the memory map per chip, transcribed from esp-hal's ld/<chip>/memory.x: Region
                   (name, RegionKind flash, RAM or RTC and its capacity wording, its address
                   windows, its usable size), regions, flash_windows (every chip of a Rust target),
                   region_of, readable (a live read that stays inside one RAM or RTC window),
                   STACK and reserved (the sections neither size nor footprint counts)
    footprint.rs   Footprint: an ELF's use of each Region (RegionUse: used, capacity and its basis,
                   the stack; against, the flash measured against another partition),
                   its sections (SectionUse, the bytes no symbol covers), its symbols (SymbolUse:
                   demangled name, mangled, address, size, section, region, crate, Kind code or
                   data) and crates (CrateUse per region); parse, read (with the ELF's sha256),
                   of_project (a project's release build), crate_of, crate_label (Other),
                   region_named, sections_in (a region's bar), symbols_in, crates_in,
                   data_symbols, find (a static by name), Query and narrow (region, section,
                   crate, top)
    image.rs       the app image on flash: AppImage (header: chip, segments, entry, flash size,
                   hash_appended) and AppDescriptor (project, version, time, date, idf_version,
                   elf_sha256), parse_app, parse_descriptor, app_partition, Identity
                   (CurrentBuild, OtherBuild, Other, NoDescriptor) and identify, BoardFlash
                   (describe) and board_flash (the partition table and the app head read from a
                   board), FlashRead (the chunks read, slice, table, app, flash) and read_board
                   (one read from 0x8000 to the app head), read_table, build_of (a project's
                   name and ELF sha256), parse_number (decimal or 0x hex), hex_lines
    gpio.rs        GpioMap per chip, the C6 and the S3 (the IO_MUX and GPIO register blocks, the
                   spans to read, one on the C6 and two on the S3, the absent GPIOs, the
                   IO_MUX functions and signal names, transcribed from esp-hal's metadata), pins and
                   pin (PinState: level, PinDirection, the driven level, the IO_MUX function, a
                   label such as UART0 TX, the Pad's pull, input enable and drive, the output
                   signal, the input signals routed from the pin, the raw words), friendly
    probe.rs       probe-rs: Span (MemorySpan), the Probe trait, check (the spans a live read may
                   take), chip (one with a USB-JTAG), selector (VID:PID:serial of the native USB
                   port), Session (the `probe-rs dap-server` client: initialize, attach,
                   configurationDone, readMemory, disconnect, each under a deadline), read_frame
                   and base64 (DAP framing, hand-rolled), message and error (a probe-rs failure
                   as ProbeNotFound, ProbeBusy, ProbeUnsupported or ProbeFailed), words (bytes
                   as words); parse_words (a CLI b32 read), parse_bytes (a CLI b8 read)
    peek.rs        live reads over the hub's probe: ValueKind (u8 .. f64, bool, hex: name,
                   width, guess from a size, decode to a Value), Target (a static by name or an
                   address: target, again in a new build, PeekTarget), around (the bytes
                   around a static, inside its window), plan and Plan (widened word spans,
                   merged within MERGE_GAP, the GPIO spans added, inside MAX_READ; value and
                   words slice a read back), chip_of (the flag, the project, the catalog),
                   port_of, gpio_map, Reading (MemoryReading) and read, Pins (PinsReading)
                   and read_pins, changed (the pins whose level, direction or function
                   moved), follow and Tick (a read every so often, paused while another
                   holder has the board)
    espflash.rs    Usb, Port, Device, board-info parser, FlashProgress (the flash output: the image size,
                   Written segments from the connection log, debug records hidden), monitor/erase/info calls,
                   read_flash (into a file), read_flash_bytes (through a temp file), check_range and
                   FLASH_LIMIT, flash_bytes (the flash size espflash reports)
    board.rs       BoardId (is_path: no USB serial number), port enumeration (serialport), resolve,
                   the hotplug watch
    manifest.rs    parse latest.txt and tools.txt (flat key=value), is_newer
    update.rs      Product (cli, desktop), the update check for either (latest.txt), download
                   (sha256, then the minisign signature and its trusted comment), the CLI's
                   self-install, updatable (ManagedByApp, ManagedByCargo), cache, background check
    signature.rs   the release public key (PUBLIC_KEY, KEY_ID), trusted_comment, verify
                   (minisign-verify, streamed, the trusted comment compared exactly)
    bundle.rs      the installed app: the macOS bundle, and on Windows the folder MARKER names:
                   app_of (the .app or folder an executable runs in), running_app,
                   bundled_cli, install (ditto into a staging folder beside the app, codesign
                   verify, swap by rename), relaunch (open the app once this process exits,
                   with RELAUNCH_ENV passed on; relaunch_args), cli_link, link_cli and
                   linked_cli (~/.espx/bin/espx as a link to the app's CLI)
    monitor.rs     the serial Link (serialport), DTR/RTS reset, Session, Recorder (write_at for an
                   event's own time), replay, play and play_at (a recording's events with their
                   original gaps, or divided by a Speed, to a callback)
    recording.rs   the recordings under sessions/: next_path, Saved and saved (newest first,
                   empty files skipped), Details (name, board label, project) in a `<ms>.toml`
                   beside each, rename, delete, Keep and prune (age and size, named and
                   protected ones kept), Summary and Moment (boots with reasons, panics,
                   exceptions, unplugs), summarize, open (the events without bytes, summarized)
    hub/           the board hub: mod.rs (Hub, Backend, System, options, stream, holder,
                   last_boot, record and record_since with Since, recording, probe and
                   probing, probe_locks), probing.rs (the probe Gate: per-board exclusive and
                   probing turns, the DAP Session per board with its idle close, the lock
                   files), ring.rs (Ring, Cursor, Batch, Sequenced, Filter), reader.rs (the
                   per-board reader thread), share.rs (Attachment: a reference-counted
                   attach, detached when the last one drops, with its start cursor),
                   socket.rs (what the server listens on and a client connects to: a Unix
                   socket, or on Windows a loopback port and a token in hub.sock),
                   wire.rs (the socket protocol: Request, Response, Attached, Filtering,
                   VERSION, MAX_WAIT), serve.rs (serve and Server: the hub on a Unix socket,
                   one thread per connection), remote.rs (Remote: the client of a served
                   hub), handle.rs (Handle: a local hub or a remote one, the one entry point
                   for the CLI and MCP), tests.rs (fake backend over the fixtures, and a
                   server and its clients over a temp socket)
    watch.rs       Watch (expect, reject, timeout, cancel), open_board, flash_and_open, observe
    decode.rs      Decoder: bytes -> Events (lines, defmt frames, panic grouping, boots, symbolization)
    defmt.rs       esp-println frame Delimiter, Frames (defmt-decoder Table + Locations)
    backtrace.rs   Symbols (addr2line Loader), the esp-backtrace panic Tracker, exception parsing
    boot.rs        BootReason, Rom family, the `rst:0x..` banner parser and code table
    scaffold.rs    resolve (chip/board/toolchain checks) and create: the `new` flow, README, AGENTS.md
    setup.rs       setup::run with typed Progress: tools, rustup targets, Xtensa fork, probe-rs
    uninstall.rs   Item (Probe among them), Inventory, remove with typed Progress
    shell.rs       the `eval "$(espx env)"` rc line: find, add, remove
  tests/
    tidy.rs        the repository's rules as tests: no comments, tool flags in their
                   modules, workspace inheritance, the dependency list, tokio only in
                   espx-mcp, every file in this layout, every command in the README
crates/espx-mcp/
  src/
    lib.rs         run(): a tokio runtime serving Espx over stdio
    server.rs      Espx: the rmcp ServerHandler (tools, resources, prompts), jobs vs direct calls, audit
    catalog.rs     every tool: name, title, description, annotations, input schema
    params.rs      the tool argument structs (Deserialize + JsonSchema, deny_unknown_fields)
    tools.rs       one blocking function per tool over the core; Shared (the Arc<Hub>, jobs, sessions), Call
    jobs.rs        Job and Jobs: tail, progress, outcome, cancel flag; wait() for wait_s
    reply.rs       Reply: summary + structured data, into CallToolResult
    shape.rs       log shaping: collapse repeats, caps, rendering, source snippets around frames
    replay.rs      Recordings: a hub Backend that serves `monitor --record` files as `replay:` ports
    resources.rs   espx:// resources and the three prompts
crates/espx-desktop/
  build.rs         links resources/espx.res, the icon, into the Windows executable
  src/
    lib.rs         the design system as the package's library: fuzzy, settings, theme, ui;
                   the app binary and the gallery example use it as `espx_desktop`
    main.rs        the gpui Application: settings::init, theme::init, updater::init, app actions (Quit,
                   ToggleTheme, OpenSettings, ShowKeyBindings, ShowRecordingSettings, CheckForUpdates,
                   RestartToUpdate, InstallCommandLineTool), key bindings (Cmd-Q, Cmd-N,
                   Cmd-O, Cmd-B, Cmd-Shift-D, Cmd-Shift-T select theme, Cmd-,, Cmd-R run, Cmd-. stop, Cmd-Shift-B build,
                   Cmd-U flash, Cmd-Shift-K clean, Cmd-Shift-R record, Cmd-Shift-P and Cmd-K, F6 for the toasts; in the `Workspace`
                   context Escape, Cmd-[ and Cmd-Left back, Cmd-] and Cmd-Right forward), menus
                   (espx with Check for Updates…, Install Command Line Tool, Settings… and
                   Key Bindings, File with New Project…, Open
                   Folder… and Open Recording…, View with Toggle Dark Mode and Select
                   Theme…, Project with Run, Stop, Run and Record, Record or Stop
                   Recording, Build, Flash and Clean, Go with
                   Back, Forward and the fixed pages, Memory among them), one window with a
                   transparent titlebar holding the views::Workspace
    creation.rs    Creation: the new-project run (Phase, Step, CreationEvent::Created): the
                   core's scaffold::resolve and create on the background executor with a
                   cancel flag, esp-generate's lines drained into the entity; ProjectRequest,
                   TEMPLATE (the dialog's template switches and the esp-generate options each
                   one passes) and options
    history.rs     History: the workspace's back and forward stacks of pages (at most LIMIT
                   back), visit, back and forward skipping pages that are gone
    fuzzy.rs       rank: the palette's fuzzy matcher (case-insensitive subsequence, scored by
                   word starts, runs and gaps, best alignment by dynamic programming), Match
    settings.rs    Settings (one section struct per category, value enums such as ThemeMode;
                   appearance.light_theme and dark_theme name a theme, DEFAULT_THEME,
                   UiFontSize, SidebarPosition, ProjectsView, OutputClock, ToastDuration,
                   KeepRecordings, RecordingSpace; RecordingSettings::keep, the core's
                   recording::Keep; UpdateSettings), parse (unknown keys and
                   invalid values become Problems, never errors), text (writes the file back,
                   keeping keys it does not know), the SettingsStore global, ActiveSettings
                   (`cx.settings()`), init and update; ~/.espx/desktop.toml
    state.rs       DesktopState: what the app remembers between launches (the recent project
                   folders, newest first, at most RECENT; when the updater last checked),
                   load (a missing or broken file is empty), save (staged, then renamed),
                   change (load, change one field, save, so the store and the updater each
                   keep the other's field); ~/.espx/desktop-state.toml
    settings_ui.rs SettingsWindow: the separate settings window (Cmd-,): search field and
                   category navigation on the left, the page or the search results on the right,
                   problems with desktop.toml and the theme files as banners (the themes are
                   read again on each open); its key bindings, open (for the
                   `views::OpenSettings` action), open_key_bindings (`ShowKeyBindings`) and
                   open_recordings (`ShowRecordingSettings`)
    settings_ui/
      page_data.rs Category, SettingItem (title, description, Control), Field and the
                   SelectField presets, Control::Theme (a select over the themes of one
                   appearance), Control::Updates (the updater's state and Check now or
                   Restart to update) and Control::CommandLineTool (Install, or why not):
                   the table of every setting, one function per category,
                   the Key bindings category (each action with the keys the keymap has for it)
    theme.rs       Theme (name, Appearance, ThemeColors, StatusColors; tokens, every token
                   by its name; series, a plotted line's colour by its index), Registry (the built-in themes and the user's, find by name
                   and appearance), Problem (a theme file's mistakes, an unknown theme name),
                   the GlobalTheme and ActiveTheme (`cx.theme()`), init and reload (read
                   ~/.espx/themes), toggle, system_changed, themes, chosen, choose, preview
                   (a theme shown until it ends, without writing the setting) and problems;
                   the contrast test over every built-in theme
    theme/
      palettes.rs  the built-in themes, each a light and a dark Theme: Stone, Fern,
                   Graphite, Heather and Tide; stone (the fallback for any missing token)
      file.rs      the user's theme files: load (every *.toml in ~/.espx/themes, in file
                   name order), parse (name, a light and a dark table of tokens, each
                   optional and Stone's when missing; mistakes become Problems),
                   parse_colour (#rrggbb or #rrggbbaa)
    ui.rs          the design system: prelude, Color and Severity (semantic, resolved against
                   the theme), Spacing (the spacing scale), ClickHandler, the
                   Clickable/Disableable/Toggleable traits, StyledExt, h_flex/v_flex
    ui/
      label.rs     Label (LabelSize, ui or mono font, truncate to one line with an ellipsis,
                   balance and measure: the Prose element, balanced lines of at most MEASURE
                   characters, for descriptions), HighlightedLabel (matched characters in bold accent), Headline
                   (HeadlineSize), Tag, RecordingBadge (a red pill: pulsing dot, text, detail,
                   an optional stop button that can be busy), KeyHint (a binding as keys:
                   modifiers and special keys as icons, the rest in the UI font, uppercase;
                   from a keystroke source such as "cmd-r", a KeyBinding, or the keymap:
                   for_action_in a focus, or for_action, every binding)
      icon.rs      IconName (inline SVG shapes, the key symbols among them), Assets (the
                   AssetSource), Icon (optionally spinning), IconSize, Indicator (a dot,
                   optionally pulsing unless reduce_motion is on)
      button.rs    ButtonLike (ButtonStyle, ButtonSize, width, an optional tracked focus handle),
                   Button (icon, a KeyHint, or the keymap's binding for an action),
                   IconButton (optionally focus-tracked), busy on all three (a spinning
                   Loader in place of the icon, not clickable, not dimmed), CopyField,
                   SegmentedControl
      chart.rs     Chart (ChartLine: a name, a colour and points; round ticks on both axes,
                   how many on the y axis, the x axis optional, a title, marks, a hairline
                   and a readout of every line under the pointer), ticks,
                   value_text, extent, decimate (first, min, max and last point per bucket);
                   sparkline (the line alone: no axes, border or readout)
      checklist.rs Checklist (title, "N of M", a ProgressBar, end slot) and ChecklistItem
                   (StepState Done, Busy, Waiting or Todo; numbered by position; the first
                   unfinished one is current and highlighted; done ones collapse to one
                   muted line; actions sit under the description)
      usage.rs     bytes_text, percent_text, Tone (a series colour, muted or warning), UsageBar
                   (UsageSegment per part of a capacity, the used and whole in a summary or one
                   given, a legend, a note, a tooltip and a click per segment), squarify (the
                   squarified treemap layout, a pure function), Treemap (TreemapItem tiles placed
                   from the measured width, labels when a tile has room), SizeRow (a row with
                   its size as a bar behind it)
      hex.rs       HexView (a uniform_list of 16-byte rows: address, bytes, ASCII; HexMark ranges
                   in a tone with a tooltip, changed bytes, a click or Shift-click selection kept
                   by element id, the decode footer), decode (u8 to f64 little-endian and
                   ASCII), ascii
      pins.rs      PinView (label, GPIO, PinKind, level, Direction, function tag, changed), PinHeader
                   (a board's two header columns in physical order around its outline, a
                   click per GPIO pin, the selected pin) and PinGrid (every GPIO in columns)
      watch.rs     WatchRow: a ListItem with a sparkline, the value (marked when it changed,
                   dim when stale), controls such as a type Select, and an expanded part below
      toggle.rs    Switch: an on/off toggle, a tab stop that Space or Enter flips; SwitchField
                   (a switch with a title and description that toggle it too)
      menu.rs      the menu behind Select, DropdownMenu and ContextMenu: MenuState (open,
                   highlighted entry, the focus to give back, the pointer it opened at),
                   MenuEntry (label, icon or check, colour; `action` dispatches an Action),
                   the deferred backdrop (a left or right click closes), the surface anchored
                   under a trigger or at the pointer (labels aligned when any entry has an icon
                   or check; an `action` entry shows the keymap's binding, and an entry can
                   be disabled), actions in the `MenuTrigger` and `Menu` key contexts,
                   bind_keys; DropdownMenu (an IconButton that opens a menu of entries and
                   keeps its clicks from reaching what it sits on); SplitButton (a Button
                   and a chevron joined, the chevron opening the menu under both);
                   ContextMenu (wraps any element, opens its entries at the pointer on a
                   right mouse down)
      select.rs    Select: a button showing the current value that opens a menu of options
                   (anchored under the trigger, arrow keys, Enter, Escape), optionally full
                   width, its minimum width (140 px unless given)
      form.rs      FormField: a label (optionally marked Optional), the control, then an
                   inline error or a muted description
      list.rs      List, ListItem (start slot, description, title suffix, end slot, content
                   below, single_line for a compact row with a truncated description; end_width
                   and ACTION_COLUMN, the fixed right-hand action column), Disclosure (a chevron
                   and label that show their children, open state per element id), Details
                   (mono rows for ids, ports and hex, text rows for prose),
                   SettingGroup and SettingRow (title, muted description, control slot)
      layout.rs    Page (the page margins, MARGIN and BOTTOM, around a left-aligned column
                   of at most MAX_WIDTH), Section (heading and description beside a
                   flex_none action column; first drops its top margin), Card (fills its container: a grid cell or a sized wrapper), Banner (optionally a title and an
                   element below the message), Callout (a bordered note
                   with no outer margin, for dialogs), EmptyState, Tab and TabBar, ProgressBar,
                   StatusStrip, Timeline and Mark (the scrubber: a track that seeks on a
                   click or a drag, released, with a hairline and the time under the pointer,
                   a handle at the position, the position and the duration under it, and marks
                   with a tone, a Tooltip and a click; its drag state is a keyed `Scrub`),
                   clock_of, part_of (a fraction of a length, without a float cast)
      overlay.rs   Modal (ModalSize, a scrolling body of children, a footer start slot and
                   actions; centred on a scrim that dismisses on outside click, or in place for the
                   gallery), Popover (title, rows, footer), Tooltip (Tooltip::text, the view
                   gpui's `tooltip` builds)
      titlebar.rs  TitleBar (the menus, a title, the drag area) and WindowControls, for windows whose
                   title bar the app draws (DRAWN, on Windows); MenuBar (an entity: one menu open at
                   a time, hover and the arrow keys move between them, OpenMenu opens one by index,
                   bind_keys: F10 and Alt letters); drag_area (a window drag area everywhere else),
                   entries (an app menu as MenuEntries)
      toast.rs     Toast (title, description, Severity or loading, an icon, ToastActions that
                   dispatch an Action, a close button, its Expiry), ToastManager (an entity:
                   add, update, close and promise, a Countdown per toast paused while the
                   stack is hovered or focused or the window is inactive, the limit, the
                   collapsed pile that expands on hover or focus, toggle_focus), FocusToasts,
                   and CloseToast, NextControl and PreviousControl in the `Toast` key
                   context, bind_keys
      input.rs     TextInput (an entity implementing EntityInputHandler: IME, selection, word
                   movement, clipboard, set_text, set_disabled, the blinking caret, the
                   horizontal scroll that keeps the caret in view; actions in the `TextInput`
                   key context, bind_keys), its TextLine element, InputField (border, icon,
                   focus ring, invalid), InputEvent, scroll_to_caret
      picker.rs    Picker (an entity: query TextInput, scrolled match list, selection, actions
                   in the `Picker` key context, bind_keys, DismissEvent) over a PickerDelegate
                   (selection_changed, called whenever the selection moves)
    connections.rs Connections: the model entity for MCP clients: a 5 s scan of
                   `clients::states` and each unconnected client's connect plan, Connect and
                   Disconnect on the background executor, what each last changed (a scan
                   that changed nothing does not notify), refresh, EspxProblem (the espx CLI
                   missing, which the Agents page explains with the install command, or
                   another error), the last failure per client; ConnectionsEvent (Started
                   and Finished with an Outcome: title, detail, failed), which become toasts
    updater.rs     Updater: the app's own updates and command-line tool, Zed's auto-updater
                   shape; a global entity (init, Updater::global): Status (NotBundled, Idle,
                   Checking, Downloading, Installing, Ready, UpToDate, Failed), Trigger
                   (Automatic, Manual), Stage and tells (which outcomes toast), due and
                   next_check (the daily schedule), check (update::check, download,
                   bundle::install), restart, CliLink (Unavailable, Missing, Other, Linking,
                   Linked) and link_cli; UpdaterEvent, which become toasts
    live.rs        what the window shows, read from the core: Live (attached boards with names
                   and catalog model or a bound project's model or chip, the labels of boards seen
                   before and now unplugged, the agent log's tail and its calls grouped by client,
                   ClientActivity and Activity rows formatted on the poll's thread, Allow for a
                   denied call, each watched folder's Reading, read errors), Readers (the
                   poll's Tail and Policies: espx.toml read again only when its modification
                   time changes), Need and Asker (a flash that needs a person) and
                   agent_needs (the rule that reads them from the log), Toolchain (doctor checks), Setup, Opened (its
                   config, policy, the catalog board its AGENTS.md or README.md records, the
                   file's stamp, reload, binds: its `[board] id` names a board by id, name or
                   port) and ProjectId, the setup step wording; Now (time_of,
                   day: Today, Yesterday, a weekday or a date; day_and_time, hour_of), uptime,
                   ago and length ("2 min 13 s")
    session.rs     RunSession: one project's run, build, flash or clean (Mode, Phase,
                   Problem, its Console, the board it resolved and the flash size its flash
                   reported, what it needs from a person; RunOptions with the known flash sizes): a
                   worker thread resolves the board, builds, shares the board's hub session
                   (Run only), flashes (recover::flash_with_retry) and reads its events, or
                   stops after the build or the flash, or runs cargo clean; stream::pump
                   drains the worker's channel into the entity
    wording.rs     the app's own words for what the core reports: error (an Error, by variant
                   and code), said (an ErrorReport, by code), need (a HumanAction), holder_name
                   (a lease holder as a person reads it), partition_size and measured_against
                   (an app partition and what it is measured against); the core's messages stay the CLI's
    console.rs     Console: the entries one stream shows (Entry, Note), capped at
                   output.max_lines (or unbounded, for a replay), each with a sequence number (first, end, get), with a
                   revision, a generation (each clear) and a start time; Entry::shows and Entry::of turn a hub event into an entry
                   (a line without a decoded level loses esp-println's `INFO - ` prefix
                   and takes its level, so the level column shows it once; the hub's
                   text is unchanged)
    stream.rs      what RunSession and BoardMonitor share: pump (a worker's channel into an
                   entity every 50 ms), follow (read a hub session until cancelled or
                   closed), since_boot
    monitor.rs     BoardMonitor: one board's monitor without a project (Watching, its Console):
                   a worker thread holds a hub Attachment and follows it, resumes at its last
                   cursor on the same session, send writes a line plus \n through hub.write
    watcher.rs     Watcher: one board's live reads for the Memory page (Shown: Hidden, Values or
                   Pins; Rate Off, 1 Hz or 4 Hz;
                   Watching Stopped, Live, Paused by a holder, Failed with its code): the Watch
                   list (a Target, a ValueKind, its Placement, the last bytes, a history ring
                   of HISTORY points, the bytes around it when expanded), the pins and which
                   changed on the last read; replan turns them into one peek::Plan with the
                   GPIO block while the Pins tab shows, a worker thread reads it through hub.probe at the rate while
                   the page shows Variables or Pins, stream::pump delivers each read; a new
                   build waits as pending until the board is flashed (resolve, follow_build)
    replay.rs      Replay: one opened recording in its own unbounded Console (ReplayId,
                   Playback: Loading, Shown, Playing, Paused, Finished, Failed; SPEEDS): read
                   with recording::open on the background executor and shown whole, then
                   play (from the cursor when one is set), pause, resume, set_speed, seek (a
                   moment), scrub (a fraction of the length), playhead, cursor and show_all,
                   a worker thread pacing
                   the events with monitor::play_at; position, elapsed and fraction for the
                   strip and the timeline, sequence_of an event's console entry; title and
                   started_of
    store.rs       Store: the model entity: the 1 s poll (board plug/unplug events; it notifies
                   only when Live changed, every second while a recording's elapsed time
                   shows, or every 10 s for the "ago" times), doctor
                   checks, the setup run, the folder picker and open_dir, opened projects and
                   their RunSessions, the recent projects (DesktopState, restored at launch),
                   the board monitors, the one shared Hub and its Server (hub.sock), board
                   reset, erase, board info (board_task, its result kept per board) and naming
                   (config::name_board), the Connections entity, agent policy edits
                   (set_agent, allow_agent, PolicyEdit per project folder), the needs of runs
                   and agents (needs, dismiss_need, cleared when the board is back or a flash
                   succeeds), gather and agent_context (core reads on the
                   background executor for the project's Details); StoreEvent (board plugged
                   in and unplugged, board task started and done, policy changed, needs you,
                   recording saved, empty, failed, pruned), Report (a result's title, detail
                   and whether it failed), BoardTask
    store/
      recording.rs the store's recordings: Recording (board, path, start, size, quiet, the
                   hub Attachment that keeps its session open), start_recording (Since),
                   stop_recording, stop_all_recordings, toggle_recording, check_recordings
                   (the poll: sizes, the hub's own view, nothing using the board, the armed
                   and every-run recordings), run_and_record, streaming, project_on,
                   list_recordings (prune, then recording::saved), folder_label, the replays
                   (open_recording, replay_of, pick_recording, close_replay), each file's
                   Summary read on the background executor and cached by size (summary_of),
                   rename_recording, delete_recording, saved_recording, saved_board
      memory.rs    the store's firmware reads for the Memory page: Firmware (NotBuilt,
                   Reading with the last Built, Ready, Failed), Built (the Footprint, the
                   project's FlashConfig and partition, the ELF's modification time, the
                   esp-hal version), flash_size_of and flash_sizes (each board's flash size
                   as far as the app has seen espflash report it), inspect (watch the one
                   project the page shows), stop_inspecting, firmware, check_firmware (the
                   poll: the watched ELF's modification time, read again only when it
                   changed), forget_firmware; BoardRead (a board's FlashRead, when it was
                   read, a generation), flash_of, read_board_flash, dump_board_flash,
                   pick_flash_file and save_board_flash (each a BoardTask::Flash), flashing
                   (the project whose session is about to flash or flashes a board), the
                   Watcher per board (watcher)
    views.rs       Workspace: the root view (sidebar, then the content flush beside it with a
                   1px divider, no inset or shadow, crumb bar with back and forward unless the
                   sidebar is open on the left, Stop, the
                   Run split button with Run and record, Build, Flash and Clean, and the search field; a double click on it zooms the window), its History,
                   the overlay layers (the popover handed to the status bar and its backdrop,
                   erase and allow dialogs, the ToastManager in the bottom right corner, the
                   "needs you" banners under the crumb bar), one ProjectView per open
                   project, the one MemoryView, Page, Travel and PopoverKind, the actions
                   (InspectMemory: aim the Memory page at a project or a board), the
                   navigate/dispatch/on_store handlers, the command palette layer and the new
                   project layer
    views/
      sidebar.rs   Sidebar: Home, Toolchain (its state) and AI agents (clients connected,
                   recent activity), Recordings (what is recording now) and Memory, then projects and
                   boards (REC on a board being recorded); its top strip holds back and forward
                   at its right end when the workspace hands them in, and zooms
                   on a double click
      new_project.rs NewProjectDialog (an entity: name and location inputs, chip, board,
                   bound board and template choices, validation through scaffold::check_name and
                   check_location, its Creation; Tab and Shift-Tab kept inside it, bind_keys),
                   rendered as a ui::Modal
      toasts.rs    Toasts: the workspace's ToastManager and which toast each board, board
                   task, agent client and need owns, so a later event updates that toast in
                   place; one function per StoreEvent, ConnectionsEvent and UpdaterEvent that
                   builds its Toast (title, description, severity, actions)
      command_palette.rs CommandPalette (an entity around a Picker), its PickerDelegate, Command
                   and commands(): what the app can do right now, each with its Action
      theme_selector.rs ThemeSelector (an entity around a Picker of the current appearance's
                   themes, previewing the selected one), its PickerDelegate, SelectTheme, and
                   Workspace::toggle_theme_selector, which shows it in the palette's layer
      status_bar.rs StatusBar: sidebar toggle, toolchain, problems, the running project,
                   Restart to update (only while an update is ready), what
                   is recording, board, agent, light/dark; the popover items toggle their
                   popover, which the workspace hands in and the item anchors above its own
                   edge; a ContextMenu on the toolchain, recording, board, agent items and the
                   theme button (Light, Dark, Follow system, Select theme…)
      popovers.rs  the status bar popovers: toolchain, board (reset, erase), agents (each
                   client's state, Connect), recordings (each with Stop, Stop all)
      output.rs    OutputView (an entity over a Console: level filter, follow, clear, the
                   stream as a virtualized gpui list over the filtered rows; reuse keeps one
                   per console and returns it as a cached view; reveal scrolls to an entry
                   and highlights it, follow_to_end; the Recorder and its Record
                   button or RecordingBadge), the entries (lines, boots,
                   resets, panics, notes) and problems as elements, LevelFilter; Lines or
                   Plot in the toolbar, the plot's span in place of the level filter
      plot.rs      PlotState (a core Plot kept in step with a Console, the boots, the
                   span, split, a frozen right edge while Follow is off, the hidden
                   series, the widest reading of each series),
                   Span, flattened (a line under 2% of the shared height), body: the
                   legend and one ui::Chart, or one per line when split, over the span,
                   or what to print
      home.rs      HomePage: the get-started guide (a ui::Checklist: toolchain, board,
                   project, agent), the open projects as a list (one line each: name, chip
                   tag, path, run state or binding, a menu to reveal or close it) or a grid of
                   cards (`layout.projects_view`, a List/Grid toggle in the section header
                   beside Open folder and New project; the grid's columns follow the window
                   width), with no project open the New project and Open folder cards (a
                   description and key hint), and
                   when the guide is hidden a Setup list (toolchain, board, agents, each with
                   its action)
      toolchain.rs ToolchainPage: required and on-demand doctor checks (Xtensa, and probe-rs
                   under Memory and pins), install
      board.rs     BoardView (an entity per board: Overview and Monitor tabs, the inline rename
                   in the `BoardRename` key context, the send-line TextInput), bind_keys,
                   no_board: USB details, lease holder, last boot, the catalog's pins, board
                   info, bound projects and what agents may do, reset and erase, the live
                   monitor, Inspect memory beside Rename
      agents.rs    AgentsPage: each MCP client's state with Connect/Disconnect (or Copy command)
                   in the action column, what Connect would change or the line to copy behind a
                   Disclosure, what the last change ran or wrote, each open project's
                   permissions (a list of rows: Boards select, Flash and Erase switches), the
                   agent.log activity per client (the newest five each, Show more, an Allow
                   button on a denied call), all on one ListItem::ACTION_COLUMN grid;
                   connection_tag and connection_action; the missing-CLI banner (Install
                   command line tool when this app carries one, else the install line)
      recordings.rs RecordingsPage: what is recording now, then every recording in
                   ~/.espx/sessions (the store's recording_files) grouped by day, newest first,
                   each with its name or time, board, project, summary, size, problem tags,
                   Play and a menu (Rename…, Show in Finder, Delete…); Open file…, and how
                   much is kept with Settings; facts, problem_tags, moment_label and moment_tone, the
                   wording the replay page shares
      recording.rs RecordingView (an entity per open recording: the title, renamed in
                   place in the `RecordingRename` key context, Show in Finder, Delete… and
                   Close, the facts line, Jump to buttons per kind of moment and the
                   Timeline, the playback strip with the speeds, Play, Pause, Resume and
                   Show all, its OutputView), bind_keys
      project.rs   ProjectView (an entity: tab, its OutputView, the gathered context and
                   the context copy): the status strip and the Output, Problems and Details
                   tabs (crates, the esp-hal examples link, agent context), Inspect memory at
                   the tab bar's end
      memory.rs    MemoryView (the one entity behind Page::Memory: the project and board it is
                   aimed at, aim and its defaults, the header of the Project and Board
                   selects, MemoryTab and show, the four tabs; the empty states for no
                   project, not built and a failed read, and the failed build's banner; the
                   board's Watcher kept in step (sync, hide), the live tabs' gate (no board,
                   no chip, no USB-JTAG, probe-rs missing) and status line with the rate)
      memory/
        firmware.rs Explorer (the Firmware tab's state: region, section, crate, symbol, the
                   rows shown, the symbol search, the narrowed footprint and the ranked
                   search cached by key) and the tab: the build line with Build, a UsageBar per
                   used region split by section, What takes the space (the region switch, the
                   search, the drill-down crumb, the crate Treemap, the SizeRow symbol list
                   with a symbol's Details inline under its row, Show more)
        flash.rs   FlashTab (the Flash tab's state: the address and length inputs, the range
                   shown, an input problem, the bytes shown cached by board, range and
                   generation) and the tab: the running firmware Callout with Read again, the
                   partition UsageBar over the whole flash, the HexView with the app
                   descriptor's or the table entries' marks, Read and Save to file…
        variables.rs Variables (the static search and its ranking cached by build and text)
                   and the tab: the WatchRow list (value, sparkline, type Select, remove, the
                   HexView around the static when expanded), the statics of the build with
                   Watch
        pins.rs    the Pins tab: the catalog board's PinHeader, its LED and BOOT, every GPIO
                   in a PinGrid, the selected pin's Popover (function, pad, signals, words)
  examples/
    gallery/
      main.rs      the component gallery, Zed's storybook: GalleryView (every ui component
                   and theme token, a live TextInput and chip Picker, a bar that switches
                   between every theme and the mode) in its own window;
                   `cargo run -p espx-desktop --example gallery`, never part of the app
      memory.rs    MemorySample and section: the Memory page's four tabs (firmware map, the
                   board's flash, watched statics, pins) composed from the memtest fixtures
crates/espx-cli/
  src/
    main.rs        module decls, run() dispatch, exit-code mapping
    cli.rs         clap derive (Cli, Command); the only /// in the workspace
    output.rs      all printing (emit() stamps an Event with ts)
    ops/
      setup.rs new.rs build.rs flash.rs run.rs monitor.rs replay.rs erase.rs clean.rs
      devices.rs info.rs doctor.rs update.rs env.rs uninstall.rs grounding.rs
      boards.rs (`boards name`) log.rs mcp.rs (`mcp install`, `context`)
      memory.rs (`memory size`: the release build's footprint, narrowed; `memory
      partitions`, `memory firmware` and `memory dump`: the board's flash, borrowed;
      `memory peek` and `memory pins`: live reads over the probe, `--watch` follows them)
      agent.rs (`agent`, `agent set`, `agent allow`: the `[agent]` policy)
  tests/
    e2e.rs         ignored-by-default hardware suite
    mcp.rs         `espx mcp` over a pipe against shell-script tools and replayed recordings
tests/
  fixtures/        captured tool output, shared by every crate's tests;
                   recording-c6-*.jsonl are `monitor --record` files from the C6,
                   recording-c6-plot.jsonl is the plot demo (temp=.. hum=.. log lines,
                   comma-separated values, an Uptime in ms, the ROM and ESP-IDF
                   bootloader banners), recorded from /private/tmp/espx-plot/plot;
                   frames-c6.elf is the binary recording-c6-panic.jsonl was made with;
                   recording-c6-{swreset,watchdog,panicreset,exception}.jsonl are the
                   boot-reason and exception captures, the last two with their ELFs
                   (panicreset-c6.elf, exception-c6.elf), recorded from /private/tmp/espx-b/sig;
                   recording-s3-{exception,panic}.jsonl are the same planted exception and
                   panic on an ESP32-S3 (Xtensa), with exception-s3.elf and panic-s3.elf,
                   recorded from /private/tmp/espx-s3/sig over its native USB;
                   recording-s3-{poweron,deepsleep}.jsonl are its EN reset and deep-sleep
                   wakes over its CH343 UART port;
                   cargo-build-c6-{error,ok}.jsonl are trimmed cargo JSON message streams;
                   flash-busy-c6.txt is espflash on a port another program held;
                   connect-nosync-debug.txt is espflash with the connection log on a port
                   with no ESP behind it (the macOS Bluetooth port);
                   flash-c6-progress.txt is cargo espflash flash with the connection log
                   on an erased C6 (three segments), each block's hex cut to four bytes;
                   flash-memdata-s3-reconstructed.txt is the CH343-on-Apple's-driver
                   failure, reconstructed (not captured) from espflash 4.5.0's strings
                   and the stub upload it made; its time, port and ReadReg are made up;
                   memtest-c6.elf and memtest-c6.bin (`espflash save-image`) are the
                   memory inspector's test firmware, recorded from
                   /private/tmp/espx-mem/memtest (COUNTER, TEMPERATURE, BUFFER and STATS
                   statics, GPIO15 toggled, GPIO9 read), and the board ran exactly that
                   ELF when flash-c6-partitions.bin (`read-flash 0x8000 0xc00`, its
                   partitions-c6.csv beside it) and flash-c6-app-head.bin (`read-flash
                   0x10000 0x1000`, the descriptor's app_elf_sha256 is the ELF's sha256)
                   were read, read-flash-c6.txt being espflash's output;
                   read-flash-past-end-c6.txt is read-flash asked for 0x2000 bytes at
                   0x7ff000 on that 8 MB flash;
                   board-info-busy-windows-c6.txt is espflash board-info on a COM port another
                   program held;
                   export-esp.ps1 is espup 0.17.1's export file on Windows, for the ESP32-S3;
                   probe-*.txt are probe-rs 0.32.0 on that C6 over its USB-JTAG: list,
                   info, b32 and b8 reads, the IO_MUX and GPIO blocks while GPIO15 drove
                   and GPIO9 was pulled up, and its errors (no probe, the probe busy,
                   the wrong chip, an unknown chip); probe-dap-*.txt are what probe-rs's
                   dap-server wrote to stdout on that C6: a session (attach without an ELF,
                   three ticks of COUNTER and the IO_MUX and GPIO span, a read at 0x10,
                   disconnect) and three failed attaches (a probe serial that matches
                   nothing, the probe held by another session, an unknown chip)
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
espx-cli:     main → ops → output              (and → espx-mcp for `espx mcp`)
espx-desktop: main → settings_ui → views → (store, creation) → (session, monitor, watcher, live, state, connections) → (console, stream) → lib: ui → (fuzzy, theme) → settings   (gpui; over the core like the CLI)
                      ↓
espx-mcp:     server → tools → (shape, jobs, replay)
                      ↓
espx-core:    (scaffold, setup, uninstall, watch, peek) → hub → (config, audit, clients, board, tools, cargo, espflash, rustup, update, chips, lease, monitor, recording, plot, footprint, image, gpio, probe) → (env, fetch, exec)
                                                          ↓                                                   ↓
                                                 error, paths, manifest, shell, size, memory     decode → (defmt, backtrace, boot)
```

Interfaces depend on the core; the core knows nothing about any interface,
and interfaces never depend on each other except the CLI starting the MCP
server.

- `ops/*` translate flags into core calls and core results into terminal
  output. They hold TTY checks, `-i` prompts and wording, nothing else. Ops
  never spell a tool flag and never hold a flow another interface would need.
- Flows with several steps (`setup`, `uninstall`, `new`, watching a monitor)
  live in the core and report through a typed callback (`setup::Progress`,
  `uninstall::Progress`, `Event`) instead of printing. The CLI turns each
  value into a line; a UI renders the same values its own way.
- Domain modules return data and never print.
- `output.rs` is the only module that writes to stdout/stderr or touches
  stdin, including `main`'s final `error:` line (`output::error`) and the
  terminal checks (`output::stdin_is_terminal`). If you need new output, add
  a function there.
- `exec.rs` is the only module that spawns processes, `monitor.rs` the only
  one that opens a serial port and `board.rs` the only one that enumerates
  them (decision 2 in ROADMAP: a Windows port stays inside these and `hub/`).
  Child output goes
  where the caller's `Sink` says: `Inherit`, `Stderr` (the `--json` path) or
  `Lines(&mut FnMut(String))`, which pipes stdout and stderr, merges them
  line by line through one channel and calls back on the caller's thread.
- Every external tool has exactly one module that knows its flags: `cargo.rs`
  for cargo and `cargo espflash`, `espflash.rs` for espflash, `rustup.rs` for
  rustup, `tools.rs` for esp-generate and espup, `fetch.rs` for curl and tar,
  `update.rs` for espx's own update child, `clients.rs` for the `claude` and
  `codex` CLIs, `bundle.rs` for `ditto`, `codesign` and `open` (`FLAG_OWNERS` in
  `tests/tidy.rs`).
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
espx does not download the esp-hal examples. `context::examples_url` links
to them at the exact release tag on GitHub,
`https://github.com/esp-rs/esp-hal/tree/esp-hal-v<version>/examples`, and
`context::gather` fills `Context.examples` with it only when `deps::hal`
finds one crates.io esp-hal version in Cargo.lock (a git or path dependency,
or several versions, have no release tag to link to).

## Conventions

**No comments.** Code carries no comments: no `//`, no `///`, no `//!`. The
one exception is `cli.rs`, where `///` on a variant or field is clap's
`--help` text, not a comment. The core crate is a library with no doc
comments either; the allow list above is what makes clippy accept that. Rationale that a reader needs lives in this
file, under Conventions or Gotchas, not next to the code. If a line is unclear
without a comment, rename or restructure it instead.

**Lints.** `[workspace.lints.clippy]` in the root `Cargo.toml` denies `all`
and warns on `pedantic`; every crate inherits it and the check runs with
`-D warnings`, so pedantic findings fail it. The allow list is
`cast_precision_loss` (the human-readable size formatter), `doc_markdown` (it
would put backticks in `--help` text), and `missing_errors_doc`,
`missing_panics_doc` and `must_use_candidate`, which fire on every public
function of a library crate and would demand the doc comments this codebase
does not write. Add to the list only when a lint is noise across the
codebase, not to silence one site. On top of that, these restriction lints
are denied: `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`,
`dbg_macro`, `exit`, `print_stdout`, `print_stderr` and `allow_attributes`,
plus `unsafe_code = "forbid"`. `clippy.toml` lets tests unwrap, expect, panic
and print (`allow-*-in-tests`), which covers `#[cfg(test)]` modules; the
integration test files under `tests/` carry a crate-level `#![expect(..)]`
instead. Production code returns an `Error`. An exception is
`#[expect(lint)]`, never `#[allow]`: an expectation that stops firing is
itself a warning, so stale exceptions cannot pile up. The deliberate ones are
module-level: `#![expect(clippy::disallowed_methods)]` in `exec.rs`,
`monitor.rs` and `board.rs`, and the print lints plus stdin in `output.rs`.

**Enforcement.** Rules in this file are requests; the ones a machine can
check are checked, in three places that agree:

- `clippy.toml` `disallowed-methods` turns the layering into errors:
  `std::process::Command::new` outside `exec.rs`, `serialport::new` outside
  `monitor.rs`, `serialport::available_ports` outside `board.rs`,
  `std::io::stdin` outside `output.rs`, and `std::process::exit` anywhere.
  Each entry's `reason` says where the call belongs, so the error message is
  the fix.
- `crates/espx-core/tests/tidy.rs` runs with `cargo test` and checks what no
  linter knows: no comments (a small lexer, so `"//"` in a string is fine),
  `--flag` literals only in the modules in `FLAG_OWNERS`, every crate taking
  `version`, `edition`, `license`, `lints` and each dependency from the
  workspace, `[workspace.dependencies]` equal to `DEPENDENCIES` (a new crate
  is a decision: change that list and the dependency list in Gotchas in the
  same commit), `tokio` and `rmcp` only in `espx-mcp`, every `.rs` file named
  in the Layout above, and every `Command` variant with a row in the
  README's command table.
- Hooks run the gate so nobody has to remember it. `.claude/settings.json`
  formats each `.rs` file after an agent edits it (`format.sh`); refuses
  edits to `schema/espx.json` and `Cargo.lock`, git commands that skip the
  hooks, and a lockfile-wide `cargo update` (`guard.sh`); and on Stop runs
  `scripts/check` when Rust, manifests or these docs changed since `main`,
  sending the agent back with the output when it fails (`stop.sh`; a passing
  state is remembered in `.git/espx-check-passed`, and a second Stop in a
  row is let through so it cannot loop). The SessionStart hook sets
  `core.hooksPath` to `.githooks`, whose `pre-push` runs `scripts/check` for
  every agent and every human; there is no CI, by decision, so this is the
  last gate. `.github/workflows/release.yml` is a tag-triggered release
  build that only builds and tests the CLI targets, bundles the Windows app
  and uploads them as workflow artifacts, not a CI gate. `rust-toolchain.toml` pins the toolchain so every machine runs
  the same lints.

When a check fails, fix the code, not the check. `main` is always clean, so
a failure is never pre-existing. Loosening a rule (a new `FLAG_OWNERS`
entry, a new dependency, a new `#[expect]`) is a change to discuss with the
maintainer, not a way to get green.

**Errors.** One `Error` enum in `error.rs`, all variants carrying a message
that tells the user what to do next (`"Run \`espx setup\`"`). Add a variant
rather than stringifying into `CommandFailed` when the condition is one a
user can act on. Every variant has a twin in `ErrorCode`, the same name
serialized in snake_case; `Error::code` is the exhaustive match between them
and the compiler is what keeps the two enums in step, so add to both. `Error`
serializes as `ErrorReport`, `{"code": .., "message": ..}`, and that code is
the stable error class agents key on; renaming a variant is therefore a
breaking change to the schema. The one variant without a twin is
`Error::Remote(ErrorReport)`, an error that crossed the hub socket: its
`code()` and message are the serving process's (see Serving the hub).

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

**Watching the monitor.** `monitor`, `run` and `flash --monitor` run on a
`hub::Handle` (an in-process hub, or a served one: see Serving the hub) whenever `--until`, `--expect`, `--reject`,
`--timeout`, `--json`, `--record` or `--input` is given (`--record` and
`--input` are `monitor`'s, `--json` alone on `flash --monitor`), or stdin is
not a terminal, or another process serves the hub. The ops resolve the board with `config::resolve_board`, then
`watch::open_board` (attach with a reset and stream from the attach's
`start`; a session someone else already had open is reset through
`hub.reset` and streamed from its end at the join) or
`watch::flash_and_open` (attach without a reset, remember `hub.end`,
`watch::flash_retrying`, stream from there) hands a channel `Session` to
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
sends `Release` and runs `Backend::flash` (`cargo::flash_logged`: `cargo
espflash flash` with the port and espflash's connection log, see Flash
progress), feeding each line to an `espflash::FlashProgress`: the `App/part.
size` line gives `bytes`, the logged write commands give `Written`
segments, and every debug record is dropped there, so no consumer sees it.
The first size or segment pushes `Flashing { percent: 0 }` without an
`offset` and starts the clock, so neither covers the build; each segment
step pushes `Flashing { percent, offset }` and goes to the caller's sink as
`FlashOutput::Written`, every other line as `FlashOutput::Line`. On success
the hub pushes `Flashing { percent: 100 }` (no `offset`, so a flash is always
bracketed by the two) and `Flashed { bytes, ms }`, then sends `Reacquire` with the
project's fresh ELF: the thread waits up to `RECONNECT` (10 s) for the board,
reopens, clears the input and resets it so the boot log is complete, and
answers once the link has been up for 500 ms; a board that never returns is
`Error::BoardGone` (the thread keeps looking). `hub.reset` does the same
settle-then-answer through `Reset`, or opens, resets and closes when nothing
is attached. `hub.borrow(board, holder, work)` is the same pause for any
other tool that needs the port (the MCP server's erase and board-info): it
takes the lease, sends `Release`, runs `work(&port)`, and sends `Reacquire`
with the decoding the session already had (`Reacquire(None)`), so the
session resumes at a fresh boot. `hub.write` needs an attached board (`NotAttached`). `detach`
closes the ring for that session (`read` is then `SessionClosed`) and joins
the thread; dropping the hub detaches everything. `hub.share(board,
options)` is `attach` for several consumers in one process: it returns an
`Attachment` (the `SessionId`, and `joined` when the session was already
open) and counts them per session under one lock, so the last `Attachment`
to drop detaches and a `share` racing that drop either joins before it or
opens a fresh session after it. Mixing `share` with a plain `detach` of the
same session closes it for every attachment. A join also settles the
session's firmware: the reader keeps its `Decoding` in a mutex the hub
shares, and an attach that joins sends it `Adopt` with the decoding it
asked for, which the reader takes only when the session decodes without
an ELF and the offer has one (the desktop's board monitor opens with none,
so an agent or a terminal joining it with a project gets resolved frames,
and so does the monitor). A session that already has an ELF keeps it, even
another project's: it came from whoever opened the session or from the
last flash through the hub, which is better evidence of what the board
runs than the joiner's project. The swap happens on the reader thread,
after flushing the old decoder, so a flash's `Reacquire` cannot race it.
`Attached.decoding` (and `Attachment::decoding`) is the decoding in effect
after the attach, so the joiner can say which binary frames resolve
against. `hub.holder(board)` is the
lease holder and `hub.last_boot(board)` the newest `Boot` event the
board's ring still holds, kept after the session closes. `hub::stream` adapts a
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
below it (a line without a decoded level takes it from esp-println's `INFO -`
prefix through `Level::of_text`, ANSI colours stripped; lines with neither pass), `module` keeps lines whose module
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
`FlashOptions.holder` or `reset`'s `holder` argument (or `hub::HOLDER`,
`espx`, when none is given; the CLI passes none, which over the socket
becomes the command's name, the MCP server `espx mcp (<client>)`), and so does `borrow`, and release it afterwards only if they acquired it.
An explicit lease therefore blocks every other holder's flash and every
anonymous reset. Reads and `write` take no lease. `BoardState.lease` shows
the holder.

**Serving the hub.** `serialport` opens a port exclusively, so two
processes cannot both hold a board. Whichever espx process holds a
`hub::Hub` can serve it to the others over a Unix domain socket,
`paths::hub_socket()` (`~/.espx/hub.sock`): `hub::serve(hub, path, name)`
returns a `Server` that accepts connections on threads and, when dropped,
stops accepting, shuts every connection down and removes the socket. Who
serves is decided by an exclusive `flock` on `hub.lock` beside the socket
(std's `File::try_lock`), held for the server's lifetime and released by
the kernel when the process dies: a held lock is `Error::HubServed`, which
callers ignore; a free lock means any socket file there is stale. The
socket is bound under a staging name (`hub.sock.<pid>`), set to 0600 and
renamed over `hub.sock`, so it is never reachable with looser permissions
and a stale file is replaced atomically; the lock file is 0600 too. That
mode in the user's ESPX_HOME is the whole access control: every process of
the same user may drive the boards (it could open the ports itself), nobody
else can connect. A UI that holds a hub serves it with one call,
`hub::serve(Arc::clone(&hub), &paths::hub_socket(), "<its name>")`, keeping
the `Server` as long as the hub.

On Windows std has no Unix sockets, so `hub/socket.rs` listens on a random
loopback port and writes `<port> <token>` to the same `hub.sock`; a client
sends the token first and the server answers `espx hub` before either says
hello, so only a process that can read the file gets in, and a stale file
whose port another program took fails instead of hanging. The file has the
folder's permissions (the user's profile by default): an ESPX_HOME on a
drive other users can read would let them connect. `connect_timeout` keeps a
stale file cheap, because Windows retries a refused loopback connect for
two seconds, and both ends set TCP_NODELAY.

The protocol is `hub/wire.rs` (`HubRequest` and `HubResponse` in the
schema): newline-delimited JSON, each `Request` (tagged `request`) answered
by one `Response` (tagged `response`), except that `flash` streams `line`
responses (espflash's output) and `written` responses (a segment's
progress) before its `done`, and `borrow` answers
`borrowed { port }`, waits while the client runs its tool on the port,
takes the client's `return` and answers `done` once the reader has the port
back. A failure is `error { error: ErrorReport }`. The requests: `hello`
(client name and `wire::VERSION`, 6 since `probe`,
answered with the server's name),
`boards`, `attach` (board, `MonitorOptions`; answered with `Attached {
session, joined, start, decoding }`), `detach`, `read` (session, cursor, max,
`wait_ms` capped at `wire::MAX_WAIT`, 5 s, and a `Filtering`, the `Filter`
with its pattern as a string), `end`, `write` (the bytes as hex), `record`
(board and an optional path: start or stop recording an open session),
`reset`,
`flash` (the project's directory, which the server opens with
`Project::open`, and `FlashOptions`), `borrow`, `return`, `lease`,
`release`, `holder`, `probe` (board, chip, `spans` and holder, answered
with `memory { hex }`, one hex string per span; see The probe session) and
`last_boot`. Holders are always explicit on the
wire. The server keeps attaches and leases per connection: an `attach` is a
`hub.share` whose `Attachment` the connection holds (one per session), a
`detach` drops it, and a closed connection drops them all and releases the
leases it took, so a client killed by Ctrl+C lets go of the board without a
detach.

`hub::Remote::connect(path, client)` says hello on a control connection
that carries attach, detach, lease and release behind a mutex, and keeps up
to four idle connections for everything else, so a long read in one thread
never holds up a write in another. `Remote::read` slices a longer wait into
`MAX_WAIT` requests and returns at the first non-empty batch or the
deadline. A connection that fails or closes is `Error::HubUnreachable`,
naming the socket. Errors from the server come back through
`Error::from_report`: payload-free variants are rebuilt (`Interrupted`
still exits 130), `SessionClosed` and `BoardNotAttached` are rebuilt from
what the client asked, and the rest are `Error::Remote`, whose code is the
server's, so `--json` and MCP results carry the same `code` as in-process
(`board_leased`, `board_not_attached`). `hub::Handle` is the one entry
point, local (an `Arc<Hub>`) or remote with the same methods; `hub::stream`,
`watch::open_board` and `watch::flash_and_open` take an `Arc<Handle>`.
`Handle::connect(client)` tries the socket and falls back to `Hub::new()`,
`connect_at(path, client, local)` names both. A local handle's attach is a
`share` as well, so its `detach` lets go of its own attachment only. Over
the socket a `None` holder is the client's name, so leases and
`BoardState.lease` say who has a board (`espx flash`, `espx mcp
(claude-code)`).

Every CLI command that opens a board connects first. `monitor`, `run` and
`flash --monitor` take the owned-monitor path when a hub is served (even in
a terminal, because `espflash monitor` cannot open a port the server holds;
trailing `--` arguments still go to espflash, inside `hub.borrow`), plain `flash`
without `-i` flashes through `hub.flash` (a local hub when nobody serves),
so espflash's lines are printed one by one and the progress bar is espx's
own (see Flash progress), and `erase`, `info` and `devices --probe`
borrow the board (`devices --probe` also fills each `Device.lease`). When
nobody serves, those owned-monitor commands serve their own hub while they
run, so `espx flash` in a second terminal flashes the board a running
`espx monitor` watches and the monitor shows the new boot. `espx mcp` serves
its hub when nobody does, because it is the long-lived espx process when
the desktop app is not running: two agents, or an agent and a terminal,
share a board through it. As a client it checks the server with a hello on
the control connection before each call and, once it is gone, connects
again or falls back to a local hub of its own and serves that; the sessions
of the old hub are then `SessionClosed`. `replay:` ports never cross the
socket: an `espx mcp` that is a client plays recordings on a local hub of
its own whose sessions start at 1,000,001 (`Hub::sessions_from`), so their
ids never collide with the server's. The tests in `hub/tests.rs` run a
server and its clients in one process over a temp socket with the fake
backend; `tests/mcp.rs` runs two `espx mcp` processes on one ESPX_HOME and
kills the first.

**Flash progress.** espflash draws its progress bars with indicatif, which
hides them unless stderr is a terminal and `TERM` is not `dumb`; there is no
flag or variable to force them, so a piped flash (every flash through the
hub) shows none. espflash does honour `RUST_LOG`, and at debug level its
`espflash::connection` module logs every command it sends,
`[<time> DEBUG] Writing command: FlashDeflBegin { size: .., blocks: 06,
block_size: 4000, offset: 10000, .. }` then one `FlashDeflData { data: [..],
.., sequence: 00 }` per block (`FlashBegin`/`FlashData` without the stub),
integers in hex because the format is `{:02x?}`. `cargo::flash_logged` sets
`RUST_LOG=info,espflash::connection=debug` (`FLASH_LOG`; info stays as it
was) and `espflash::FlashProgress` turns those lines into `Written { offset,
done, total }`, one per segment (bootloader, partition table, app, as
espflash draws one bar per segment): the begin is `done: 0`, a block's
command means the blocks before it were answered, and the next command of
any other kind means the last one was. Segments espflash skips because
their MD5 matches send no begin and show nothing, as in espflash, so
flashing the image the board already holds shows no bar at all. Every
debug record is hidden, including pretty-printed ones whose continuation
lines carry no header (`Failed to reset, error Connection(` ... `),
retrying`): a record whose brackets do not balance hides the indented or
closing lines after it until they balance, and any other line ends it, so the miette error after it (`× Error while connecting to
device`) still reaches the sink and `recover::connection_failed`
(`tests/fixtures/connect-nosync-debug.txt`; a whole flash is
`flash-c6-progress.txt`). A data command's line holds its
block as hex, about 64 KB per 16 KB block, read and dropped by the hub.
The CLI draws the bar (`output::flash_output`): on a terminal stderr each
segment redraws one line, `0x10000   [=====>    ] 2/4`, ended when the
segment is done or by the next line any output function prints;
plain `flash --json` emits each step as a `flashing` event with `offset`
instead, while `run` and `flash --monitor` draw the bar and leave the
events to the hub's stream, which already carries them. The human monitor
output prints only the offset-less `flashing 0%` and `100%`. The MCP
server reports each step as job progress (`Writing 0x10000: 2/4 blocks
(50%)`). The `-i` and terminal `run`/`flash --monitor` paths run cargo
espflash on the terminal and keep espflash's own bars.

**Session recordings.** `MonitorOptions.record` is the recorder's path; the
CLI passes `--record`, an agent interface can use `recording::next_path(&id)`,
`~/.espx/sessions/<board id as a file name>/<ms>.jsonl`. A session that is
already open is recorded with `hub.record(board, Some(path))`, which sends
the reader thread a `Record` command carrying a fresh `Recorder` (the file is
created by the caller, so a path that cannot be written fails there), and
`hub.record(board, None)` stops it; the reader swaps its recorder between
reads, so the file starts at a chunk boundary. `hub.record_since(board,
path, Since::Boot)` (the wire's `record` with `since: "boot"`) first writes
what the board's ring holds since its last boot marker (`Ring::since_boot`,
each event at its own `ts` through `Recorder::write_at`), so a recording
started after a panic still has the boot that led to it; the ring holds no
`bytes`, so that part of the file is decoded events only (it replays, but a
`replay:` port, which plays bytes, starts after it). A session holds one
recording: starting another replaces it. The recording ends with the
session, when its last attachment lets go, or when a write fails (the reader
drops the recorder and pushes a `Warning`). `hub.recording(board)` is the
path the open session is recording to right now, `None` once it stopped for
any of those reasons; the reader keeps it in a mutex the hub shares. A board
with no open session is `NotAttached`.

`core::recording` owns the files. `saved()` lists `sessions/`, newest first,
skipping empty files, each a `Saved` with its `Details`: an optional name,
the board's label and the project it was recorded from, kept in a
`<ms>.toml` beside the `<ms>.jsonl` (missing or unreadable is the
defaults; `write_details` with the defaults removes it). `rename` cleans a
name to one line of at most `NAME_LIMIT` characters, `delete` removes the
recording, its details and the board folder once it is empty
(`Error::DeleteFailed`). `prune(Keep { age, bytes }, protect)` deletes
recordings older than `age`, then the oldest until the folder holds at most
`bytes`, never one that has a name or is in `protect` (the ones being
written). `open` reads a recording without its `bytes` and `summarize`s it:
duration, event and line counts (warnings and errors by level) and the
`Moment`s, each at its event index: a boot at every `Reset` or
`Reconnected` that takes its `BootReason` from a `Boot` within 2 s, a lone
`Boot`, a `Panic`, an `Exception` and a `Detached` (unplugged).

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
plus the context as Rust's `Debug` prints it, `Context { PC: 1107385268, ..,
EXCVADDR: 4, .. }`, in decimal (Xtensa; `backtrace::register` also reads the
`NAME=0x..` form). `backtrace::exception`
recognises that message and the decoder emits `Exception { kind, address,
frames }` in place of `Panic`: `address` is `mtval` for access faults and
misaligned accesses, or `EXCVADDR` for the load, store, fetch, TLB and PIF
causes (for other kinds neither is an address, so it is `None`), and the
first frame is the faulting `mepc`/`PC` followed by the backtrace. On Xtensa
that backtrace starts in the handler (`panic_fmt`, `__user_exception`,
`.HandleException`) before it reaches the faulting function again. Each line is also offered to `boot::parse`: a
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

`config::set_agent(project_dir, &AgentConfig)` is how an interface changes
the policy. People write comments in `espx.toml` and serializing it through
the `toml` crate would drop them, so `edit_agent` is a line editor instead:
inside the `[agent]` section it replaces the `boards`, `flash` and `erase`
lines in place (keeping their indent and a trailing comment; a multi-line
`boards` array becomes one line, and `boards: None` removes the line so the
`[board] id` default applies again), inserts the missing ones after the
section's last line, and appends an `[agent]` section when there is none.
Every other line is left as it was. The result must parse to exactly the
wanted policy with the rest of the file unchanged; otherwise (an inline
`agent = {..}` table, dotted keys, quoted keys) it is
`Error::PolicyNotEditable` and nothing is written. The file is staged as
`espx.toml.new` and renamed.

`AgentConfig::allowing(project, names, action, board)` is the smallest
change that lets a denied call through: the board is added to `boards` (the
explicit list, or the `[board] id` default made explicit) unless the policy
already lists it, and `flash` or `erase` is turned on for those actions;
`reset` needs only the board. `config::allow_agent(project_dir, action,
board)` loads the file, applies it and writes it through `set_agent`.
`Action::named` reads the action back from `Error::PolicyDenied`'s string.

`espx agent` is the CLI's view of the same file (`ops/agent.rs`): it prints
the `AgentPolicy` (`--json`: that one document) after `Project::open`, so it
never writes an `espx.toml` outside a project. `agent set` turns its flags
into a `config::AgentChange` (`BoardsChange::Keep`, `Bound` for
`--bound-board`, `Listed` for `--boards` or `--no-boards`; `flash` and
`erase` only when given) and `config::change_agent` applies it to the loaded
`AgentConfig` and writes it through `set_agent`; clap requires at least one
of the flags. `agent allow` is `config::allow_agent`. Every board on these
paths goes through `config::agent_board` (`policy_board` over `Sources`):
the `resolve` order, but a board that is not plugged in is still a policy
entry, its name turned into its id, so a binding can be allowed before the
board is attached.

**The MCP server.** `espx mcp` is `espx_mcp::run()`: rmcp (the official
Rust SDK) over stdio on a multi-threaded tokio runtime, the only place tokio
is allowed. `server.rs` implements `ServerHandler` by hand (no `#[tool]`
macros): `catalog::tools()` is the tool list, each input schema generated
from a `params` struct with `Tool::with_input_schema` and described with
`#[schemars(description = ..)]` (attributes, not comments). Every call is
parsed with `deny_unknown_fields`; bad arguments, espx errors and failed
builds are tool results with `isError: true`, never JSON-RPC errors, so the
agent reads them. Core calls run in `spawn_blocking`. A `Reply` is a
one-paragraph `summary` plus structured data: `structuredContent` is
`{summary, ..data}`, and the text content is the summary followed by a body
(the rendered log, diagnostics, a source file, the context markdown) or the
data as compact JSON. Nothing but the transport may write to stdout, so
every child the server runs goes through `Sink::Lines`/`Sink::Cancellable`
and the two `Sink::Inherit` sites setup reaches (`rustup` target and
component adds, `espup install`) are `Sink::Stderr`.

**One hub per server.** `tools::Shared` holds one `hub::Handle`: the
served hub of another process, or its own (served in turn, see Serving the
hub), built with `Hub::with_backend(replay::Recordings)`, a
`Backend` that is `hub::System` plus recordings: `monitor_start {replay}`
registers a `monitor --record` file as the port `replay:<path>`, whose
`Link` plays the file's `bytes` with their gaps (capped at 1 s), restarts on
`reset` and swallows writes. Like a real port with the reader's 100 ms
timeout, it waits out a gap shorter than that and reports `TimedOut` only for
a longer one: a spurious idle tick flushes a partial line and resets
`backtrace::Tracker` mid-block, which once made the panic replay test flaky. The hub re-decodes those bytes like a live
port, which is how the tests drive monitor, write and reset without a
board; a replay port is never policy-checked and cannot be flashed. Boards
are `BoardId`s from `config::resolve_board` (`tools::key`), so a project's
`[board] id` is the USB serial. The server keeps per-session `Meta` (board,
port, project root for source snippets, the last read `Cursor`). Flash goes
through `hub.flash` with `FlashOptions.holder` = `espx mcp (<clientInfo.name>)`
(`Call::holder`), reset through `hub.reset(board, Some(holder))`, erase and
board-info through `hub.borrow(board, Some(holder), ..)`, so every exclusive
operation is leased under the agent's name and refused with `BoardLeased`
while someone else holds the board. After a flash or reset with a session
open the tool waits up to 3 s for the new `Boot` and names its reason.

**Builds over MCP.** `tools::compile` is the CLI's `build::checked` flow:
`cargo::build` (JSON messages, `color: false`) with stderr through
`Sink::Cancellable`, collecting `Event::Diagnostic` (cargo's "N warnings
emitted" and "aborting due to" summaries dropped) and `Event::Size`.
`BuildFailed` and `ImageTooLarge` become a failed `Reply` whose summary names
the first error and its location and whose body is rustc's `rendered` text;
`flash` and `run` compile first (when no extra espflash arguments are given)
so compile errors come back the same way and an oversized image never
reaches the board. `hub.flash` itself cannot be cancelled mid-write; a
cancelled flash job stops after the write.

**Jobs.** `setup`, `build`, `flash`, `erase`, `run` and `flash_read` are jobs
(`catalog::JOBS`): `Jobs::start` runs the work in `spawn_blocking` and the
call waits `wait_s` (default 25 s). Done in time, the call returns the
result; otherwise `{job, state: "running", tail, progress}` and the job
keeps going, for `job_status`, `job_wait` (same result shape once done) and
`job_cancel`. A client `notifications/cancelled` for the starting call or for
a `job_wait` cancels the job: the flag is `Job.cancel`, which build and
erase hand to `exec` as `Sink::Cancellable` (`exec::run` and
`exec::run_split` alike); that child runs in its own process group and on
cancel the group gets SIGTERM (so cargo's children die too), then SIGKILL
after 3 s, and the call returns `Interrupted`. `setup` cannot stop mid-step;
a cancelled setup finishes its current download in the background. With a
`progressToken` in `_meta`, every `Job::progress` (cargo's
`Compiling`/`Finished` lines, each block a flash writes, setup's steps) goes out as
`notifications/progress`, and `job_wait` resends the latest. Jobs live in
memory (the newest 64), so a restart forgets them; shutting down cancels
every running job and detaches every session.

**Watching and shaping.** Monitor tools read the hub with a `Cursor` and a
`Filter` (`level`, `module`, `pattern`, `since: "boot"`). `run` and
`monitor_read` take `expect` (ordered) and `reject` regexes, compiled by
`watch::Watch::script` with `until` as the first expect; `tools::watch`
keeps reading until the last expect matches, a reject matches (a line, a
panic message or an exception kind), `wait_s` runs out or `max_events` is
reached, and cuts the batch right after the deciding event. A rejected
`run`, or one whose expects did not all match, is `isError`. `shape::shape`
strips ANSI, collapses runs of identical lines into one event with `repeat`
(`×N` in the text) and runs of `Flashing` into the last one, stops at
`max_events` or `max_bytes` on a whole event (the returned `cursor` resumes
exactly there), renders `Boot` with its reason and raw `rst:` line and
`Exception` with its kind and address, and adds `source` to every frame of a
panic or exception whose file is in the project: seven numbered lines, the
frame's marked with `>`. The summary lists the boots and their reasons and
says so when the last one was the watchdog, a panic or a brownout, or when
the same reason repeats (a reset loop). Each session remembers its last
cursor, so `monitor_read` with no `since`/`cursor` returns only what is new.

**Joining a session.** `tools::open_session` (behind `monitor_start` and
`run`) takes what it reports from the hub's `Attached`: a new session's
cursor starts at `start`, never at `Cursor::START` (the ring outlives
sessions, so its start may be an older session's output), and so does a
joined session another process opened (the desktop app's monitor, a
terminal's `espx monitor`); the agent's own session keeps its cursor. The
session's root for source snippets is the root of the decoding it has, so
frames from another project's ELF are not matched against this project's
files. `monitor_start` on a joined session resets it through `hub.reset`
when `reset` is true (the default), like `watch::open_board`, but as an
agent reset: `Call::allow(Action::Reset)` first, under the agent's holder,
then the cursor moves to the join. A refused or failed reset does not fail
the call: the session stays joined, the summary says why it was not reset
and the data carries `reset_error`. The reply's `joined` and `reused` are
`Attached.joined`, `reset` says whether the board was reset, and `elf` is
the binary the session decodes with; the summary names that binary, says
when it is another build than the project's, and says frames stay
unresolved when the session took no binary (a server older than wire
version 5). `run` opens without a reset and reads from `hub.end` taken
before its flash, whose `Reacquire` gives the session the project's ELF,
so it needs none of this.

**Needing a person.** When cargo-espflash cannot talk to the bootloader
(`recover::connection_failed` on its output) the flash is retried once at
`recover::RETRY_BAUD`; if that fails too, or the board is not on the bus at
all (`BoardNotAttached`, no port, `Serial port not found`), the result
carries `needs_human: {action: download_mode | replug, message}` from
`recover::diagnose`. Nothing else asks for a person. A port another
program holds open is neither: espflash then prints `Failed to open serial
port` and `Error while connecting to device` above `Device or resource busy`
(`tests/fixtures/flash-busy-c6.txt`), so `recover::port_busy` keeps that
output from counting as a silent bootloader (no retry) or a missing board
(no replug), and the MCP server reports it as `recover::busy_port`'s
`BoardUnreachable` naming the port, the same message the desktop's Run
shows when it cannot attach. The retry is
`recover::flash_with_retry(baud, before_retry, attempt)`, which the MCP
server, the desktop app's Run and Flash, and the CLI share: `attempt` flashes at the baud it is
given and collects espflash's lines, `before_retry` may refuse the second
try (a cancelled job), and `Flashed::needs_human` is the diagnosis
(`None` on success or `Interrupted`). The CLI's form is
`watch::flash_retrying(hub, board, project, options, sink, retrying,
needs)`, `hub.flash` through the retry with each line to `sink`, a call to
`retrying` before the second try and the diagnosis left in `needs`;
`watch::flash_and_open` uses it, so `espx run`, `flash --monitor` and plain
`espx flash` (not `-i`, which lets espflash talk to the terminal) retry
once at 115200 and, when only a person can help, print
`output::needs_human`'s `needs a person:` line on stderr above the error;
`flash` and `run` diagnose a board that does not resolve (`BoardNotAttached`,
no board at all) the same way before they build. The MCP server also writes it into the
call's audit entry, which is how the desktop app learns that an agent's
flash needs a person.

**AGENTS.md and context.** `scaffold::create` writes `AGENTS.md` after
`README.md` and `espx.toml`: `context::markdown` of `context::gather`, which
reads the project, the catalog board (`--board`, else the `Board: \`id\``
line in AGENTS.md or README.md), the bound board id from espx.toml, the
esp-rs crates from Cargo.lock (or the requirements in Cargo.toml before the
first build), the esp-hal features, and the link to the esp-hal examples at the
release Cargo.lock pins (`Context.examples`; before the first build the
markdown says to build first). `espx context` and the `context` tool print
the same markdown plus attached boards (`attached: Some(..)`); the tool adds
open sessions.

**MCP clients.** `core::clients` knows the five clients espx can be added
to. `Machine::current()` is where to look: the home and config directories,
`CLAUDE_CONFIG_DIR` and `CODEX_HOME`, `/Applications`, and a search path of
`PATH` plus the usual user and Homebrew bin directories, because a GUI app
gets a minimal `PATH`. `clients::state(machine, client, scope)` says whether
the client is installed (its CLI found for Claude Code and Codex; its data
directory, app bundle or launcher for the apps) and reads espx's entry from
the file the client itself treats as the truth: `~/.claude.json` (user
`mcpServers`; in a `Scope::Project`, also `projects[<dir>]` and the
project's `.mcp.json`), `~/.codex/config.toml` (`[mcp_servers.espx]`),
`~/.cursor/mcp.json`, VS Code's user `Code/User/mcp.json` (or the project's
`.vscode/mcp.json`, key `servers`) and Claude Desktop's
`claude_desktop_config.json`. A file that does not parse is the state's
`problem`, never a crash. `connect` and `disconnect` return a `Change`:
for Claude Code and Codex a `Command` for their own CLI (`claude mcp add
--scope user espx -- <espx> mcp` in `Scope::User`, the same without `--scope user` in
the project's directory for `Scope::Project`; `codex mcp add`/`remove`),
because espx never edits files those CLIs own; for the JSON clients a `File`
with espx's entry merged in or removed and every other key kept in order;
`Unchanged` when there is nothing to remove. `apply` runs the command
through `exec::capture` (the user's environment, `PATH` led by the program's
own directory so an npm-installed CLI finds `node`) or writes the file
staged as `<file>.new` and renamed. `Machine::espx()` finds the CLI binary
a client should start: `~/.espx/bin/espx`, then beside the running
executable, then the search path, else `Error::EspxNotFound`. The unit
tests lay the `clients-*` fixtures out under a scratch `Machine` with fake
`claude` and `codex` scripts, so they touch nothing real. `clients.rs` is
the one module that spells the `claude` and `codex` CLIs' flags, and is
their `FLAG_OWNERS` entry; it spells them long (`--scope`), so tidy sees a
`claude` flag written anywhere else.

`espx mcp install --client <c>` (`ops/mcp.rs`) is `clients::connect` with
the running binary and `Scope::Project(cwd)`: it prints the `claude mcp add
espx -- <exe> mcp` or `codex mcp add ..` line and never runs it, and writes
a JSON client's file through `clients::apply` unless `--print`.

**The audit log.** `audit::record(&Entry)` appends one JSON line to
`~/.espx/agent.log`: `{ts, client, tool, args, board?, project?, outcome,
detail?, denied?, needs_human?, ms}`, `outcome` being `ok`, `denied` (a
`PolicyDenied`) or `failed`, with the `ErrorReport` as `detail`. `board` and
`project` are what `Call::target` resolved (the board id and the project
directory whose policy was checked), `denied` is the refused
`config::Action` (from `Error::PolicyDenied`, so the entry says what to allow
without parsing the message), and `needs_human` is a failed flash's
`recover::NeedsHuman`, copied from the reply. `audit::Call::start(client, tool, args)` stamps
and times a call and `finish(&result)` makes the entry. A call whose tool
returned a failed reply rather than an error (a failed build or flash, which
the agent reads as `isError: true`) is recorded through `Call::failed` with
the reply's own `error` report: its `code` (`build_failed`,
`board_unreachable`, ..) and the reply's summary as the message; a failed
reply without one (a cancelled job, a rejected `run`) is `command_failed`.
Each line is one
`write_all` on an `O_APPEND` file, so concurrent writers interleave whole
lines. `audit::read(tail)` skips lines that do not parse (a torn write) and
returns the last `tail` entries. `espx log [--json] [--tail N]` prints them;
`--json` is one pretty document like the other data commands.

**Environment.** `env::get()` builds one environment per process, memoized in
a `OnceLock`: ours, or the result of sourcing `~/.espx/export-esp.sh` in a
throwaway bash when that file exists (`env -0`, the file passed as `$1`, never
interpolated; `BASH_FUNC_*` skipped), then `RUSTUP_TOOLCHAIN` removed,
`~/.espx/bin` prepended to `PATH`, and `paths::fallback_bins()` (cargo's bin
folder, `CARGO_HOME/bin` or `~/.cargo/bin`, then `/opt/homebrew/bin` and
`/usr/local/bin`) appended when `PATH` lacks them. An app opened from the
Finder or the Dock gets launchd's `PATH` (`/usr/bin:/bin:/usr/sbin:/sbin`),
which has no rustup or cargo, so without them the installed app reported
Rust missing; a terminal's `PATH` keeps its own order, the fallbacks go last. cargo and rustup get this environment;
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
flash-mapped ranges (`memory::flash_windows`: the flash windows of every
chip with that Rust target, from the same table the memory inspector uses,
so the two never disagree) except `.stack` (esp-hal's linker gives the stack all the
DRAM that is left). `app_partition` follows espflash 4.5's rules: the
`partition_table` in `[idf_format_args]`/`[idf]` of `espflash.toml` (CSV or
`.bin`, `target_app_partition` or `factory` or the first app), else the
default table's factory partition: the flash size (`[flash] size`, else the
board's when the caller knows it, else an assumed 4 MB) minus `0x10000`,
capped at 16,000 KiB, with `Size.partition_basis` saying which (see The app
partition). `Event::Size` is emitted, and an image larger than the partition
fails with `Error::ImageTooLarge` before anything is flashed. `flash` and `run` build through `ops::build::checked` first when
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
failure does not say how to get it. Targets and `rust-src` belong to
`rustup::RISCV_TOOLCHAIN`, `stable`, the channel esp-generate writes for
RISC-V projects: every target and component list, add and remove passes
`--toolchain stable`, because without it rustup uses whatever the working
directory's `rust-toolchain.toml` pins (a doctor run inside a project or a
repository on another channel listed that toolchain's targets). A toolchain
named that way is installed on demand by rustup, so the list calls first
check `rustup toolchain list` and report nothing installed when `stable` is
missing, which keeps `doctor` offline; `setup`'s adds then install it. `doctor` shows espup, the `esp` toolchain
and the export file as optional rows: dim when absent, never red.

**Tools.** `tools::Tool` knows each tool's name, path (`~/.espx/bin/<name>`)
and installed version (`--version`, second word). `Tool::CORE` is installed
by every `setup`, espup only for Xtensa chips, and probe-rs (`Tool::ProbeRs`,
0.32.0) on demand: `espx setup --probe` (the desktop's Install probe-rs, on
the Toolchain page under Memory and pins), then kept up to date by later
setups once the mirror lists it; doctor shows it as an optional row, and
`espx uninstall --probe` removes it. `setup` reads
`/v1/tools.txt?target=<triple>`, compares, and replaces only what differs.
Every command that spawns a tool calls `tools::ensure` first so a missing tool
fails with `ToolMissing` before anything runs. `fetch::fetch_binary` is the
one download path for tools and self-update: curl, SHA-256 with `sha2`,
`tar`, copy to `<dest>.new`, chmod, rename. A checksum mismatch is fatal, no
override flag. Never skip that step or make a mismatch non-fatal.

**Updates.** One host serves both: `fetch::base_url` (espx.dev,
`ESPX_BASE_URL`) answers espx's own releases at `/v1/latest`, and
`fetch::tools_url` (`ESPX_TOOLS_URL`, else the base URL) the tool mirror at
`/v1/tools`. espx 0.1.1 and older read their tools from esparc.arc1.io, the
mirror of the project espx was imported from; that host has to keep
answering `/v1/tools` until those versions are gone, and its `/v1/latest`
is esparc, so never point self-update at it. `update.rs` talks to both through `curl` (via `exec`),
not an HTTP crate, and reads the `.txt` endpoints, which are flat `key=value`
like the update cache, so there is no JSON parser in the CLI. If you add a
field to the API, add it to both the server's response and `manifest.rs`.

The CLI and the app are two `update::Product`s on one version line.
`update::check(product)` asks `/v1/latest.txt?product=<cli|desktop>&target=
<triple>&current=<version>`; the server answers with the newest release that
is not yanked, and `available` is a strict `is_newer`, so an update never
downgrades. `update::download` is shared: curl the file the answer names,
check its sha256, curl its `signature_url` (`<file>.minisig`), and verify it
with `signature::verify` against `signature::PUBLIC_KEY`, the release key
compiled into the core. The trusted comment must be exactly `espx <version>
<file>`, so a validly signed file from another release, or another file of
the same one, is refused (`SignatureInvalid`); a release without a
signature is refused too (`SignatureMissing`). The key is the only proof of
origin, because the app is ad-hoc signed and has no Team ID. The tests sign
fixtures under `tests/fixtures/release/` with a throwaway key whose public
half is `test-key.pub`, serve them through `file://` URLs (curl reads them),
and never touch the release key.

`espx update` replaces the running binary (`fetch::install`, staged and
renamed) unless `update::updatable` refuses: an `espx` inside an `.app`
(`bundle::app_of`, which `~/.espx/bin/espx` resolves to once the app has
linked its CLI there) is `ManagedByApp`, because the app updates it, and one
in cargo's bin folder (`CARGO_HOME/bin`, else `~/.cargo/bin`) is
`ManagedByCargo`. `--check` still reports. The daily check runs as a
detached `espx update --check --quiet` child and only writes
`~/.espx/update-check`, including a `tool.<name>=<version>` line per
mirrored tool; it is not spawned, and no notice is printed, for an `espx`
that cannot update itself. The notice printed on later runs, and doctor's
outdated rows, come from that file, never from the network. `main.rs` skips
the announce for `Command::Update` (so the child cannot respawn itself) and
`Command::Doctor` (it prints its own). `check(Product::Desktop)` writes no
cache; the app keeps its own schedule. For the same reason `espx uninstall
--self` never deletes a file inside an app bundle: for the app's CLI it
removes the `~/.espx/bin/espx` link, and the copy goes with the app.

**Windows.** x86_64 MSVC: the same crates, no extra dependency
of espx's own and no `unsafe`. What differs lives in the module that owns it:

- `exec.rs`: there are no process groups, so a cancelled child is killed with
  its tree by `taskkill /T /F`, and the guard around probe-rs is a hidden
  PowerShell that holds handles of both processes (so a reused pid is never
  killed) and kills the child when the parent is gone. A child killed by
  Ctrl+C exits with 0xC000013A, which `exit_code` reads as `Interrupted`.
  `hide_console_windows` (the desktop app and the MCP server call it) spawns
  every child without a console window.
- `monitor.rs`: `usbser.sys`, the driver of native USB, sends a change of RTS
  only with the next write of DTR, so `request_to_send` writes DTR again after
  each RTS change; without it a reset silently does nothing (seen on a C6).
  A port another program holds is `NoDevice` with "Access is denied", so it
  is retried like a busy port; on a Windows in another language it is not.
- `fetch.rs`: a running `.exe` can be renamed but not replaced or deleted.
  `install` moves it aside as `<name>.espx-old-<pid>` and the next install
  sweeps those up; `remove_program` moves it to the temp folder and deletes it
  once this process exits.
- `paths.rs`: `canonicalize` gives `\\?\D:\..` paths that no other tool's
  paths start with, so every canonical path goes through `paths::canonical`.
- `env.rs`: PATH is `;`-separated and its name may be `Path`. espup writes
  `export-esp.ps1` and sets the user's environment itself; espx reads the
  file's assignments and never runs it. `curl` and `tar` are Windows' own:
  std searches System32 before PATH, and Git's `tar` cannot read `C:` paths.
- MCP clients installed by npm are `.cmd` files, which `program_in` finds.
- The main thread has 1 MB of stack on Windows and clap's debug build needs
  more, so `.cargo/config.toml` links with 8 MB. It also links the C runtime
  statically, so the executables need no Visual C++ runtime.
- The desktop app draws its own title bar (`ui::TitleBar`): gpui hides the
  system's when the titlebar is transparent. A `WindowControlArea::Drag`
  takes the clicks of everything inside it there, so only the empty part of
  the title bar is one; `ui::drag_area` is the macOS strip. Shortcuts are
  `primary!("k")`, Cmd on macOS and Ctrl elsewhere.

The app on Windows is a folder, `espx-desktop.exe`, `espx.exe` and
`espx-app.txt` (`bundle::MARKER`, which tells an installed folder from
`target/`). `scripts/bundle-desktop-windows --cli <espx.exe> --out <dir>` zips
it as `espx-<version>-windows-x64.zip` with `espx/` at its root, and
espx.dev's `install.ps1` puts the CLI in `~/.espx/bin`,
on the user's PATH (kept `REG_EXPAND_SZ`), and the folder in
`%LOCALAPPDATA%\Programs\espx` with a Start menu entry. `bundle::install`
unpacks an update with Windows' `tar` beside the running files and replaces
each through `fetch::install`; `bundle::relaunch` is a hidden PowerShell that
waits for this process. The app never links its CLI on Windows (a symlink
needs a privilege there), so `CliLink` is `Unavailable` and agents connect to
the `espx.exe` beside the app. The executables are not code-signed, so
SmartScreen warns about a fresh download.

`espup` 0.17 writes the user's `Path` back as a plain `REG_SZ`, so a `%VAR%`
in it stops expanding; that is espup's, and espx does not touch the registry.
espx.dev's mirror lists the Windows tools at the pinned versions, so `espx
setup` works on Windows. `scripts/release` publishes the Windows CLI and app
with the rest, from the release workflow's artifacts; releases after 0.2.0
have them.
The e2e suite passes on Windows with a C6; run it without `CARGO_TARGET_DIR`,
which moves its projects' builds away. Git Bash runs `scripts/check`.

**Releases and the mirror.** `scripts/release` publishes a release from the
maintainer's Apple silicon Mac to the R2 bucket `espx-releases`, which the
espx.dev Worker serves: `releases/<version>/<file>` and `<file>.minisig`
beside it, the indexes `cli.json` and `desktop.json`, and `changelog.md`.
One version covers both products, `[workspace.package] version`, tagged
`v<version>`. The files are `espx-<version>-<target>.tar.gz` for the four
CLI targets (`espx`, or `espx.exe` for Windows, alone at the archive root),
`espx-<version>-macos-arm64.zip` and `.dmg` for the app on macOS, which
`scripts/bundle-desktop` builds around the CLI of the same commit, and
`espx-<version>-windows-x64.zip`, which the release workflow builds with
`scripts/bundle-desktop-windows`. Each file
is signed with minisign under the trusted comment `espx <version> <file>`,
exactly, and clients check that comment as well as the signature and the
sha256, so an older signed file cannot be passed off as this one. The secret
key is `~/.espx-release/minisign.key` (key id DC7D2A30607CC7E8; the public
key is beside it and compiled into the core); its password is the Keychain
item `espx-release-minisign` of account `espx-release`, piped into minisign
for each file and never printed. The key never leaves that folder.

CHANGELOG.md is what espx.dev's /changelog renders as a timeline, so each
release keeps one shape: the `## <version> (<date>) <products>` heading
(written by the script from `## Unreleased`), a `### ` title, a one-paragraph
summary, an optional `![alt](/changelog/<version>-light.webp)` screenshot,
then the groups it needs (`#### Added`, `#### Changed`, `#### Breaking`,
`#### Deprecated`, `#### Fixed`), each a list of short items
that may link a doc on espx.dev by its root-relative path (`/docs/cli/monitor`).

`scripts/release <version> [--only cli|desktop]` runs these steps, and
stops at the first failure:

1. Checks: an Apple silicon Mac; minisign, the key and its Keychain item; gh
   and wrangler logged in (wrangler through `npx --yes wrangler@4.156.1`,
   or `ESPX_RELEASE_WRANGLER`); on main, clean and equal to origin/main;
   notes under `## Unreleased` in CHANGELOG.md, or a `## <version>` heading
   already; a version no older than the workspace's and newer than every
   release, yanked ones too, in each product's index on R2 (an index that
   does not exist yet means nothing is published, so the current version
   may ship); and `scripts/check`.
2. Sets the version in `Cargo.toml` and through `cargo update --workspace
   --offline` in `Cargo.lock`, unless it already is that version; turns
   `## Unreleased` into `## <version> (<date>) <products>` under a fresh,
   empty `## Unreleased`; commits `Release <version>`, tags `v<version>` and
   pushes main and the tag in one atomic push (the pre-push hook runs the
   gate again).
3. The tag starts `.github/workflows/release.yml`, which checks the tag
   against the workspace version and Cargo.lock, then builds, tests, strips
   and packs each CLI target, and bundles the Windows app. The script finds
   that run, `gh run watch`es it, downloads the tarballs and the Windows app's
   zip and checks that the macOS `espx` reports the version.
4. Unless `--only cli`: `scripts/bundle-desktop --cli <that espx> --out
   <work dir>`.
5. Signs every file and verifies each signature and its trusted comment
   with the public key.
6. `scripts/release-index.mjs add` merges the release into the index read
   from R2 (refusing a version the index has), then the script uploads the
   files and signatures, the indexes and last CHANGELOG.md as `changelog.md`,
   so an index never names a file that is not there. Files never change once
   uploaded: a release file already in the bucket is skipped when it is
   byte for byte the same and refused otherwise.
7. For every file, `/v1/latest.txt?product=..&target=..&format=..` must name
   the version, the file and its sha256 (retried for three minutes while the
   Worker's 60 s cache catches up), and the file it points to is downloaded
   and its signature verified.

A run that failed after the push can be run again with the same version: a
tag on HEAD and a dated heading are taken as they are. `--only` publishes
one product and names only it in the heading. The work files stay in the
temporary folder the script names. `--dry-run` runs every check, including
`scripts/check` and reading the indexes, and prints what it would do.

`--staging` is a rehearsal under the `staging/` prefix, verified against
`https://www.espx.dev/staging` (`ESPX_RELEASE_BASE_URL` points it at a Worker
preview). It never commits, tags or pushes and does not need main. The
workflow cannot run before it is on the default branch, so staging builds
the aarch64-apple-darwin CLI and the app here, in a temporary git worktree
of HEAD whose version and changelog heading are set to the rehearsed
version (a 0.1.0 tree can rehearse 0.1.1, and its binaries say 0.1.1),
sharing `CARGO_TARGET_DIR` (the tree's `target/` by default), and publishes
that CLI target and the app. Every staging key it writes is appended to
`~/.espx-release/staging-keys`; `scripts/release --staging --clean` deletes
those and every key the staging indexes name, and refuses any key outside
`staging/`.

Yanking a release is an edit of its index: fetch `cli.json` or
`desktop.json` with `wrangler r2 object get espx-releases/<index> --remote`,
set the release's `"yanked": true`, and put it back with `--content-type
application/json`. The Worker then never offers it as the latest; its files
stay, and the fix ships as a new version.

Deprecating a release is the same kind of edit, for a release that still
works but should not be used: it stays installable and pinnable, and the
Worker carries the reason as `deprecated` (`current_deprecated` in an answer
whose `current` is deprecated), install.sh warns, and espx.dev's release page
and changelog mark it. `scripts/release-index.mjs deprecate <index.json>
<product> <version> <reason> <out.json>` sets the release's `"deprecated"` to
the reason, one sentence that says why and what to do, and refuses a version
the index does not have and a release with no newer one that is not yanked,
so it can only run once the replacement is published. Do it for both
products' indexes. espx 0.1.0 and 0.1.1 read their tools from
esparc.arc1.io (see Updates), so once the release after 0.1.1 is published
both are deprecated with this reason:

```sh
w="npx --yes wrangler@4.156.1"
reason="It downloads its tools from esparc.arc1.io. Update to the latest release."
for product in cli desktop; do
  $w r2 object get "espx-releases/$product.json" --remote --file "$product.json"
  cp "$product.json" "$product.deprecated.json"
  for version in 0.1.0 0.1.1; do
    node scripts/release-index.mjs deprecate "$product.deprecated.json" "$product" \
      "$version" "$reason" "$product.deprecated.json"
  done
  $w r2 object put "espx-releases/$product.json" --remote \
    --file "$product.deprecated.json" --content-type application/json
done
```

Then `/v1/releases/<version>.txt?product=<product>` has a `deprecated=` line
(the Worker caches for 60 s), and `/v1/latest.txt?current=0.1.1` a
`current_deprecated=` line.

The tool mirror lives in the same bucket: `tools/<tool>/<version>/<file>`,
a `tar.gz` holding the one binary, and `tools.json`, each tool at the one
version espx pins (version, upstream, artifacts by target: file, sha256,
size), which the Worker serves as `/v1/tools[.txt]?target=` and
`/v1/download/tools/...`. Tool versions are pinned in that index, so
bumping a tool is a run of `scripts/mirror-tools <tool>=<version>`, not an
espx release. It runs from the maintainer's Mac like `scripts/release`
(wrangler logged in, the same pinned wrangler), and for each tool named:
downloads the upstream release for the four targets (espflash and
cargo-espflash ship `.zip` files, esp-generate and espup bare binaries,
probe-rs a `.tar.xz`, or for Windows a `.zip`, with the binary in a folder beside cargo-flash and
cargo-embed, checked against its `.sha256`), strips the Linux builds' debug
info with rustup's `llvm-strip` (`rustup component add llvm-tools`; most of
probe-rs's 143 MB is debug info) and never the macOS one, whose code
signature that would break, packs the binary alone, uploads the archives,
then the merged `tools.json`, and checks `/v1/tools.txt` and each archive
on espx.dev (three minutes for the Worker's 60 s cache). The other tools in
the index are left as they are, a tool already published at that version is
skipped, and an archive already in the bucket with other bytes is refused,
so a published checksum never changes. Packing is reproducible (the binary
alone in a ustar archive, owner root, a fixed 2000-01-01 time, no extended
attributes, gzip without a timestamp), so a run that failed after some
uploads can be run again: it finds the same bytes in the bucket and goes
on. `--from <mirror>` copies every tool another mirror's `/v1/tools.txt`
lists byte for byte, each archive checked against that mirror's sha256 and
size, and never replaces a newer published version with an older one; that
is how the archives came over from esparc.arc1.io. `--staging` writes the
`staging/` keys, each one recorded in `~/.espx-release/staging-keys` so
`scripts/release --staging --clean` deletes them, and `--dry-run` uploads
nothing. The archives are checked by sha256 over HTTPS, not signed.
`fetch::target_triple` lists the four targets the mirror ships (no Intel
mac).

**The memory inspector's data.** `core::memory` is the map: one `Region`
table per chip id (not per Rust target, because the C6 and H2 share
`riscv32imac` and differ in RAM), transcribed from esp-hal 1.1.2's
`ld/<chip>/memory.x`, each region with the address windows it is reached
through (the S3's IRAM and DRAM are one SRAM seen twice, so they are one
region) and its usable size. `footprint::parse` places every allocated
section with a size in the region whose window holds its address: flash
counts every section with file contents, so `.data`, `.rwtext` and `.trap`
count in flash as their initial values and in RAM as themselves; RAM and RTC
count what lives there except `.stack`, which esp-hal sizes to all the DRAM
left and which `RegionUse.stack` reports instead ("the rest goes to the
stack"). Sections named `*_dummy` are the linker's reservations of the other
alias of a shared SRAM (`.rwdata_dummy` on the S3 holds DRAM back for
`.rwtext`'s IRAM) and count nowhere; `size::measure` skips them too, and a
test holds the footprint's flash and RAM totals equal to `size::measure` on
every ELF fixture, so the map never disagrees with `ImageTooLarge`. Symbols
come from the ELF's symbol table (functions, objects, and sized untyped ones
by their section's flags), demangled with `addr2line::demangle_auto`; aliases
at one address count once. A symbol's crate is the first path segment of its
demangled name, after `<`, `&`, `mut `, `dyn ` and the like; a method on a
primitive type belongs to the trait's crate (`<&str as core::fmt::Debug>::fmt`
is core's, by the orphan rule) or, inherent, to core (`<char>::escape_debug_ext`);
a name without a path (`main`, `esp_app_desc`, C and assembler symbols) has
none and shows as Other. A section's `unattributed` bytes are what no symbol covers (padding,
literals).

`footprint::of_project` is the one flow every interface uses: the project's
chip (`UnknownProjectChip` when its target and Cargo.toml name none), its
release binary (`NotBuilt`), then `read`. `Footprint::narrow(&Query)` keeps
the regions and sections whole and narrows the crates and symbols: to a
region by name, case-insensitively (`UnknownRegion` lists the chip's), to a
section, to a crate (`Other` is the symbols without one; `UnknownCrate`
lists the firmware's), then to the `top` biggest of each. A region's crates
are tallied from its symbols, so flash counts the RAM symbols whose initial
values it holds, exactly as `crates` does. `sections_in(region)` is what a
region's bar is split into: every loaded section for flash, the region's own
sections but the stack otherwise. `espx memory size [--region] [--crate]
[--top N] [--json]` prints that narrowed footprint (`--json`: the
`Footprint` document, every region and section, `top` crates and symbols);
the MCP `memory_map` tool returns it under `footprint`, `top` 20 by default
and at most 200 so a reply never carries thousands of mangled names, with a
summary of each region's use, the five biggest crates in the region asked
for (flash by default) and the five biggest symbols. Neither needs a board.

The firmware on a board is named by its app descriptor. esp-hal's
`esp_app_desc!()` leaves `app_elf_sha256` zero in the ELF, but espflash
writes the SHA-256 of the ELF file into it when it builds the image, so the
board's descriptor equals `sha256` of the project's ELF exactly when the board
runs that build (`memtest-c6.elf` and `flash-c6-app-head.bin` are such a
pair). `image::identify` says `CurrentBuild` then, `OtherBuild` when only the
project name matches (or the hash is zero), `Other` for another project and
`NoDescriptor` when the app partition holds no image or no descriptor; it
never guesses older or newer. The descriptor's time and date are when
esp-bootloader-esp-idf was compiled, not the app, so they are shown only as
the descriptor's. Header byte 3 holds the flash size, which espflash sets for
the board it flashes, so two images of one ELF differ there.

Reading the board's flash is `espflash::read_flash` (`espflash read-flash
--non-interactive --port <p> <address> <size> <file>`), which needs a file,
so `read_flash_bytes` reads into a temp file named for the process and a
counter and removes it on every path. read-flash connects, prints board-info
(whose `Flash size:` line `flash_bytes` turns into bytes) and resets the board
when it is done, about 1.2 to 1.7 s, mostly connecting. A read past the end of
the flash fails after about 4 s with espflash's misleading `Error while
connecting to device` (`read-flash-past-end-c6.txt`); `check_range` refuses a
zero length or one past 16 MB before espflash runs, and a failed read whose
output names a flash size it runs past is `Error::FlashRange` instead of
`BoardUnreachable`. `image::read_board` reads 0x8000 to the end of the app
head at 0x10000 in one call (the table and the usual app's first 4 KB), and
the app head again from the table's app partition only when that is
elsewhere; it returns a `FlashRead` of raw chunks, and `FlashRead::flash`
identifies it against a project's `build_of` (its name and the sha256 of its
release ELF, empty when it is not built, which makes the best answer
`OtherBuild`). Interfaces wrap these reads in `hub.borrow`, one borrow per
inspection, so an open monitor pauses once and picks up the new boot.
`Project.name` is the first `[[bin]] name` and the descriptor's project is
the package name; esp-generate makes them the same, and a project where they
differ gets `Other` where `OtherBuild` would be right.

`espx memory partitions` reads only the table (0xC00 bytes), `espx memory
firmware [--dir]` does `read_board` and identifies it against the directory's
project when it is one (`--json`: the `BoardFlash`), and `espx memory dump
<address> <length> [-o file]` prints `image::hex_lines` or reads straight
into the file. Each resolves its board through `config::resolve_board` and
borrows it through `Handle::connect`, so a running app or monitor serves the
read. The MCP server's `board_firmware` (direct, `Changes`, no policy check,
like `board_info`) returns the `BoardFlash` with a summary of the identity
and the partitions; `flash_read` is a job (a long read into a file can take
a while) that returns at most 4096 bytes as hex, with the hex dump as its
body, or writes any length to `path`, with its sha256. Both say the read
reset the board. Address and length are numbers or strings in decimal or
`0x` hex (`params::Number`, `image::parse_number`), as on the command line.

**The app partition.** espflash writes a partition table with every image:
the one espflash.toml names, else its default table sized for the flash it
detects (the C6 here has an 8 MB flash, and espflash reports `App/part.
size: 98,256/8,323,072`, the flash less `0x10000`). So the table a board
holds now is not what the next flash is measured against, and espx never
takes the partition from it; the flash size is what counts.
`size::flash_config` reads what the project's espflash.toml says
(`FlashConfig`), and `FlashConfig::partition(board_flash)` is the one
decision the CLI, the MCP server and the app make: a partition table in
espflash.toml (`PartitionBasis::ProjectTable`), else its `[flash] size`
(`ProjectFlash`), else the board's flash size when the caller knows it
(`BoardFlash`), else the default table of a 4 MB flash
(`size::ASSUMED_FLASH`, `Assumed`). `size::app_partition(dir, board_flash)`
is both in one call. `Size.partition_basis` and the flash
`RegionUse.basis` carry the basis beside the number, so every interface
says what it measured against (`PartitionBasis::describe` in the CLI and
the MCP replies, "on an assumed 4 MB flash"; `wording::partition_size` and
`wording::measured_against` in the app).

espx never reads a board to learn its flash size for this: board-info and
read-flash reset the board, and a build must work with nothing attached. A
size is known only once espflash has reported it to this process. The app
takes it from the board's flash read on the Flash tab
(`FlashRead.flash_size`), its board info (`BoardInfo::flash_bytes`) and the
`Flash size:` line of its own Run or Flash (`Flashed::board_flash`, kept
as `RunSession.board_flash`), through `Store::flash_size_of`. A flash's line
counts only when espflash.toml sets no flash size or table and no extra
arguments were passed, because espflash prints the size it was told, not
the one it detected, and a 16 MB setting on an 8 MB board would otherwise
pass images espflash then refuses. The MCP server
remembers what its `board_info`, `board_firmware`, `flash_read`, `flash` and
`run` saw per board for as long as it runs (`Shared::remember_flash`;
`build` and `memory_map` look up the board the project would flash to,
`flash_for`, which never fails a call). The CLI keeps nothing between runs,
so `espx build`, `espx memory size` and the CLI's flash gate use
espflash.toml or the assumption, and say so. A board without a USB serial number
is known by its port path (`BoardId::is_path`), and another board can take
that port, so for it only a reading that the unplug clears counts: the app's
flash read of it (`BoardRead`, dropped on unplug), never its board info or a
session's flash, and the MCP server remembers nothing for it.

`ImageTooLarge` measures against the same partition, the assumption
included. With a known partition it refuses exactly what espflash would.
With nothing known it keeps the 4 MB: refusing early touches no board and
the message says the 4 MB is assumed and to set `[flash] size` in
espflash.toml, while dropping the check would send every oversized image to
espflash. The cost is an image between 3.9 MB and a bigger flash's real
partition refused until the size is known, and on a smaller flash (2 MB
modules exist) an image espflash then refuses itself. The app's Run and
Flash pass the resolved board's known size and its Build the size of the
board `config::resolve_board` picks, when one resolves, so a board read
once in the app no longer has its builds measured against 4 MB. The
Firmware tab applies the partition at render (`Built::partition` with the
aimed board's `flash_size_of`, then `RegionUse::against`), not when it
reads the ELF, so reading the board, its board info or a Run or Flash
changes the bar at once; the note under the flash bar says what it is
measured against. The Flash tab shows the board's real table.

`core::gpio` decodes a read of the IO_MUX and GPIO blocks
(`GpioMap::spans`: on the C6 one span, `0x60090000` for 1396 words, because
GPIO sits on the page right after IO_MUX and one read over the reserved
hole between them works; on the S3 two, IO_MUX at `0x60009000` for 50 words
and GPIO at `0x60004000` for 390, because other peripherals lie between
them and are never read) into a `PinState` per GPIO that exists
(`GpioMap::exists`: the S3 has no GPIO22 to 25). A pin's
label is a fixed use (USB D-/D+, the flash pins), else its IO_MUX function
when `MCU_SEL` is not GPIO and the table names it, else the GPIO matrix's
output signal, else the first input signal routed from it (an input's
`FUNCn_IN_SEL_CFG` word routes it when its SEL bit, bit 7 on the C6, is set,
and names the pin in IN_SEL, bits 0 to 5; bit 6 inverts it), each through
`friendly` (`U0TXD` is UART0 TX). The C6's function-0 defaults that a reset
leaves on the pads (SDIO, the JTAG MT pins) are left out of the table, so an
unused pin does not read as SDIO; UART0 stays, because the ROM uses it.
The S3's map is transcribed from its PAC (`esp32s3` 0.35.2: a 9-bit
`OUT_SEL` with 256 meaning the GPIO OUT register, `OEN_SEL` at bit 10, 256
input signals, `IN_SEL` bits 0 to 5 with SEL at bit 7) and esp-hal's
metadata (`esp-metadata-generated` 0.4.0), checked by hand on an
S3-DevKitC-1 (an output on GPIO4 driven and toggling, GPIO0 an input with
its pull-up, USB D-/D+ on 19 and 20, UART0 on 43 and 44, the flash and PSRAM
pins, GPIO22 to 25 absent; no fixture yet): the JTAG MT pins, the SPI flash function-0 names and the octal
clock pins 47 and 48 are left out of its function table for the same reason
as on the C6, and GPIO26 to 32 are fixed as the PSRAM and flash pins.

`boards::Board.headers` lists each header pin in physical order with its
printed label and `PinRole` (`Gpio(n)`, `Power`, `Ground`, `Other`): J1 and
J3 of the C6-DevKitC-1 (v1.2 page) and the S3-DevKitC-1 (v1.0 and v1.1 have
the same headers), and the XIAO ESP32C6's two rows seen from the front with
USB up (left D0 to D6, right 5V, GND, 3V3, D10 to D7; the wiki's table gives
the GPIOs, the order is the XIAO form factor's). A test checks every GPIO a
header names exists on its chip.

**The probe session.** `core::probe` drives `probe-rs dap-server` over
stdio, a long-lived session rather than one CLI call per read: `Session::open`
spawns it through `exec::spawn_guarded`, then `initialize`, `attach {chip,
probe, coreConfigs: [{coreIndex: 0}]}` (no `programBinary`: reads need no
ELF) and `configurationDone`, each a `Content-Length` framed JSON request
whose answer is read on a thread into a channel and waited for with a
deadline (`OPEN_DEADLINE`, 1.2 s, for the three; `READ_DEADLINE`, 1 s, for
one tick of spans; `CLOSE_DEADLINE`, 0.3 s, for `disconnect` and again for
the exit); a missed deadline kills the process group and is
`Error::ProbeTimeout`, and probe-rs exiting is `ProbeFailed` with its last
stderr line. `readMemory` answers in base64 (`probe::base64`, hand-rolled).
Attach neither resets nor halts the core ("Core is running"): on the C6 an
open and first read takes about 0.4 s, and a tick of COUNTER and the 5.5 KB
GPIO span 0.18 s, with the CPU running throughout. On the ESP32-S3 (Xtensa)
every read stalls the CPU instead (`Chip::reads_pause`), measured on an
S3-DevKitC-1 with a spin counter per 20 ms window in its firmware: about
2 ms of lost CPU time for a 4-byte read, about 19 ms for 1 KiB of RAM and
about 71 ms for its two GPIO spans (1.76 KB), so the pins at 4 Hz take about
28% of the CPU; an open and first read takes about 0.6 s and a tick about
0.25 s. The firmware keeps running between reads and its timers keep time. The probe is the native USB port, `probe::selector`
(`303a:1001:<serial>`); a bridge port has none and is `ProbeNotFound`
before anything runs. probe-rs's failures arrive as the attach response's
`body.error.variables.response_message`, which `probe::error` reads the same
way as the CLI's `Error:`/`Caused by:` output: exclusive access is
`ProbeBusy`, an unknown target `ProbeUnsupported`, a selector that opens no
device or no probe at all `ProbeNotFound`, anything else `ProbeFailed` with
its first and last cause (`tests/fixtures/probe-dap-*.txt`,
`probe-error-*.txt`). A chip without a USB-JTAG (`Chip.usb_jtag`: the
ESP32, S2 and C2) is `ProbeUnsupported` before probe-rs starts, and probe-rs
missing is `ProbeMissing` (`espx setup --probe`). `probe::check` refuses a
span that is not word-aligned, not inside one RAM or RTC window
(`memory::readable`) or one of the chip's GPIO spans, or a tick of more than
`MAX_READ` (16 KiB), as `MemoryRange`: probe-rs reads address 0x10 without
complaint and returns zeros, and a read of a register with side effects
(a UART FIFO) would change the board.

`exec::spawn_guarded` exists because `dap-server` exits neither on stdin
EOF nor when it is idle, attached or not: a crashed espx would leave it
holding the debug port and polling the core. It runs the program under `sh
-c GUARD <pid> program args`, whose background watcher polls the parent pid
once a second and kills the child with SIGKILL when the parent is gone; the
child keeps the real stdin through fd 3, because POSIX gives an
asynchronous command `/dev/null`. The child runs in its own process group,
which `Group::kill` and `Piped::finish` kill whole; `finish` (and dropping a
`Piped`) then waits up to 2 s until no process of the group is left, so a
probe-rs killed in the middle of a read (`ProbeTimeout`) has exited before
the probe turn ends and the gate lets a flash or a reset in.

The hub owns the sessions (`Hub::probe(board, chip, spans, holder)`,
`Handle::probe`, the wire's `probe`), so a client never holds probe-rs
itself and a client that dies leaks nothing: one `probing::Session` per
board, opened on the first read for that chip (a read for another chip
reopens it), and closed by a watcher thread after `IDLE` (3 s) without a
read, so a reader that stops reading lets go of the probe, while reads
at 1 Hz or 4 Hz keep it open. `Hub::probing(board)` says whether a session is open. The
reader thread is never paused for a probe: JTAG and the serial port are
different USB interfaces.

**The probe gate.** A probe-rs read in flight while espflash reset the C6
into its bootloader hung both and wedged the chip's debug module until a
power cycle, so a probe never overlaps a flash, a reset or a borrow. The
lease table cannot gate it (a watcher holding a lease would refuse every
flash, and the desktop uses one holder for all of its own work), so
`probing::Gate` keeps its own per-board state behind a `Condvar`: the
holders of exclusive turns (each turn removes its own entry when it ends,
so a probe names a holder that is still using the board) and the holder
of the probing turn. `Hub::exclusive`
(flash, reset, borrow), `Hub::lease` and an `attach` that resets (whose
reset the reader does on its thread; `open` waits for its `started` signal)
take an exclusive turn: it blocks new probes, waits up to `EXCLUSIVE_WAIT`
(3 s, longer than one probe turn's deadlines together: a close for another
chip, 0.6 s, an open, 1.2 s, and a tick, 1 s; a probe-rs that takes long to
exit can stretch a turn past it, and the exclusive call then fails with
`BoardLeased` rather than overlap) for the probe in flight, then closes
the board's DAP session and only then touches the port; a probe still in
flight after the wait fails the exclusive call with `BoardLeased` naming
the prober, never an overlap. A probe waits up to `PROBE_WAIT` (1 s) while
an exclusive turn runs or another holder has an explicit lease, then fails
with `BoardLeased` naming the flasher or the leaseholder, so a watcher can
say who it waits for; the leaseholder itself
may probe, and two probes take turns. Across processes the served hub
serializes everything; for processes that each run a local hub, every
session holds a lock file in `paths::probe_locks()` (`~/.espx/probe/<board>.lock`,
`File::try_lock`) and every exclusive turn holds the same lock, waiting up
to `EXCLUSIVE_WAIT` (one turn of the process tries the file at a time; the
others wait for it and none goes ahead before the lock is held), so a flash in another espx process fails with
`BoardLeased` ("another espx process") instead of resetting a board being
read. `Hub::new()` and the MCP server's hub use the lock files;
`Hub::with_backend` alone does not (`probe_locks` turns them on), so the
hub tests touch nothing in `~/.espx`. The CLI paths that run espflash on
the terminal (`flash -i`, `run` and `flash --monitor` in a terminal when
nobody serves, `monitor` in a terminal or with trailing `--` arguments) run
it inside `hub.borrow` when the board resolved (`ops::flash::outside`; a
port the hub does not enumerate, such as a `/dev/serial/by-id` link, is
`BoardNotAttached` there and goes to espflash directly, as before), so
a served hub pauses its reader and its probes for as long as espflash has
the port; only `flash -i` with no board resolved (espflash asks which) and
a plain `espflash` are outside the gate. Measured once on the C6: an idle, attached
DAP session survives a flash that writes and the resets around it (the
board kept running and the next read worked), so the danger is a read in
flight, which the gate rules out; the session is closed around exclusive
operations anyway. The hub tests drive the gate with a fake `Backend::probe`
that logs every open, read, close, reset and flash and marks any overlap.

**The Memory page.** `Page::Memory` is one fixed page (the sidebar's
Memory, Go > Memory, the palette's "Go to Memory") whose target lives in
the workspace's single `views::memory::MemoryView`, so history never fills
with near-duplicate pages. `InspectMemory { project, board }` (the project
page's Inspect memory at the end of its tab bar, the board page's beside
Rename, the palette's "Inspect memory of <project>") aims it and moves
there. `MemoryView::aim` fills in what is missing: a project's board is its
bound board when that is plugged in (`Opened::binds`: the `[board] id` names
it by id, name or port, as on the board page), else the only attached board
when the project binds none; a board's project is the open project bound to
it, else the one shown, else the first open one; arriving with neither keeps
the target. Closing the project shown aims the page at the next open one. The header is the Project and the Board select and nothing else;
the crumb reads "Memory / <project> on <board>". Aiming is never done from a render: the
workspace calls it from `navigate`, travel (`arrive`) and the action
handler, and it calls `Store::inspect`.

The store reads a project's footprint (`footprint::of_project` and
`deps::hal`) on the background executor once the page asks for it and keeps
it as `store::Firmware` behind an `Arc`, keyed by the ELF's modification
time. The store watches only the project the page shows, and only while the
page is shown (`inspect`, and `stop_inspecting` when the workspace leaves
the page): every poll stats that ELF and reads again only when the time
changed, keeping the previous result on screen while it reads, so a Build
(the tab's own Build button, `Mode::Build`) shows up within a second; a read
that finishes for an older time is dropped, and coming back to the page
reads again only if the build changed meanwhile. The Build button is
disabled while the project runs, flashes or cleans, because starting it
would stop that session. A
project with no release build is `Firmware::NotBuilt`, an empty state with
Build; any other failure is a banner in `wording::error`'s words. While the
project's session failed compiling (a Build, or a Run or Flash with compiler
errors), a banner above either says so, with Show problems opening the
project page, whose Problems tab has the errors.

The Firmware tab is one `ui::Page`: a line with the build's time, esp-hal
version and chip, then a `UsageBar` per region that holds anything, split
by `Footprint::sections_in` with the sections named for a person (Code,
Constants, Initialised statics, ...; flash marks what is copied to RAM) and
the stack as "the rest goes to the stack". What takes the space has a region
switch and a symbol search; under it a crumb (region, section, crate, symbol)
steps back up. A click on a bar's part narrows to that section, on a crate
tile to that crate, on a symbol row opens its Details (name, mangled
symbol, address, size, section, region, crate, kind) under the row. The
narrowing is `Footprint::narrow`, cached in the `Explorer` by the ELF's
sha256 and the query, and the search is `fuzzy::rank` over the narrowed
symbols' names, cached by its text, so neither runs per frame. The list
shows 25 rows and 100 more per Show more, never thousands.

The Flash tab needs a board and no project (Inspect memory on a board page
opens on it, on a project page on Firmware). Read the board is a
`BoardTask::Flash` (`Store::read_board_flash`: `image::read_board` inside
`hub.borrow` under `espx desktop`), so it shows in the board's users, toasts
with Retry (`ReadBoardFlash`) and disables the other board tasks' buttons.
The store keeps a `BoardRead` per board for the session: the `FlashRead`,
when it was read and a generation; a later read of other bytes
(`dump_board_flash`) adds its chunk to it, and it is dropped when the board
is unplugged or a desktop Run or Flash flashes it (an agent's or a
terminal's flash is not seen, which is why the card says when it was read).
The identity is never stored: each render runs `FlashRead::flash` against
the project shown and the sha256 of its footprint, so a Build or another
project changes the answer at once. The card is a `Callout` in the
outcome's tone (this project's current build, a build of it while it is not
built, a different build, other firmware, no descriptor, no app) with Read
again. The partition `UsageBar` covers the whole flash (bootloader, table,
each partition by offset, unused gaps, free space); a click shows that
part's first 4 KB in the `HexView`, from the cache when the first read
covered it, otherwise as a new read. The view starts at the app's head with
the image header and descriptor fields marked, and the table at 0x8000
marks each entry in its partition's colour and the MD5 row. The address and
length inputs show up to 64 KB (Read, or Enter), checked against the flash
size already read before anything touches the board; Save to file… asks
for a path (`prompt_for_new_path`, in Downloads) and reads any length into
it with `read_flash`. A desktop Run or Flash and these reads share the holder
`espx desktop`, so the lease does not keep them apart: while a session builds
to flash or flashes that board (`Store::flashing`) or another board task
runs, Read the board, Read again, Read and Save to file… are disabled and a
read the cache cannot answer says why under the inputs instead of reaching
the board. The reverse is not guarded: starting a Run while a read is under
way lets the flash fail on the busy port.

**Live reads.** `core::peek` is what the CLI, the MCP server and the app share
for reading a running board over the hub's probe session (see The probe
session). A `Target` is a static of the release build, found by
`Footprint::find` (its demangled name, the name after `::`, or its mangled
symbol; `UnknownSymbol` otherwise), or an address (`image::parse_number`),
whose size is the given length, else the type's width, else 4. A
`ValueKind` is how its bytes read, little-endian: `u8` to `u64`, `i8` to
`i64`, `f32`, `f64`, `bool` or `hex`, guessed from the size (1, 2, 4 or 8
bytes unsigned, else hex), because the ELF's symbol table has no types; a
type wider than the bytes read shows them as hex. `peek::plan` turns the
wanted ranges into the spans one probe tick reads: each widened to whole
words (at most `MAX_VALUE`, 1 KiB, of one static), merged with the span
before it when the gap is at most `MERGE_GAP` (1 KiB; `PAUSING_MERGE_GAP`,
64 bytes, on a chip whose reads pause the CPU, because there each byte read
costs CPU time and a separate small read is cheaper) and the result stays
inside one RAM window, then the chip's GPIO spans (5.5 KB on the C6) added
whole; a range outside RAM and RTC memory, or one that would take the tick
past `MAX_READ`, is left out (`Plan::placed`), so one bad watch never fails
the others. `Plan::value` and `Plan::words` slice a read back. The chip is
`chip_of`: the flag, else the project's, else the catalog board's from the
USB ids, else `BoardChipUnknown`; board info would tell, but it resets the
board. `gpio_map` is `PinsUnknown` for a chip without a pin table (the C3,
H2, C5 and C61 read memory but not pins). `follow` reads every so often until
cancelled and turns `BoardLeased` (`Error::leased_by`, which also reads the
holder out of a lease error that crossed the socket) into one `Paused` and
one `Resumed`, never an exit; any other error ends it.

`espx memory peek <static|addr> [--as TYPE] [--length N] [--watch [--rate
N]] [--chip] [--json]` and `espx memory pins` resolve the board like
`flash`, connect to the hub and serve it when nobody does (a CLI watch at 1
Hz never lets its session idle, so without serving it a flash from a second
terminal would meet the probe lock file and fail instead of pausing the
watch). One read prints the value, the type, address, size and section and
the bytes (`--json`: a `MemoryReading`); `pins` prints a row per GPIO
(`--json`: `PinsReading`). `--watch` prints a line per change, seconds since
it started and the value or the pin's row, `warn: paused: <holder> has the
board` once while another holder flashes or resets it, and `resumed`; when
the release build changed during the pause, a static is found again in the
new build (`Target::again`, by its mangled name). With `--json`, `--watch`
prints one compact `MemoryReading` per change, or a `PinsReading` holding
only the pins that changed (all of them first), one per line; these are
not `Event`s. Ctrl+C ends it; the guard around probe-rs ends the session.

The MCP tools are `memory_read` (`symbol` or `address`, `length`, `as`) and
`pins_read` (`gpio` to narrow), both read-only and not jobs; they resolve
the board with `Call::target`, read with `Call::holder()`, and are not
policy-checked, like `monitor_read`, because a probe read takes no lease and
changes nothing on the board. `memory_read`'s summary names the value, the
address and the section and says the address comes from the release build;
its body is the bytes as hex lines. `pins_read`'s summary lists the GPIO
outputs with their levels, the enabled inputs and the peripheral and fixed
pins.

**The Variables and Pins tabs.** Both run on one `watcher::Watcher` per
board, which the store keeps (`Store::watcher`, created with the chip and
given another one when the page's chip changes) and `MemoryView::sync`
keeps in step from aim, show, hide and every store notification: the
board's chip is the live board's (a bound project's), else the catalog
board's, else the page's project's. The watcher reads only while the page
is shown, its tab is Variables or Pins and the rate is not Off (`Rate`, 1 Hz
by default), so leaving the page or the tab stops the reads and the hub
closes the probe session after its idle time; the GPIO block is in the plan
only while the Pins tab shows (`Watcher::show` with a `Shown`: Hidden, Values or Pins), so watching a
static does not read the pins, and the Variables tab with no watches reads
nothing ("Watch a static below to read it"); its one worker thread lives
until the watcher drops or a read fails, sleeping while there is nothing to
read, so two workers never take turns at the gate. Each change of watches,
rate, tab or chip is a `replan`: one `peek::Plan` of the watches (and the
bytes around each expanded one, `peek::around`) plus the GPIO block on the Pins tab, under a
generation number the worker reads with it, so a read for an older plan is
dropped. Each read updates the watches (the bytes, `changed` against the
read before, a history ring of 240 points for the sparkline of the last 60
s) and the pins (`peek::changed` against the read before marks the ones that
moved). A `BoardLeased` is `Watching::Paused` with the holder: "Paused while
<project> is flashed to the board" when a desktop Run or Flash
(`Store::flashing`) has it, "while espx in a terminal flashes the board" for
the CLI's `espx flash`, "uses the board" for other holders, a board task of
the app or an agent; any other error is `Watching::Failed`, a banner with
Try again, and the worker stops rather than starting probe-rs again at 4 Hz.
A timeout before the first answer is retried once, because probe-rs's very
first start after it is installed can outlast `OPEN_DEADLINE` while macOS
checks the new binary (measured: a fresh copy's `--version` took 1.2 s the
first time, 0.0 s the next). `ProbeMissing` (or doctor's probe-rs row missing) is
an empty state with Install probe-rs, and the watcher tries again once the
toolchain has it.

A new release build does not move the watches at once: the board keeps
running the old firmware until it is flashed. `Watcher::resolve` keeps the
new footprint pending (the Variables tab says the addresses switch once the
build is flashed) and `follow_build` applies it when reading resumes after a
pause (a flash through the hub pauses it) or starts again after being off
(the board may have been flashed meanwhile): each watch is found again by
its mangled name, its history dropped if its address or size changed, and
`Placement::Missing` when the new build has no such static. Run, Build,
Flash, Clean and Stop act on the Memory page's project as on its project
page (`Workspace::current_project`), so the plan's check, watch at 4 Hz and
Run, needs no page change.

The Variables tab needs an open project with a release build (its statics
are `Footprint::data_symbols`; with an empty search the project's own crate
first, else the fuzzy ranking, 10 at a time) and lists the watches as
`ui::WatchRow`s: the value (marked when it changed on the last read, dim
while not reading or not placed), a sparkline for numeric types, a type
`Select` of the types that fit, remove, and a click that expands the row
into a `HexView` of the 64 bytes on each side with the static marked and the
bytes changed since the last read highlighted. The Pins tab draws the
catalog board's `PinHeader` (from the USB ids or a bound project's recorded
board) with its LED and BOOT pins, else a `PinGrid` of every GPIO (two
columns while a popover is open beside it, so a name and its function tag
still fit, four otherwise); a click on a pin
opens its `Popover` beside it (the IO_MUX function, pull, drive,
input enable, the output signal, the inputs routed from it and the raw
words). On a chip whose reads pause the CPU (the S3) the status line says
so ("Each read pauses the ESP32-S3 for a moment, the pins for longer"), as
does a CLI `--watch` (a `warn` line) and the MCP tools' descriptions; the
tabs themselves are not yet checked in the app on an S3.

**The desktop app.** It follows Zed's structure for gpui code. State lives
in a model entity, `store::Store`, which calls the core the way an op does
and owns its wording; `views::Workspace` holds an `Entity<Store>`, observes
it (`cx.observe`, so a store `cx.notify()` re-renders the window) and
subscribes to its `StoreEvent`s (a project opened or closed moves the page).
Pages, the sidebar and the status bar are `#[derive(IntoElement)]` structs
implementing `RenderOnce` over that entity; they never hold state of their
own. A click changes the page by dispatching the `Navigate` action
(`views::navigate`), runs an app action (`views::dispatch`) or updates the
store (`views::on_store`); nothing reaches into the workspace directly.
`ui::ButtonLike` stops a click from propagating, as Zed's does, so a button
inside a clickable row or the crumb bar does not also trigger its parent.
Projects are keyed by `ProjectId`, never by index.

**Page history.** Every page change through `Workspace::navigate` pushes
the page left onto `history::History`'s back stack and clears the forward
stack; `GoBack` and `GoForward` (the chevrons, Cmd-[ and
Cmd-Left, Cmd-] and Cmd-Right, the Go menu, the palette) move between the
stacks without recording a visit. A page that is gone (`Page::exists`: a
closed project, an unplugged board) is skipped and dropped, and so is the
page already shown; the chevrons are disabled when nothing is left to go
to. The chevrons sit at the right end of the sidebar's top strip, level with
the traffic lights, while the sidebar is open on the left, else at the start
of the crumb bar, which keeps 80 px clear for the traffic lights then. On
Windows, where the title bar is a row of its own, they always sit at the
start of the crumb bar and the sidebar has no top strip. With
the chevrons in the sidebar, the crumb starts at `Page::MARGIN`, in line
with the page below it. The Cmd-arrow bindings are in the `Workspace` context, so a focused
`TextInput`, whose context is deeper, keeps them for moving the caret.
With a transparent titlebar macOS does not handle a double click on the
window's top edge, so the crumb bar and the sidebar's top strip call
`window.titlebar_double_click()` themselves, which follows the system's
zoom or minimize setting.

**Key bindings.** The Key bindings category of the settings window
(espx > Key Bindings, the palette's "Show key bindings", `ShowKeyBindings`)
lists each app action with every binding the keymap has for it
(`KeyHint::for_action`, newest first), whatever its context, because the
settings window's focus is not on the workspace's dispatch path. Select a
theme is Cmd-Shift-T rather than Zed's Cmd-K Cmd-T (see The theme
selector).

The store reads `live::Live` on the background executor every second
(`board::ports(false)`, `config::Names::load`, and an `audit::Tail` of the
newest 200 agent calls that the poll task owns and hands to each read), so
a board plugged in or an agent's call shows up within a second without
`board::watch`'s thread. The tail reads only the bytes appended since the
last poll (at most the last MiB on the first read, starting over when the
file shrinks), so a long `agent.log` costs nothing per second. `doctor::checks()` runs at start and on "Check again"; "Install"
runs `setup::run(None, false, ..)` on the background executor and sends
each step's wording over an `mpsc` channel that a foreground task drains;
the channel disconnecting is what ends that task. "Install Xtensa
toolchain" (the Toolchain page's On demand section and the palette, offered
while any of doctor's optional Xtensa rows, espup, the `esp` toolchain or
the export file, is missing, the same test `setup` makes) is the same run with the Xtensa chips
of `chips::CHIPS` as the chip list, `espx setup --chip
esp32,esp32s2,esp32s3`, so espup installs the fork and the export file. The
shell line (`espx setup --shell`) is not offered: the app gives cargo the
`export-esp.sh` environment itself (`env::get`), and editing a shell rc file
is a terminal user's choice. Every spawned task returns
`gpui::Result<()>` and uses `?` on `WeakEntity::update`, so a task stops
when its entity is gone instead of discarding the error. Projects come from
the native folder picker (`cargo::Project::open`) or the new project dialog,
and the open ones are remembered (see Recent projects).
Agent clients live in their own entity, `connections::Connections`, which
the store creates and observes (so a change re-renders the window) and the
workspace subscribes to for `ConnectionsEvent::Started` and `Finished`, a
toast that loads and then says how it went. It scans
`clients::states(.., Scope::User)` and `Machine::espx()` every 5 s on the
background executor, with each unconnected client's `clients::connect` plan,
so the Agents page can say before the click exactly which command Connect
runs or which file it writes. The `ConnectClient` and `DisconnectClient`
actions (page buttons, the agents popover, the palette's "Connect <client>"
for installed, unconnected clients) run `connect` or `disconnect` and
`apply` on the background executor, one at a time per client; the toast and
the client's row then name the command run or the file changed, and a
rescan follows. A failure stays in `Connections::failures` until the next
success, and the client's row shows it, which is what the failed toast's
Show details opens. A client that is not installed gets the line to copy (its
CLI command, or `espx mcp install --client <c>`).

**Agent permissions.** The Agents page shows each open project's policy as
its own bordered list under a header (name, chip, the espx.toml path): one
row per permission with its control in the action column, Boards (a
`Select`: the project's bound board, which is `boards` absent, no boards,
or each attached or listed board toggled in and out of an explicit list),
Flash and Erase (switches). A new permission is a new row. Each change is
the project's `config::AgentConfig` with one field changed, written by
`Store::set_agent` through `config::set_agent` on the background executor;
the store keeps a `PolicyEdit` per project folder (`Saving` disables the
controls, `Failed` is a banner under the list with the core's message, which
says what to do, and a Dismiss) and on success puts the returned config and
a fresh `AgentPolicy` into every `Opened` for that folder.

A hand edit of `espx.toml` shows within a second. The poll owns a
`live::Policies` cache next to the audit `Tail`: for every open project, and
every folder a denied call in the tail names, it stats `espx.toml` and reads
it again only when the modification time changed (a missing file is the
defaults), then builds the `AgentPolicy` with the names it loaded anyway.
`Store::refresh` hands a reading to an `Opened` only when its stamp is newer
than the one the `Opened` holds and no edit of that folder is saving, so a
poll that read the file just before the app wrote it cannot undo the write;
a write records the stamp of the file it wrote.

**Agent activity.** `Live` groups the tail's calls by client, the client
with the newest call first, each call newest first with its tool, board
label, arguments (`audit::Entry::arguments`, paths shortened), outcome, how
long ago (after its time of day, `live::Now`: `14:03:27` today, `Nov 12 14:03` before) and how long it took, all formatted on the poll's thread, so the
page only lays them out; it re-renders only when `Live` changed or the 10 s
clock ticks. A denied call whose entry names its `project`, `board` and
`denied` action carries an `Allow`: the row offers "Allow <action> on
<board>…", which raises a confirmation dialog (`AllowAgent`) naming the
file and the change, and `Store::allow_agent` applies `config::allow_agent`
and toasts the result. When the project's policy (the open project's, else
the poll's reading of that folder) already allows the call, the row says
"allowed now" instead.

**Board labels.** A board is named everywhere through `live::Board::label`
or `Store::board_label`: its name in boards.toml, else the catalog model
(from the USB ids or a bound open project's recorded board), else the chip of
a bound open project, else "Board on <port>". The poll's `Readers` remembers
each board's label, so `Live.labels` still names a board that is unplugged
(a replug banner, a toast, an agent's call), and a port beside a label is
shown only when the label does not already hold it.

**Needs you.** A flash that only a person can rescue (`recover::NeedsHuman`:
`download_mode` or `replug`) shows as a warning banner under the crumb bar,
on every page, until it is resolved, and raises a toast when it first
appears (`StoreEvent::NeedsYou`, for a run when its session first fails with
a need, for an agent when its entry first shows up). The same event calls
gpui's `Window::request_attention`, which on macOS is
`NSApplication requestUserAttention:` with the informational request: the
Dock icon bounces once, and only when the window is not the key window, so
a person in another app sees that the board needs them; the critical
request, which bounces until the app is activated, would be too insistent
for a prompt that also waits on screen. There are two sources and no new protocol. A desktop Run flashes
through `recover::flash_with_retry`, like the MCP server, and keeps the
diagnosis in `Phase::Failed { needs }` with the board id it resolved
(`RunSession::board`); errors before the flash (no board, `BoardNotAttached`)
are diagnosed too. An agent's flash, whether through the app's served hub or
its own, writes `needs_human` into its audit entry, and `live::agent_needs`
reads the tail: an entry with `needs_human` raises a need for its board and
replaces the board's earlier one, a later `ok` `flash` or `run` on that
board clears it, and any `ok` call that reached the board clears a `replug`.
Only entries from a minute before the app started on are considered, so an
old log does not raise anything at launch. The store also resolves a need
when the board is plugged in again (a `replug` only: after BOOT and RESET the
board still has to be flashed), when a desktop Run on that board reaches
`Running`, or on Dismiss. A run's or flash's banner, title ("Flashing sig
needs you") and toast follow the session's `Mode` (`Store::need_mode`) and
offer Run again or Flash again (`RunAgain { project, mode }`); its status
strip says only that nothing was flashed (`wording::not_flashed`), since the
banner says what to do. An agent's says to ask the agent to flash again,
because the app cannot retry an agent's call.

**Running a project.** Run (the crumb bar, Cmd-R, Project > Run) calls
`Store::run`, which stops every other session and starts the project's
`session::RunSession`. Its worker is a named `std::thread`, because the
monitor loop blocks for as long as the board runs: it calls
`tools::ensure(CargoEspflash)`, `config::resolve_board`, then
`cargo::build` with `Sink::Cancellable` (each `Compiling` line advances
`Phase::Building`, every `Diagnostic` that is not `is_summary` becomes a
`Problem`), then `hub.share` without a reset, `hub.end` and `hub.flash`
under the holder `espx desktop`, the same order as `watch::flash_and_open`,
and then `stream::follow`. Device events become `console::Entry`s
(`Entry::of`: ANSI stripped from lines, `Flashed` a note), `Panic` and
`Exception` also become problems. Stop (Cmd-.) sets the session's cancel
flag: cargo's process group is killed, the read loop ends and drops its
`Attachment`, and a flash in progress finishes first.

Build, Flash and Clean are the same `RunSession` in another
`session::Mode`, started by `Store::start(id, mode)` from the Run split
button's chevron in the crumb bar, the Project menu, the palette and their
keys (Cmd-Shift-B, Cmd-U, Cmd-Shift-K; Xcode's and the Arduino IDE's, and
Cmd-B stays the sidebar). Build runs the same `cargo::build` and ends in
`Phase::Done` with the build note (time, warnings, the image size against
the app partition) as its summary, the problems in the Problems tab. Flash
resolves the board, builds and flashes through `hub.flash` and
`recover::flash_with_retry` exactly like Run, so the retry and the needs-you
prompts are the same, but never calls `hub.share`: with no session of its
own the hub just pauses whatever reader has the board, so an open board
monitor shows the new boot, and otherwise nothing keeps the port. Its note
is the image size from espflash's `App/part. size` line
(`espflash::flash_size`) and the time. Run and Flash stop the other
projects' sessions, because they take over the board; Build and Clean leave
them running. Clean is `cargo::clean` with `Sink::Cancellable` and notes
cargo's `Removed …` line; the store refuses it, and the menu entry and the
palette command are disabled or absent, while the project's session is busy,
so it never deletes artifacts a build or a flash is using. Starting any mode
while the session is busy cancels the old worker first, like Run again.
`Phase::Stopped` and the failed strip's Try again follow the session's mode.
A failure carries `recover::diagnose`'s `NeedsHuman` (see Needs you); the
strip then shows only the error, without Try again, because the needs-you
banner holds the one call to action, and a replug need resolved by the board
coming back turns the strip into `Phase::BoardBack` with "<board> is back"
and the mode's again button. Every core error the app shows goes through
`wording::error`, keyed on the variant or code, and a need through
`wording::need`, never the core's CLI and agent wording; a bootloader that does not answer is
tried once more at `recover::RETRY_BAUD` first, with a note in the output. The store holds
one `Arc<Hub>` for every session and for board reset (`hub.reset`) and
erase (`hub.borrow` around `espflash::erase_flash`, after stopping the
sessions), so nothing in the app opens a port twice. The store also serves
that hub (`hub::serve` under the holder `espx desktop`), so `espx mcp` and
CLI commands in other processes reach a board the app has open through it;
when another espx process already serves, `serve` fails and the store tries
again on each poll, taking over once that process exits. Output is one
component: a `Console` model per stream and a `views::output::OutputView`
over it (level filter, Follow, Clear, the list), which follows the
output to the bottom while Follow is on (it starts at `output.follow`) and
the bottom of the last row is within 48 px of the bottom of the view.
`ProjectView` and `BoardView` each keep one through `OutputView::reuse`.
A console holds up to `output.max_lines` entries (at most 20,000), so
the view never lays them all out. It keeps the sequence numbers of the entries the filter admits, and
on each console revision it drops those the console has evicted and
filters only the entries added since; a filter change rebuilds the list,
and so does a console that was cleared (`Console::generation` counts
`restart_at`): splicing every old row out and the new ones in, in one
sync, moved gpui's list anchor past the new rows and left the view blank.
It renders them with gpui's `list`, not `uniform_list`, because a panic
block or a boot marker is taller than a line and long lines wrap: `list`
lays out only the rows in view (plus 400 px of overdraw), keeps each
measured height in its `ListState`, and keeps the scroll position on
the same row when rows are spliced in at the end or out at the front.
Each row starts with its time when `output.timestamps` is on:
`output.clock` `elapsed` (the default) is the time since the console
started, `00:12.3`, and `local` the time of day in the Mac's time zone,
`14:03:27.4`, read with jiff (`TimeZone::system()`, which jiff caches, once
per render, then `live::clock` per visible row).
Heights are measured again when the timestamps setting, its clock or the rem size
changes. `reuse` returns the view cached (`Entity::cached`, as an
`AnyElement`), so it renders
only when its console, the settings or its own state notify it, never
because the workspace re-rendered for the store's 1 s poll.
`stream::pump` delivers each 50 ms batch as one `Console::extend`, and
`RunSession` and `BoardMonitor` notify their observers (and so the
store and the workspace) only when their phase, problems or state
changed (a run also when its first output arrives), not for every batch
of lines.

**Project details.** The Details tab shows what `espx deps` and `espx
context` print, read-only. Opening the tab calls
`Store::gather`, `context::gather` on the background executor (each time
the tab is chosen, so a build that wrote Cargo.lock shows up): the esp-rs
crates from Cargo.lock (or Cargo.toml's requirements, said so, before the
first build) and esp-hal's features as `Details` rows, and an esp-hal
examples section whose Open on GitHub opens `Context.examples` with
`cx.open_url`; without that link (no Cargo.lock yet) it says to build
first. Copy agent context is `Store::agent_context`:
`context::markdown` of the gathered context with the attached boards, the
exact text `espx context` prints, put on the clipboard.

**The board page.** `BoardView` is an entity per board id, cached by the
workspace like `ProjectView`; `Page::Board(None)` shows the first board and
no board is `board::no_board`. The title is the rename control: a click or
Rename swaps it for a `TextInput` holding the current name, Enter saves
through `Store::name_board` (`config::name_board` on the background
executor, exactly `espx boards name`), and the store writes the new name
into `live.boards` at once, so the sidebar, status bar and palette show it
before the next poll; `BadBoardName` and `NameTaken` come back as their
message under the field, which says what to do. Escape is `CancelRename`
in the `BoardRename` key context, deeper than the workspace's `Dismiss`.
The Overview tab adds what is using the board (`Store::users`: a project
running on it or flashing it, the board monitor, a board task, and another
holder of the lease through `wording::holder_name`) and the last boot
(`hub.last_boot`), which `Live::read` takes from the store's hub on every
poll, and the open projects bound to the board (click to open one).
When the catalog knows the model, from the USB ids (`Board::catalog`) or
from a bound open project's recorded `Board:` line
(`context::recorded_board`, read when the project opens), Pins shows what
`espx board <id>` prints: the LED, the BOOT button, the UART pins, the USB
ids and the guide. Read board info (`ReadBoardInfo`, also in the palette)
is `espx info`: `Store::read_board_info` runs `espflash::board_info` inside
`hub.borrow` under the holder `espx desktop` as a `BoardTask::Info`, so it
pauses a session reading the board and resumes it at a fresh boot, and the
store keeps the `BoardInfo` (chip, revision, crystal, flash size, features,
MAC) or the error per board for the rest of the session. The button says
that it resets the board, because board-info does.

**Since, not up.** The board monitor's strip ("Watching <board> · reading
the port, no reset · since 15:31:07"), a project's "Running on <board>"
strip, its row on Home and the status bar's running project say when
watching or running started, as the time of day (`Now::time_of`), not a
ticking "up 00:12": that counter started at the same moment as the
output's elapsed timestamps and read as the board's own uptime, which the
app cannot know. The recording badge keeps its elapsed time, because there
it is the length of the file being made.

**The board monitor.** The Monitor tab, and the palette's "Open monitor on
<board>" (`OpenMonitor`), call `Store::start_monitor`, which keeps one
`monitor::BoardMonitor` per board for the app's lifetime. Its worker thread
`hub.share`s the board without a reset and with no ELF, then
`stream::follow`s it into its `Console`; it starts at the ring's end on a
fresh session, at the last boot when it joined one, and at its own last
cursor when it restarts on the session it left. Because runs share the same
way, a monitor opened while a project runs on that board reads the run's
session (no second open of the port, and the run's flash gives the session
the project's ELF), and stopping either one leaves the other streaming; the
port closes only when both have let go. A run, an agent or a terminal that
joins a monitor's session brings its project's ELF with it (see The hub), so
the monitor's panics resolve from then on too. Stop sets the cancel flag
(`Watching::Stopping` until the worker ends; Start meanwhile restarts it
then). Reset is the board's `ResetBoard`. The send line is a `TextInput`:
Enter writes the line plus `\n` through `hub.write`, like `espx monitor
--input`, and the console notes what was sent or why it was not.

**The plot.** Numbers in the serial output become lines on a chart, the way
the Arduino IDE's serial plotter draws them, with no setting to turn it on.
`core::plot::parse` reads one line of text: ANSI colours and esp-println's
`INFO - ` prefix (`Level::split`, which the console uses too) are dropped,
then the line is split at whitespace, commas and semicolons. A line is data
only when every token is part of a sample: a bare number (`0.5,1.2,3` are
`value 1` to `value 3`, Arduino's names), `name:value` or `name=value`
(also with the separator standing alone, `x = 1`), a name of up to four
words before a colon (`Free heap: 1234`), and a unit, either stuck to the
number (`12ms`, `45%`) or the next word (`50.34 °C`), but never a word
followed by a number or a separator, which starts the next name (`x = 1,
load 45%` is not data). Anything else, a sentence, hex (`0x15`, or a byte such as `1b`), a version,
a time or a date, makes the whole line text, so the ROM banner and the
ESP-IDF bootloader's `I (24) boot:` lines plot nothing
(`recording-c6-plot.jsonl`). Arduino's parser takes any line with a colon
as labels and `parseFloat`s every token, which would plot half of an esp-hal
boot log; that is why this one is strict. The samples are read from
`Line.text`, not decoded into a new event, so a recording made before this
existed plots the same, and defmt lines plot through their rendered text.
`Plot` keeps a `Series` per name in the order names first appear, up to a
cap (`left_out` names the rest), each with its points (oldest dropped past
the cap) and a `Summary` (count, min, max, last) over everything it saw.

The output toolbar's Lines and Plot switch shows `views::plot::body` in
place of the list, on a project, a board monitor and a replay alike: the
`OutputView` keeps a `PlotState` in step with its `Console` on each render
(new entries only; a cleared console clears it), every series it sees,
each of at most 20,000 points, all shown until hidden. A series' colour is
`Theme::series` of its index, the order names first appeared, so it never
changes while the console lasts: the six `series_*` tokens first, then
colours generated from the index (hues a golden angle apart, a fixed
saturation, darker in light themes and lighter in dark ones), which look
random but are the same on every repaint and every launch. Past about
eight lines on one chart colours stop telling lines apart; the legend's
names and Split are what keep them readable. The span (10 s, 1 min, 5 min, All; All for a
replay's unbounded console) ends at the newest point and starts no earlier
than the oldest, so a monitor younger than its span fills the chart; Follow
off freezes that end where it was. The legend lists every series with its last value,
in a box as wide as the widest value that series has shown, so changing
digits do not push the items after it around, and hides or shows it on a
click; boots are marks on the chart; time is the console's
elapsed clock. Lines share one y axis, never two; when one dwarfs the
others (`views::plot::flattened`: a line that moves fills less than 2% of
the height the visible lines span together, as temp beside an uptime in
milliseconds does), the legend says so and offers Split lines. Split, also
a toggle in the toolbar, stacks one short chart per line, each with its own
y axis, its name and two or three ticks, on the same time span, at least 96 px each, in a
container that scrolls when they do not fit; only the bottom one draws the
time axis. The plot decimates each line to 600 buckets (`ui::decimate`)
before handing it to `ui::Chart`, and a sparkline decimates its own to 120,
before painting it with gpui's `PathBuilder` in a
`canvas`, so a long span costs the same as a short one; gpui has no chart
element of its own. The chart does its float-to-pixel narrowing through
`Pixels::from(f64)` (`narrow`), not an `as` cast. The MCP server's log
replies (`monitor_read`, `run`) carry `series`, one `plot::Summary`
(`SeriesSummary` in the schema) per name in the events returned, and the
summary names the first six ("Values: temp 19.43 to 24.61, last 21.94 (47
samples)").

**Recording.** While a project runs or a board monitor is live, the output
toolbar has Record beside Follow and Clear: one plain button that
records from now (`ToggleRecording`), whose right-click `ContextMenu` also has Record from the
last boot (`StartRecording { since: Since::Boot }`, which writes what the
ring holds since the boot first, see Session recordings), so a panic that
just happened can still be kept. The palette has both as "Record <board>"
and "Record <board> from the last boot", Cmd-Shift-R and Project > Record
or Stop Recording (`ToggleRecord`) toggle the board of the page shown (a
project's run board, or the board page's), and the Run split button, the
Project menu and the palette have Run and record (`RunAndRecord`), which
arms the project so its next run records once it is `Running`. Settings >
Recordings > Record every run (`recordings.record_runs`) arms every run
that way. Both record from the last boot, so the recording starts with the
new firmware's boot log. The page hands the `OutputView` a `Recorder`
(board, elapsed time and size while recording, and whether a start or stop
is in flight) on each render through `OutputView::set_recorder`, which
notifies it only when that changed, so the cached view does not re-render
for the store's poll. While recording, the control is a
`ui::RecordingBadge`: a red pill with a pulsing dot, "REC 00:12", the size
so far and its own stop button, so it is never confused with the strip's
Stop.

The store's half is `store/recording.rs`. `Store::start_recording(board,
since, quiet)` refuses a board nothing is reading (`Store::streaming`: a run
`Running` on it or a live monitor), then on the background executor takes a
`hub.share` of the session (without a reset; one that did not join an open
session is refused, so recording never opens a port), calls
`hub.record_since` with `recording::next_path` and writes the `Details`
(the board's label now, and the project whose run uses the board), and
keeps a `Recording` (board, path, start, size, whether it is `quiet`, and
that `Attachment`) per board. Holding the attachment keeps the hub session,
and so the recorder, open across Run again, a flash and a monitor restart.
On every poll `check_recordings` updates each recording's size (the poll
notifies every second while any recording runs, which is what keeps its
elapsed time ticking; nothing else needs a per-second notify) and stops it
when the hub no longer records to its path (`hub.recording`: a write
failed) or when nothing uses the board any more (no busy run on it, no
active monitor); stopping calls `hub.record(None)` and drops the attachment
on the background executor, so the port is released off the main thread.
The same poll starts the armed and every-run recordings (`record_runs`),
once per run (keyed by the run's start), so stopping one by hand is not
undone. A stopped recording that holds nothing is deleted and raises
`RecordingEmpty` ("Nothing was recorded", not shown for a quiet one);
otherwise `RecordingSaved`, a toast with Play and All recordings. Either
way the recordings are listed again, and listing first prunes them
(`recording::prune` with `RecordingSettings::keep`: Settings > Recordings >
Delete old recordings and Space for recordings, 1 GB by default, sparing
recordings being written or open in a replay); a prune that deleted
something raises `RecordingsPruned`, a toast.

A recording in progress shows everywhere a person might look: the board's
sidebar row has a pulsing red dot and REC in place of its green dot, the
Recordings item shows the elapsed time (or "2 on"), the status bar's
trailing group starts with "Recording <board>" and the time and size,
whose popover (`PopoverKind::Recording`) lists each recording with Stop
(and Stop all), and whose context menu has Stop recording <board> and Show
recordings; the Recordings page lists them under Recording now, above the
saved ones.

**The Recordings page.** `Page::Recordings` (a fixed sidebar item, the Go
menu, the palette) lists `recording::saved`, listed again at launch, on
each visit and after each save or delete, without the files being written
(those are under Recording now at the top, with Stop). Saved recordings are
grouped by day (`Now::day`: Today, Yesterday, a weekday, a date), newest
first. A row's title is the recording's name, else its time of day; its
description is the board (the label in its `Details`, else
`Store::folder_label` of its folder), the project, `facts` of its summary
(length, events, boots) and its size; its tags are the panics, exceptions
and alarming boot reasons (watchdog, brownout, a reset after a panic). The
summaries are read on the background executor after each listing, only for
files whose size changed, and cached in the store (`Store::summary_of`), so
a row says "reading…" only the first time. A click opens the recording
(`ShowRecording`), Play opens it and plays it (`PlayRecording`), and the row's
menu has Rename… (`RenameRecording`: the recording's page with its title in
edit), Show in Finder and Delete… (`ConfirmDeleteRecording`). Delete asks
first, in a `Modal` naming the recording, because the file is removed for
good; the workspace closes its page if it is open, `Store::delete_recording`
calls `recording::delete` on the background executor and raises
`RecordingDeleted`, a toast. The header is the title and Open file…; under it,
only when there are recordings, one line says how many, their size and
what Settings keeps, with Settings (`ShowRecordingSettings`, the settings
window at Recordings). The page explains nothing it does not need to: an
empty one says only to record a running project or a board's monitor.

**Replay.** File > Open Recording…, the page's Open file…, the palette's
"Open recording…", a row and the saved toast's Open open a
`replay::Replay` in its own page, `Page::Recording(ReplayId)`, under
Recordings in the crumb bar; a recording opened twice reuses its page. The
replay reads the file with `recording::open` on the background executor
and shows all of it at once (`Playback::Shown`) in an unbounded `Console`,
so a long recording can be read like a log; nothing is paced until Play.
Play clears the console and plays the events from the start through
`monitor::play_at` at the chosen speed (1×, 2×, 5× or 10× the recorded
gaps), with each entry at the time it was recorded; Pause stops the worker
at its position, Resume starts a new one there, changing the speed while
playing restarts the worker at the same position, and Show all delivers the
rest at once. The strip says where playback is (`00:41 of 02:13`, with a
progress bar). The page's header is the title (the name, else "Recording
from today at 14:03"; a click or Rename edits it in place, Enter saves it
through `recording::rename`, Escape is `CancelRecordingRename` in the
`RecordingRename` key context), Show in Finder, Delete… and Close; Rename
and Delete are offered only for recordings under ~/.espx/sessions, so a
file opened from elsewhere gets no `.toml` beside it. Under it the board,
project, time, `facts` and size, and the problem tags. "Jump to" has a
button per kind of moment (panics, exceptions, boots, unplugs, with their
counts) that reveals the next one, wrapping around. Under them the
`ui::Timeline` is the scrubber, shown for every loaded recording: the track
draws every moment (up to 400) at its time, red for a crash, amber for an
alarming boot, each with a tooltip and a click; hovering shows a hairline
and the time under the pointer, and pressing or dragging anywhere on the
track moves the handle and seeks when the button is released
(`Replay::scrub`), the drag followed outside the track through gpui's
`on_drag_move`. Seeking while playing or paused goes to that time in either
direction (backwards clears the console and delivers everything before
it) and keeps playing or stays paused, with the output following again;
while everything is shown it sets the replay's cursor, reveals the entry
at that time, and Play becomes "Play from 01:12", delivering what comes
before at once and pacing from there. The handle is the playback position,
else the cursor, else the end; Show all from a pause keeps the position as
the cursor. A jump `seek`s: during playback a moment not yet played is
delivered at once with everything before it, and `OutputView::reveal`
scrolls to its entry (`Replay::sequence_of`, the console sequence of an
event index), highlights it and turns Follow off. Close (`CloseRecording`)
drops the replay and goes back to Recordings.

**New project.** Cmd-N, File > New Project…, the New project card on Home,
the get-started guide and the palette dispatch `NewProject`; the workspace
creates a `NewProjectDialog` entity and subscribes to its `DismissEvent`
like the palette. The dialog is a `ui::Modal` whose body is `FormField`s:
Name (focused; `scaffold::check_name` as you type, and
`scaffold::check_location`'s `ProjectExists` under it), Location (a
`TextInput` with `~` for the home folder, a full path required, Choose…
opens the folder picker; it defaults to the parent of the newest recent
project, else `~/code`), Chip (a `Select` over `chips::CHIPS`, preview
silicon marked, defaulting to the chip of the first attached board the
catalog identifies), Board (optional, `boards::BOARDS`; choosing one sets
its chip, choosing another chip clears it), Bind to (optional: Don't bind
or one of the attached boards, by label and port; the chosen board's id
becomes `NewProject.board_id`, so `scaffold::create` writes `espx.toml`
with `[board] id` exactly as `espx new --board-id` does), a Callout for Xtensa chips
(warning unless doctor saw the `esp` toolchain), and the `TEMPLATE`
switches (panic backtraces on by default, defmt, embassy with
`unstable-hal`, heap allocation), which become esp-generate options.
Create calls `Creation::start`, which runs the CLI's `espx new` flow
headless: `scaffold::resolve(chip, board)` then `scaffold::create` with
`interactive: false` and `Sink::Cancellable`, on the background executor.
`scaffold::create` itself checks the name and location first, creates the
location folder if it is missing, and removes the half-made project folder
when esp-generate fails or is stopped, so the CLI gets the same checks.
While it runs the fields are disabled (`TextInput::set_disabled`) and a
Callout shows the step and esp-generate's last line; Stop sets the cancel
flag (esp-generate's process group is killed), closing the dialog does the
same (the `Creation` cancels on drop), and a failure is an error Callout
with the core's message. On success the dialog calls `Store::open_dir` and
dismisses itself, so the project joins the sidebar and its page opens.
Tab and Shift-Tab move through the window's tab stops but are kept inside
the dialog (`FocusHandle::contains_focused`), because gpui has no focus
trap.

**Recent projects.** The store keeps a `state::DesktopState` read from
`~/.espx/desktop-state.toml` at start. Every opened project moves to the
front of its `recent` list (at most `RECENT`) and closing a project takes
it off; each change is saved synchronously, staged as
`desktop-state.toml.new` and renamed (`settings::save`), like the
settings. It is a separate file from `desktop.toml` because it is the
app's memory, not something a person edits; a file that does not parse is
treated as empty. With `layout.reopen_projects` on (the default, Settings >
Layout > Reopen projects at launch) `Store::new` opens the list oldest
first on the background executor, without moving the page, and drops
folders that are gone or no longer hold a Cargo.toml. Home's project cards
show the run session's last phase when the project has one, and an
Ellipsis `DropdownMenu` with Reveal in Finder (`cx.reveal_path`) and Close
project.

**The app bundle.** The app ships as `espx.app`, built by
`scripts/bundle-desktop --cli <espx> --out <dir>` on an Apple silicon Mac:
`cargo build --release --locked -p espx-desktop`, then
`Contents/MacOS/espx-desktop` (the executable), `Contents/MacOS/espx` (the
CLI it is given, which must report the workspace version, so it comes from
the same commit), an `Info.plist` (bundle id `dev.espx.desktop`, name
`espx`, the workspace version, macOS 11 or later) and
`Contents/Resources/espx.icns`. It signs the bundle ad hoc (`codesign --force
--deep -s -`, then `--verify --strict --deep`, the same check
`bundle::install` makes before it swaps an update in) and writes
`espx-<version>-macos-arm64.zip` (`ditto -c -k --keepParent`, so the zip's
root is `espx.app/`) and a `.dmg` holding the app and an `/Applications`
link, the release contract's two desktop files. The icon is committed, not
built: `scripts/make-icon` renders espx.dev's mark (the favicon's two
strokes) on a light rounded square with `rsvg-convert` at every iconset size
and packs them with `iconutil`; run it again only to change the icon.
Inside the app `bundle::running_app()` is the `.app`, and
`clients::Machine::espx()` finds the bundled CLI beside the executable when
`~/.espx/bin/espx` is missing, so agents connect to it. Install Command Line
Tool (the espx menu, the palette, Settings > About > Command line tool, and
the Agents page when no CLI is found) runs `bundle::link_cli` on the
background executor: `~/.espx/bin/espx` becomes a link to the app's CLI, so
a terminal runs the same espx and it updates with the app; the result is a
toast. It is offered only while running as an app and the link is not
there yet (`updater::CliLink`); from `target/` the settings row says it
comes with the installed app.

**Updating the app.** `updater::Updater` is Zed's auto-updater: one global
entity (`updater::init` in `main`, `Updater::global`) whose `Status` the
settings window, the palette and the status bar read and whose
`UpdaterEvent`s the workspace turns into toasts. From `target/` it is
`NotBundled` and does nothing; Settings > About says so. In an app it checks
`update::check(Product::Desktop)` on the background executor ten seconds
after launch when a check is due and then once a day (`due`, `next_check`:
the last check's time is `update_checked` in `desktop-state.toml`, so a
relaunch within 24 hours does not check again; the schedule wakes at least
hourly), while `updates.check_automatically` is on. A newer release (the
core's strict `available`; the server never offers a yanked one) is
downloaded with `update::download` into `update::workdir(Product::Desktop)`
(sha256, then the minisign signature and its trusted comment), installed
with `bundle::install` over the running app's bundle, which keeps running
from the old inode, and the work folder is removed. `Ready` then raises
"espx <version> is ready" with Restart to update, which `Expiry::Auto` keeps
on screen, and puts Restart to update in the status bar; the bundled CLI
was replaced with the bundle. Restart (`RestartToUpdate`) is
`bundle::relaunch` and quit: a detached shell waits for this process to
exit and `open`s the app again, passing `ESPX_HOME`, `ESPX_BASE_URL` and
`ESPX_TOOLS_URL` on with `open --env` because LaunchServices does not
inherit the caller's environment. Check for Updates… (the espx menu, the
palette, Check now in Settings > About) is a `Trigger::Manual` check: it
shows a loading toast that becomes "espx is up to date", the ready toast, or
the failure in `wording::error`'s words. An automatic check stays quiet
unless it found an update (`tells`), so a laptop that is offline does not
toast every day; its failure still shows in About. Once an update is ready
nothing is checked again until the restart. To rehearse against a staging
server, open the app with `open --env ESPX_BASE_URL=<server> espx.app`.

**Overlays.** The workspace owns at most one popover (the status bar's
toolchain, board and agents items toggle `TogglePopover`), one
dialog (the erase confirmation, raised by the `ConfirmErase` action) and a
stack of toasts (see Toasts). The workspace builds the
popover and hands it to the `StatusBar`, which anchors it to the item that
opened it (`anchored()` in a zero-size box at the
item's top edge, deferred so the status bar's clipping does not cut it): the
toolchain popover's left edge on the item's left edge, the board and agents
popovers' right edge on their item's right edge, 4 px above the bar, shifted
to stay 8 px inside the window, so it follows the item when the window
resizes. Behind it the workspace puts an occluding backdrop: a left or right
click outside a popover, on its own item included, or on the dialog's scrim,
or Escape (`Dismiss`), closes them. A right mouse down on the toolchain,
board or agent item or on the theme button opens a `ui::ContextMenu` at the
pointer (flipped to stay in the window): Check again, Install or Update
(only when the toolchain is incomplete or outdated and setup is not running)
and Show toolchain; Reset and Erase… (not while a board task runs), Rename
(`RenameBoard`: the board page with `BoardView::start_rename`), Open monitor,
Copy port and Copy board id, for the first attached board, and no menu with
none; Open AI agents page and Connect <client> for each connectable client;
Light, Dark and Follow system, checked by `appearance.theme`. Entries
dispatch the workspace's actions (`MenuEntry::action`) or write the
clipboard or the setting, and the menu closes like a `Select` menu, on
Escape or a click outside.

**Toasts.** The shape is Base UI's Toast: parts, a viewport that owns the
stack, and a manager. The design system has both halves, because neither
knows anything about espx. `ui::Toast` is the parts as a builder: a title,
an optional description, a `Severity` (its icon and status colour) or
`loading` (a spinner), an icon override, `ToastAction`s and a close button
(shown when `on_close` is set). A `ToastAction` is a label and a boxed
`Action`, dispatched with `window.dispatch_action` like `MenuEntry::action`
and then the toast closes (in that order: dispatching captures the focused
element, which closing would move), so a toast never reaches into the
workspace: the
workspace's own handlers (`Navigate`, `OpenMonitor`, `ResetBoard`,
`ConfirmErase`, `ReadBoardInfo`, `RunAgain`) receive it. The icon and the
close button sit in a box one title line high (the toast sets a 20 px line
height), so they line up with the first line of a title that wraps. Being
`Clone`, the same value is what the gallery renders in place and what the
manager stores.

`ui::ToastManager` is an entity that renders its own stack (the workspace
places it, 12 px from the right and above the status bar, and renders it
as a child view, so a timer tick re-renders only the stack). `add` returns
a `ToastId`, `update` replaces a toast's content in place and starts its
timer again, `close` removes it, and `promise` shows a loading toast, awaits
a future and replaces the toast with what `settle` makes of the result. The
timing is Zed's toast layer: each toast keeps a `Countdown` (the time left
and when it started) instead of a fixed timer, and the manager pauses every
running countdown while the pointer is over the stack, a toast has focus or
the window is inactive, and starts them again with what was left, at least
800 ms. `Expiry::Auto`, the default, keeps errors, loading toasts and toasts
with an action until they are dismissed, because their whole point is the
next step; anything else gets `notifications.duration`. `Expiry::Timed`
forces the setting's duration: a plugged-in board and a connected client
use it, because their actions only save a trip to a page that is in the
sidebar anyway. At most `limit` toasts (3) show; older ones wait, without
their timers running, until there is room. At rest the stack is a pile, the
newest in front and the next two as edges peeking above it (the front
toast's height, inset and stepped up), and hovering or focusing it lays
them out as a column, newest at the bottom, with "N more" above when some
wait. F6 (`FocusToasts`, bound with no context; the workspace and the
gallery call `toggle_focus`) moves focus to the newest toast's first action
or its close button and back to where it was; inside a toast Tab and
Shift-Tab (`NextControl`, `PreviousControl`; gpui binds no Tab of its own)
cycle through the stack's buttons, top to bottom, and Escape (`CloseToast`
in the `Toast` key context, deeper than the workspace's `Dismiss`) closes
the toast and moves focus to the next toast, or back. A focus-out while the
window is inactive keeps the focus to go back to, because gpui reports one
when the window loses activation.

`views::toasts::Toasts` is the app half: it turns each event into a toast
and remembers which toast a board, a board task, an agent client and a need
owns, so the later event updates that toast: Resetting, Erasing or Reading
board info becomes the result (an error with Retry, which dispatches the
task's action again), Connecting becomes Connected (Open AI agents page) or
Could not connect (Show details), a board's plugged in toast (Open board,
Open monitor) becomes its unplugged one, and a needs-you toast (Show board,
Run again or Flash again for a run) closes when the need is resolved, which the workspace
checks each time the store notifies. `notifications.board_connections` and
`board_actions` still decide whether board events toast at all.

**The command palette.** Cmd-K, Cmd-Shift-P, View > Command Palette and
the search field in the crumb bar dispatch `ToggleCommandPalette` (Cmd-K is
bound last, so it is the hint the keymap gives). The workspace builds the
list with `command_palette::commands(store, page, travel, cx)`, so it holds
only what applies now (Run and Stop need a project or a busy session, Go
back and Go forward a page to go to, boards and projects come from the
store, the page shown is left out), creates a
`CommandPalette` entity and subscribes to its `DismissEvent` with
`cx.subscribe_in`, which drops the palette and focuses the workspace again.
The palette is Zed's shape: a `ui::Picker` entity owns the query
`TextInput`, the `ScrollHandle` (`scroll_to_item` keeps the selection in
view) and the `Picker` key context (up and down, Ctrl-P and Ctrl-N, Cmd-Up
and Cmd-Down, Escape); Enter is the input's `InputEvent::Submitted`. A
`PickerDelegate` owns the items: it ranks them with `fuzzy::rank`, renders
each match (a `HighlightedLabel` and the key hint the keymap has for its
action, `KeyHint::for_action_in` on the workspace's focus) and confirms by
focusing the workspace, emitting `DismissEvent` and only then
`window.dispatch_action`, so the workspace's handlers receive the action.
Moving the pointer over a row selects it (`on_mouse_move`, not `on_hover`, so
rows scrolling under a still pointer do not), a click runs it, and a click outside closes the
palette. Escape is bound to `Dismiss` only in the `Workspace` context, so
the deeper `Picker` binding wins inside the palette.

**Settings.** `settings::Settings` is one typed struct with a section per
category (`appearance`, `layout`, `output`, `notifications`, `toolchain`,
`boards`, `recordings`, `agents`, `updates`), every field defaulted, held in the `SettingsStore`
global and read through `cx.settings()` (`ActiveSettings`, in the ui
prelude). `settings::update(cx, |settings| ..)` is the only writer: it
replaces the global, which notifies every `observe_global` observer, and
saves `~/.espx/desktop.toml` (`paths::home()`, staged as
`desktop.toml.new`, then renamed) synchronously, because the file is a few
hundred bytes and two writes in flight would race on the staging file.
Parsing never fails the app: the file is read as a `toml::Table`, every key
is checked against the serialized defaults, an unknown key is
`Problem::UnknownKey` and an invalid value (wrong type, `output.max_lines`
outside 100..=20000, `layout.sidebar_width` outside 160..=400, a zero baud) is `Problem::InvalidValue` that keeps the
default for that key only; the settings window shows each as a banner.
Saving overlays the known values onto the table that was read, so keys a
later version wrote survive. A file that is not TOML at all
(`Problem::Syntax`) is never overwritten; changes then apply for the session
only. Every setting is wired: `theme::init` observes the store and applies
`appearance.theme`, `light_theme` and `dark_theme` (Cmd-Shift-D and the status bar's button go through
`theme::toggle`, which writes the setting, so the window's select and the
toggle stay in step); `Workspace` and `SettingsWindow` call
`window.set_rem_size(ui_font_size.rem_size())` in render, so every size in
rems scales; `Icon` stops spinning under `reduce_motion`; the workspace
reads `layout` for the sidebar side (the crumb bar keeps its 80 px
traffic-light padding whenever the sidebar is not on the left), its width
(`layout.sidebar_width`, see Resizing the sidebar) and the status bar; the get-started guide's Hide writes
`layout.get_started`; `RunSession` reads `output.max_lines` when it applies
updates and takes `RunOptions` (`clear_on_run`, `boards.monitor_baud` for
`hub.share`) from the store, and so does `BoardMonitor`; `OutputView` follows
output and shows timestamps (and their clock) per `output`; the store's poll lists ports with
`board::ports(boards.all_ports)` and skips the plug/unplug diff on the poll
where that flag changed; the toasts check `notifications` and the manager
reads `notifications.duration` when it adds or updates a toast;
`ConfirmErase` erases at once when `boards.confirm_erase` is off;
Home's Projects section reads `layout.projects_view` (its toggle writes it);
`layout.reopen_projects` decides whether `Store::new` reopens the recent
projects;
`toolchain.check_at_launch` decides whether `Store::new` runs the doctor
checks (`Store::checking_toolchain` tells "checking" from "not checked");
the agent item in the status bar follows `agents.status_bar`;
`recordings.record_runs` arms every run to record, and `recordings.keep`
and `recordings.space` are the `recording::Keep` that listing the
recordings prunes with; `updates.check_automatically` (Settings > About >
Check for updates automatically) starts or stops the updater's daily
schedule as soon as it changes.

**The settings window.** `settings_ui::open` (Cmd-, or espx > Settings…)
focuses the existing `SettingsWindow` or opens a second gpui window with a
transparent titlebar. The search field (`ui::TextInput`, focused on open)
filters `page_data::items()` by title and description, case-insensitively;
with a query the navigation lists only categories with matches and the page
shows every match grouped by category, and choosing a category scrolls to
its group (`ScrollHandle::scroll_to_item`). Up and Down move between
categories while the search field or the navigation has focus, Tab and
Shift-Tab move through the search field, the navigation, switches and
selects, Escape clears the search, Cmd-W closes the window. Each
`SettingItem` has a `Control`: `Switch` and `Select` take a `Field` of
plain `fn` pointers into `Settings` (a `Presets` table of values and labels
for selects), `Theme` is a select over the registry's themes of one
appearance (Appearance has Mode, Light theme, Dark theme and Your own
themes, whose Show folder creates `~/.espx/themes` and reveals it), and
`Button`, `Value`, `Path` and `Link` cover the Toolchain, Agents and About
rows. Buttons that act on the main window (check the
toolchain, show the toolchain or agents page) dispatch the workspace's own
action into its window (`dispatch_to_workspace`). `ui::Switch` and the
`ui::Select` trigger prevent the focus that a mouse down would give them, so
the focus ring appears only for keyboard focus; a select's menu takes focus
while it is open, behind a transparent backdrop that closes it on any
click, and gives focus back to whatever had it. The trigger opens on a key
binding (`MenuTrigger` context) and ignores gpui's keyboard clicks,
because Enter in the menu is handled on key down and its key up would
otherwise reopen the menu.

**The design system.** Views build UI from `crate::ui` components, not raw
`div`s with literal colours: `Label`/`Headline` for text (sizes in rems
through `rems_from_px`, so a later UI scale applies everywhere), `Icon` with
an `IconName`, `Button`/`IconButton`/`ButtonLike` (`ButtonStyle` filled,
outlined or subtle; `ButtonSize` large, default or compact), `List` and
`ListItem`, `Details`, `Card`, `Banner` with a `Severity` (pages) and
`Callout` (dialogs, no outer margin), `EmptyState`, `CopyField`,
`Indicator`, `FormField`, `SwitchField`, `Select`, `DropdownMenu` and `SplitButton` (one
menu implementation in `ui/menu.rs`), `Modal`, `Checklist`, and `KeyHint`
for a shortcut. A shortcut is never a glyph string: `KeyHint` draws it the
way macOS menus and Zed's `KeyBinding` do, Control, Option, Shift and
Command in that order as icons, then the key (Return, Escape, Backspace,
Delete, Tab, Space and the arrows as icons, anything else as uppercase UI
text), every key in a box of one size so they share a baseline, the
keystrokes of a chord a small gap apart. Take it from the keymap where there
is an action (`KeyHint::for_action_in`, `Button::key_binding`), so the hint
cannot drift from the binding; `KeyHint::new("enter")` is for keys that are
not actions. A button whose own task is running (Install, Install
Xtensa toolchain, Reset, Erase, Read board info, Connect) is `busy`: the
spinner replaces its icon and it ignores clicks; buttons a running task
merely blocks stay `disabled`. The store's `setup_xtensa` says which install
button the running setup belongs to. Components are builders: `new` takes what is
required, `#[must_use]` methods set the rest, shared behaviour comes from
the `Clickable`, `Disableable` and `Toggleable` traits, and several
booleans become an enum (`ButtonWidth`, `LabelFont`). Text and icon colours
are a semantic `ui::Color` (`Muted`, `Placeholder`, `Error`, `Chrome`, ..),
resolved against the active theme when the component renders; layout code
that needs a raw token reads `cx.theme().colors()` or `.status()`. A new
component goes in the `ui/` file of its kind and onto the gallery
(`examples/gallery/main.rs`), so both themes can be checked in one place. The
design system is the package's library rather than modules of the binary
for the same reason Zed keeps `ui` in its own crate and the storybook in
another: a component's builder methods are its API, and some are used only
by the gallery, so as private modules of the app they would be dead code
once the gallery left the binary. A closure that must outlive the
render (a click handler built in a helper) captures a `WeakEntity`, not the
`Context`: `cx.listener` called inside a helper ties the handler to the
context's lifetime and does not compile. `h_flex()`/`v_flex()` replace
`div().flex()..`.

**Density.** Spacing comes from `ui::Spacing` (2, 4, 6, 8, 12, 16, 24 and
32 px), not literals, so the app's density is tuned in one place; the
balance is Zed's, not the full-screen mock's: 40 px crumb bar, 28 px status
bar, 208 px sidebar, 28/26/22 px buttons, 42 px list rows, 24 px page
margins and 18 px page titles at the default 1000×680 window. `ui::Page`
owns the margins (`Page::MARGIN` left, right and top, `Page::BOTTOM` below)
and every page uses it, so they are uniform; the column is left-aligned and
at most `Page::MAX_WIDTH` (960 px) wide, laid out as a `flex_1` child of a
flex row so its width is definite. What runs the full width outside a
`Page` lines up with it too: `TabBar` pads by `Page::MARGIN` less
`Tab::PADDING`, so tab labels start on the margin; `StatusStrip` sits on the
margin with 12 px above and 8 px below; the output toolbar, its rows, crash
blocks and the problems list use `Page::MARGIN`. A text input is the large
button's height (`ButtonSize::Large.height()`, 28 px), and a button beside
one is `ButtonSize::Large`. A disabled button takes the quiet element
background, the plain border and disabled text, never an opacity (gpui
fades the border and the fill separately, and their overlap shows as a dark
ring). Containers that stack rows (`List`,
`SettingGroup`) are `v_flex()`, as Zed's `List` is. Rows that
end in an action give it `ListItem::end_width(px(ListItem::ACTION_COLUMN))`
so the actions of every list on a page share one column. The window
cannot be made smaller than 720×480 (the settings window 620×400): below that
the project page has no room for output. The status
bar has its own `status_bar_background` and a `border_chrome` top border so
it does not merge with the sidebar. Below 900 px of window width the status bar
drops its faint detail text (`Parts::detail`), and its leading and trailing
groups clip instead of pushing the fixed icon buttons out of the window.
A flex item's automatic minimum width is its content's, so any container
that may hold non-wrapping text (`Label::truncate`, `CopyField`, a path)
is `min_w_0`, and so is `ui::Page`; without it one long line widens the
whole page past the window instead of truncating. A column of text that
may wrap beside a control (`ListItem`, `SettingRow`, `Banner`, `Callout`,
`SwitchField`, `ChecklistItem`) is `w_full().min_w_0()` with the control
in a `flex_none` sibling, the way Zed's settings rows are built. A
truncated label (`Label::truncate`) is Zed's: its container is `min_w_0`,
`overflow_x_hidden`, `whitespace_nowrap` and `text_ellipsis`, so flexbox
shrinks it to the room there is and gpui ends the line with `…`. In the
crumb bar the project's path is `flex_1` (a zero basis), so the project
name keeps its width first and the path gets what is left. `StatusStrip`
does the same with its detail, and it sits at `Page::MARGIN` with the "needs
you" banners' top spacing, so the two line up. Section and page descriptions
are `Label::description`: gpui has no `text-wrap: balance`, so the `Prose`
element shapes the text at the width it is given (capped at 65 times the
width of `0`), keeps that line count and binary-searches the narrowest width
that holds it, in its measure, so it rewraps when the window resizes.
The Home guide keeps its descriptions short for the same reason
(`Toolchain::missing_summary`: "Missing 2 RISC-V targets"); the full list
is on the Toolchain page.

**Resizing the sidebar.** The workspace draws a 6 px handle over the
sidebar's inner edge (deferred, so it sits above the content, and occluding
what is under it), Zed's dock handle. Dragging it carries a `DraggedSidebar`;
the root's `on_drag_move` turns the pointer into a width with
`settings::sidebar_width_for` (the smallest whole width in
`SIDEBAR_WIDTHS`, 160 to 400 px, that reaches the pointer, never leaving the
content less than 400 px), held in `Workspace.sidebar_resize` while the drag
lasts, and the drop (on the handle or anywhere in the window) writes it to
`layout.sidebar_width`, so the file is written once per drag, not per mouse
move. A double click on the handle, or Reset in Settings > Layout, goes back
to 208 px. The same clamp applies at render, so a sidebar never squeezes the
content of a window made narrower after the resize.

**Text input.** `ui::TextInput` is the one text field. It implements
`EntityInputHandler` and paints its line through `TextLine`, so IME
composition (marked text), dead keys and the character palette work, and
all editing is actions in the `TextInput` key context (`bind_keys` from
`main`). Boundaries are char boundaries, not grapheme clusters: grapheme
segmentation would need a new crate. The text helpers (boundaries, words,
UTF-16 offsets) are free functions over `&str` with unit tests. A view owns
the input entity, subscribes to `InputEvent` and renders it inside
`ui::InputField`.

The caret blinks like Zed's `BlinkManager`: 500 ms shown, 500 ms hidden,
while the input is focused, enabled, its window active and
`appearance.reduce_motion` off; otherwise it is steady. Render decides:
it starts the blink task (`spawn_in`, a loop of timer and `update_in`, so it
ends with the entity) when blinking should run and none is, and drops it
when blinking should not run, which a focus change reaches because
`window.focus` refreshes the window; window activation is observed so it
reaches render too. Every edit, caret move or selection change
(`caret_moved`) shows the caret and drops the task, so the cycle restarts
from visible on the render that follows and typing never hides the caret.
A tick that finds the input unfocused shows the caret and ends the task, so
an input that stops being rendered while focused does not keep a timer
running. Text wider than the field scrolls horizontally: the entity keeps
`scroll`, `TextLine`'s prepaint recomputes it every frame with
`scroll_to_caret` (the least change that brings the caret, the selection's
moving end, fully into view, clamped so the text's end never leaves a gap
at the right), paints the line, caret and selection shifted by it, and the
parent's `overflow_hidden` clips. Hit testing (`index_for_position`, so
clicks and drag selection), `bounds_for_range` (where the IME puts its
window) and `character_index_for_point` all add or subtract the same
offset.

**Themes.** `theme::Theme` is a set of semantic tokens (`ThemeColors`:
background, surfaces, ghost elements, borders, text, chrome text, accent;
`StatusColors`: success, warning, error and their backgrounds), with a
Stone light and a Stone dark palette. The active one is a gpui `Global`
read through `ActiveTheme::theme`. It starts as the system appearance and
follows it (`observe_window_appearance` calls `theme::system_changed`);
the sun/moon button in the status bar, View > Toggle Dark Mode and
Cmd-Shift-D call `theme::toggle`, which pins the other appearance, or goes
back to following the system when the toggle lands on the system's own.
Changing it replaces the global and calls `cx.refresh_windows()` (which
also re-renders the cached views). A new colour is a new token with a
value in every built-in theme, light and dark, never a literal in a view.

Themes come in families, as in Zed: a theme has a `name` and an
`Appearance`, and `theme::Registry` holds the built-in ones
(`theme/palettes.rs`: Stone, Fern, Graphite, Heather and Tide, each a light
and a dark version) and then the user's, found by name and appearance,
case-insensitively. `appearance.theme` stays the mode;
`appearance.light_theme` and `appearance.dark_theme` name the theme each
appearance uses (Stone by default), so following the system switches
between the two chosen themes. `theme::toggle` changes only the mode, never
the chosen themes. The global keeps the registry, the system appearance, an
optional preview and the problems, and `apply` resolves the active theme
from them whenever the settings, the system appearance, the registry or the
preview change, refreshing the windows only when the theme or the problems
differ. A name no theme has is `theme::Problem::UnknownTheme` and Stone is
used for that appearance.

The palettes were made for contrast, and `theme.rs`'s test checks every
built-in theme with WCAG's ratio, translucent tokens composited over what
they sit on: text 7:1 and muted text, the accent and the status colours
4.5:1 on the background, the surfaces, the element and status bar
backgrounds and the hover and selected rows (status colours also on their
own tinted background), placeholders 3:1 (Graphite, the high-contrast one,
asks 7:1 of muted text and 4.5:1 of placeholders), `text_inverse` 7:1 on
`text` (the filled button) and 4.5:1 on each status colour (a strong tag),
the focus ring 3:1 on the surface and the background, and the six series
colours of the plot (`ThemeColors::series`, tokens `series_1` to
`series_6`, one categorical order for every light theme and one for every
dark one, checked for colour-blind separation) and the first 54 colours
`Theme::series` generates after them 2.5:1 on the background and the
surfaces; the legend names every line in text colours, so a series is
never told apart by colour alone. Disabled text and
borders are not checked. Stone's light placeholders, status colours and
focus ring and its dark placeholder, accent, error and focus ring were
darkened or lightened to pass; nothing else of Stone changed.

People's own themes are TOML files in `~/.espx/themes` (`theme::folder()`),
read with the workspace's `toml` at launch, each time the settings window
opens and each time the theme selector opens (`theme::reload`). A file is
one family: an optional `name` (else the file's stem) and a `[light]` and
a `[dark]` table, either optional, of tokens by their field name
(`background`, `text_accent`, `success`, ..), each `"#rrggbb"` or
`"#rrggbbaa"`; a missing token is Stone's. Mistakes never stop the app:
TOML that does not parse leaves the file out, an unknown key or a value
that is not a colour is ignored (Stone's colour stays), a file with neither
table adds nothing, and a theme whose name another theme of that appearance
already has is left out (built-ins win, then file name order). Each is a
`theme::Problem` that the settings window shows as a banner beside
desktop.toml's, with Show file.

**The theme selector.** Select theme… in the palette, View > Select Theme…,
the status bar theme button's menu and Cmd-Shift-T dispatch `SelectTheme`.
Zed's chord, Cmd-K Cmd-T, does not fit: gpui holds a keystroke that starts
a longer binding for up to a second (`PENDING_INPUT_TIMEOUT`) before it runs
the shorter one, so Cmd-K, the palette's own binding, would open the
palette a second late. `Workspace::toggle_theme_selector` reloads the themes
and shows a `ThemeSelector` in the palette's layer (`PaletteLayer` holds
either as an `AnyView`, so Escape, `Dismiss`, a click outside and opening
the palette close it the same way). It is a `ui::Picker` over the themes of
the appearance on screen, with the one in use selected and checked. Every
move of the selection (arrows, typing, the pointer) calls
`theme::preview`, which shows that theme in every window without writing
the setting; Enter calls `theme::choose`, which writes `light_theme` or
`dark_theme`. The selector clears the preview when it is released
(`cx.on_release`), so any way of closing it without Enter goes back to the
theme from before, and after Enter the setting already names the previewed
theme. `PickerDelegate::selection_changed` is the picker's hook for this.

## Adding things

**A new command:** put the behavior in `espx-core` first (a function that
returns data, or takes a typed progress callback if it has steps). Then add
the variant to `cli.rs`, a `run()` in `crates/espx-cli/src/ops/` that calls
it, wire it in `main.rs`'s `match`, and add printing to `output.rs` if it
reports anything structured. Follow `ops/flash.rs` for the project shape and
`ops/info.rs` for the "ensure tool, call, print" shape.

**A new MCP tool:** an argument struct in `espx-mcp/src/params.rs`, an entry
in `catalog::tools()` with honest `readOnly`/`destructive` hints (add it to
`catalog::JOBS` if it can take longer than a few seconds), a function in
`tools.rs` returning a `Reply` with a one-paragraph summary, and an arm in
`server::run_direct` (or `job_call`). Anything that touches a board resolves
it with `Call::target`, passes `Call::allow` for flash, erase and reset, and
gives the hub `Call::holder()`. Bump the tool count in `catalog`'s test and
`tests/mcp.rs`.

**A new chip:** the table in `chips.rs`. Mark preview silicon `stable: false`,
set `arch` and the bare-metal `rust_target` triple (`riscv32imc` for C2/C3,
`riscv32imac` for C6/H2 class, `xtensa-<chip>-none-elf` for Xtensa). The
table is exactly what esp-generate supports, so check `esp-generate --help`
first; the P4 is omitted until it appears there. New chips also belong in the
README's supported-chips list.

**A new tool:** add a `Tool` variant, its upstream asset in
`scripts/mirror-tools`'s `UPSTREAM`, and run that script for it.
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

- gpui is Zed's own, from git, pinned to one commit of Zed's `main`
  (`rev` in the root `Cargo.toml`); the crates.io release (0.2.2) mis-measured
  text, so truncated labels painted lines shaped for another width (the
  whole text clipped without an ellipsis, or only `…`) and wrapping rows
  got the height of one line. The pinned commit, 58e29b6 (10 November 2026),
  is the last before a series of renderer rewrites (shader, batching,
  clipping and depth-buffer changes, #66806 to #66898); move the pin
  deliberately, check both windows in both themes, and update this line.
  Zed's gpui is two crates: `gpui` (elements, layout, text) and
  `gpui_platform` (`gpui_platform::application()` creates the
  `Application` for the current OS). Its platform features are opt-in, as
  in Zed's own `crates/zed`: `font-kit` (without it macOS renders no text
  at all), `wayland` and `x11`, and `runtime_shaders`.
- gpui is built with `runtime_shaders`: its Metal shaders are compiled when
  the app starts instead of by its build script, which needs the `metal`
  compiler that only a full Xcode install has (the Command Line Tools lack
  it). On Linux gpui needs the X11 and Wayland development libraries
  (`libxkbcommon`, `libwayland`, `libxcb`) to build, and `cargo build
  --workspace` builds it. The desktop binary has no `output.rs`: its one
  line of terminal output, a window that could not open, is written to
  stderr from `main`, and nothing in it reads stdin.
- gpui turns on `serde_json`'s `preserve_order`, and cargo unifies features
  across everything one command builds, so without care a `--workspace`
  build and a `-p espx-core` build would disagree on JSON key order (and
  regenerate `schema/espx.json` against each other). The root
  `[workspace.dependencies]` therefore enables `preserve_order` for every
  crate: `serde_json::Map` keeps insertion order everywhere, and the schema
  lists properties in declaration order. It also makes `Map` larger, which
  is why `Reply.data` in `espx-mcp` is boxed (`clippy::result_large_err`).
- Each scrolling page has its own scroll container id (`Workspace::scroll_id`):
  gpui keeps scroll offsets per element id, so one shared id made a page
  open at the previous page's offset.
- Launched from `target/`, the app is a bare binary, not a `.app` bundle, so
  macOS names it `espx-desktop` in the menu bar and the Dock.

- rmcp 3.9 targets MCP 2026-07-28 but negotiates older versions in
  `initialize`; the pipe tests speak 2025-06-18. On 2026-07-28 results carry
  `resultType` and a request without `initialize` must send its own `_meta`,
  which rmcp checks. `ServerConfig`, `CallToolResponse` and the `*Response`
  enums are this version's names; `Tool` and `ToolAnnotations` are
  `#[non_exhaustive]`, so build them with their constructors.
- The pipe tests in `crates/espx-cli/tests/mcp.rs` run the real binary with
  `ESPX_HOME` pointing at shell-script tools (a `cargo` whose JSON build
  sleeps, or reports E0425 when a `broken` file exists), because `env::get`
  is memoized per process. The hub still sees the real serial ports, so
  those tests assert nothing about what is attached.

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
- On macOS a WCH bridge (CH343, CH9102; VID `1A86`) without WCH's own
  driver runs on Apple's CDC driver (the port is `cu.usbmodem…`, not
  `cu.wchusbserial…`), which corrupts large writes: sync and register reads
  work, the monitor reads fine, but every stub upload (`MemData`) and every
  flash block (`FlashData`) fails, `Other (0x1)` in espflash 4.5 and
  `Received message has invalid CRC` in 4.7, at any baud and with
  `--no-stub` too. Install WCH's driver, or use the board's native USB port.
- WCH's macOS driver does not pass a change of DTR alone on to the chip: going
  from both lines on (how macOS opens a port) straight to "RTS only" by
  dropping DTR leaves EN high, so the board is not reset. `monitor::reset_board`
  therefore drops both lines, then pulses RTS, which resets a bridged board
  (on the S3 that is `rst:0x1 (POWERON)`, an EN reset) and native USB alike.
  espflash's tight reset passes through both-off too. A bridged S3 keeps its
  port through deep sleep, so `recording-s3-deepsleep.jsonl` has the
  `DSLEEP` wakes the C6's native USB loses; `recording-s3-poweron.jsonl` is
  the EN reset.
  `espflash::PortWarning::of` flags that pairing from the port alone (VID
  `1A86` on a `usbmodem` path, macOS only) as `Port.warning`, worded as
  likely, not certain; `devices`, `doctor`, the MCP `devices` summary and the
  desktop's board page and plugged-in toast show it. A flash or board-info
  that hits it anyway is `Error::UploadCorrupted` (`recover::upload_corrupted`:
  `The bootloader returned an error` on `MemData`, `FlashData` or
  `FlashDeflData` with a corruption kind, not a flash-chip one), made in
  `flash_with_retry` and `espflash::board_error`, never retried and never a
  need. Only the CH343 was tested; other bridges are not flagged.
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
- A Unix socket path is limited to about 104 bytes on macOS (108 on
  Linux). An ESPX_HOME deeper than that cannot hold `hub.sock`: `hub::serve`
  fails to bind, the error is ignored like `HubServed`, and every espx
  process opens boards itself again. `~/.espx` is far below the limit; the
  core tests bind their sockets directly in the temp directory for this
  reason.
- probe-rs's `dap-server` never exits on stdin EOF (see The probe session),
  reads any address the core can reach, including unmapped ones, and
  attaches to an ESP32-C6 as `esp32c3` and reads it correctly: the chip
  name only picks the debug sequence, so a wrong RISC-V name is not an
  error. espx sends the chip it resolved and never guesses.
- `resolve_dir` falls back to the raw path when `canonicalize` fails, so
  non-existent directories still produce a sensible error message downstream.
- `espx monitor` on a defmt board without `--dir` pointing at the project
  prints the boot log and then raw frame bytes after a `warning`: without the
  release binary there is nothing to decode with. Pass `--dir`.
- Never pass espflash `--before no-reset` (or `no-reset-no-sync`) to a C6 on
  native USB that is running firmware: the firmware does not read the USB
  serial port, the sync bytes cannot drain, and on macOS the process hangs
  in the tty close (`ps` shows `E` or `U`, `kill -9` does nothing), with every
  later open of the port hanging behind it. It clears when the chip reads
  the port again: a person pressing BOOT and RESET, a replug, or the
  download-mode DTR/RTS sequence sent as CDC `SET_CONTROL_LINE_STATE`
  requests straight to the USB device (IOKit's `IOUSBHostDevice`, which
  needs no open of the tty), after which the ROM bootloader drains it. So
  there is no honest way to make this board's bootloader fail to answer from
  the host. On a bridged board it is easy: hold RST (EN) while a flash
  starts. On the ESP32-S3 DevKit's CH343 port that gives the retry at 115200
  and then the `download_mode` needs-you, as the app shows it.
- On the C6 the native USB port survives a software reset and espflash's
  hard reset after flashing (measured: no `detached`), but vanishes in deep
  sleep and comes back on wake, possibly under another path on other hosts.
  The hub follows the `BoardId`, not the path. After a flash it resets the
  board itself once it has the port again, so the new firmware's boot log is
  complete and a flashed board boots twice. After a spontaneous
  re-enumeration it never resets (that would undo a wake), and the first
  half second or so of output is lost: the chip prints while the host is
  still enumerating it, and esp-println drops USB output nobody drains.
- No async, no tokio outside `crates/espx-mcp`, which adds `rmcp` and
  `tokio` and nothing else. `crates/espx-desktop` adds `gpui` and
  `gpui_platform` (from Zed's repository, see above), plus the workspace's
  `serde` and `toml` for its settings file and `jiff` for times of day, and nothing else. Dependencies stay minimal (`clap`, `colored`, `dirs`,
  `regex-lite`, `serde`, `serde_json`, `schemars`, `sha2`, `thiserror`,
  `toml` for espx's own config files, `gpui` and `gpui_platform` for the
  desktop app, `jiff` for the desktop app's times of day (without default
  features: `std`, `tz-system` and `tzdb-zoneinfo`, so it reads the system's
  zone and `/usr/share/zoneinfo` and bundles no database on Unix; on Windows, which has no zoneinfo, `tzdb-bundle-platform` bundles it; chosen over `time`,
  whose local offset refuses to work in a multi-threaded process), and
  for the owned monitor `serialport` without default features so Linux needs
  no libudev, `defmt-decoder`, `addr2line` and `object`, and `minisign-verify`
  for the release signatures); prefer `std` or a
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
