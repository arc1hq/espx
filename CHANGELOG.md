# Changelog

## Unreleased

The first release of espx. It began as esparc 1.3.0, renamed to espx and
rebuilt as one Rust core behind three interfaces: the `espx` command, an MCP
server for coding agents and a desktop app for Apple silicon Macs.

### Install and update

- Releases are published at espx.dev: the CLI for Apple silicon Macs and for
  Linux on arm64 and x86_64, and the desktop app for Apple silicon Macs.
  Every file has a SHA-256 and a minisign signature.
- `curl -fsSL https://espx.dev/install.sh | sh` installs the CLI into
  `~/.espx/bin`; `| sh -s -- --desktop` installs the app as well.
- `espx update` replaces the CLI with the latest release after checking its
  checksum and signature. The app updates itself the same way and carries the
  CLI from the same build.

### The espx command

- `espx setup` installs pinned espflash, cargo-espflash and esp-generate into
  `~/.espx/bin`, each checked against a SHA-256, and the RISC-V targets;
  `--chip esp32s3` adds Espressif's Xtensa toolchain through espup.
  `espx doctor` checks the toolchain offline, `espx uninstall` removes it.
- `espx new` creates an esp-hal project with esp-generate, plus an
  `AGENTS.md` for coding agents. `--board` picks a board from the catalog,
  `--board-id` binds the project to one attached board in `espx.toml`.
- `espx build` is always a release build. It shows compiler errors and the
  image size against the app partition, and refuses an image that does not fit.
- `espx flash` shows its own progress, retries once at 115200 baud when the
  bootloader does not answer, and says when the board needs BOOT held or a
  replug.
- `espx run` and `espx monitor` show boot reasons, decode defmt and resolve
  panics and exceptions to file and line. `--expect`, `--reject`, `--until`
  and `--timeout` make them scriptable, with exit codes; `--json` prints one
  event per line; `monitor --record` saves a session that `espx replay` plays
  back.
- With one board attached you never name a port. `espx devices` lists boards
  (`--watch` follows plugs and unplugs), `espx boards name` names one, and
  `espx info`, `espx erase`, `espx clean`, `espx chips`, `espx board <id>` and
  `espx deps` cover the rest.
- espx processes share a board through `~/.espx/hub.sock`: `espx flash` in a
  second terminal flashes the board a running `espx monitor` watches.
- `espx devices` and `espx doctor` warn about a CH343 or CH9102 USB bridge on
  Apple's driver, which corrupts flashing.
- Supported chips: ESP32-C2, C3, C5, C6, C61 and H2 (RISC-V, stable Rust) and
  ESP32, S2 and S3 (Xtensa).

### Coding agents

- `espx mcp` is an MCP server with tools to set up, create, build, flash, run,
  reset, erase and monitor, with symbolized panics and the source lines around
  each frame. Long builds and flashes run as jobs with progress and cancel.
- `espx mcp install --client` adds espx to Claude Code, Codex, Cursor, VS Code
  or Claude Desktop.
- An agent may only touch the boards the project's `espx.toml` allows under
  `[agent]`; erasing is off by default. `espx agent` shows the policy,
  `espx agent set` and `espx agent allow` change it, and `espx log` lists every
  call an agent made.

### Desktop app

- Toolchain status and install, including the Xtensa toolchain.
- Each attached board with its name, pins from the catalog, board info, reset,
  erase and a live serial monitor you can type into.
- Projects: open a folder or create one, then Run, Build, Flash and Clean,
  with the output (level filter, timestamps), the problems and the project's
  crates and esp-hal examples. Open projects are reopened at launch.
- A banner and a Dock bounce when a board needs a person to press BOOT or
  replug it.
- AI agents: connect each client, set what agents may do per project, and
  follow their calls live, with Allow for a refused one.
- Recordings: record a run or a monitor, from now or from the last boot,
  browse them by day and replay them at up to 10x with a timeline of boots,
  panics and exceptions.
- A command palette, a settings window, key bindings, back and forward, five
  built-in themes in light and dark, and your own themes in `~/.espx/themes`.
- The app shares its boards with the CLI and with agents.
