# Changelog

## Unreleased

## 0.3.0 (2026-11-23) cli, desktop

### Windows

The espx command, the desktop app and the MCP server run on 64-bit Windows.

#### Added

- [An installer for Windows](/docs/installation#windows), `irm https://www.espx.dev/install.ps1 | iex`, and an app that updates itself in place
- Boards on COM ports: build, flash, the monitor with resets, live memory and pins over USB-JTAG, and one board shared between processes
- `espx setup` installs the Windows tools, and `espx setup --chip esp32s3` [Espressif's Rust fork](/docs/reference/xtensa#windows)
- [A title bar, menus and window buttons](/docs/desktop#on-windows) in the app on Windows
- `espx env` prints PowerShell lines in PowerShell and Git Bash lines in Git Bash

#### Changed

- The app's shortcuts use [Ctrl instead of Cmd](/docs/desktop/settings#key-bindings) on Windows and Linux

## 0.2.0 (2026-11-22) cli, desktop

### Memory inspector and serial plot

See what your firmware puts in flash and RAM, read a running board's memory and pins over USB-JTAG, and chart the numbers it prints.

#### Added

- [The Memory page](/docs/desktop/memory) in the app: the firmware's flash and RAM by section, crate and symbol, the board's partitions and which firmware it runs, its flash as hex, and Variables and Pins tabs that read the running board
- [`espx memory`](/docs/cli/memory): `size` for the release build's flash and RAM, and `partitions`, `firmware` and `dump` for the board's flash
- `espx memory peek` reads a static or an address of a running ESP32-C3, C5, C6, C61, H2 or S3 over its USB-JTAG, and `--watch` follows it
- `espx memory pins` reads every GPIO of a running ESP32-C6 or S3, and `--watch` follows them
- `espx setup --probe` installs probe-rs for those reads, as does Install probe-rs on [the Toolchain page](/docs/desktop/toolchain#memory-and-pins); `espx uninstall --probe` removes it
- [Agent tools](/docs/agents/mcp#memory) `memory_map`, `board_firmware`, `flash_read`, `memory_read` and `pins_read`
- [A plot](/docs/desktop/plot) of the numbers your firmware prints (`temp=21.5 hum=40`, `0.5,1.2,3`), next to the output of a project, a board and a recording, with Split for lines of very different ranges
- `monitor_read` and `run` give agents those numbers as series with their minimum, maximum and last value
- [Error codes](/docs/reference/exit-codes#memory) for memory reads and probe-rs

#### Changed

- The image size is measured against the app partition for the board's flash once the app or the MCP server has read its size, not an assumed 4 MB, and the size line says what it was measured against ([the partition check](/docs/cli/build-and-flash#the-partition-check))

#### Breaking

- `espx setup` downloads its tools from www.espx.dev instead of esparc.arc1.io, at the versions pinned there. Set [`ESPX_TOOLS_URL`](/docs/reference/configuration#environment-variables) to use another mirror

#### Deprecated

- espx 0.1.1 and older, which download their tools from esparc.arc1.io. Update to the latest release

#### Fixed

- Static RAM on the ESP32-S3 no longer counts the RAM the linker reserves for code twice

## 0.1.1 (2026-11-14) cli, desktop

### Rust found from the app

The app finds rustup and cargo when it is opened from the Finder or the Dock.

#### Fixed

- [The Toolchain page](/docs/desktop/toolchain) no longer reports rustup and cargo missing in an app opened from the Finder

## 0.1.0 (2026-11-14) cli, desktop

### First release

Build, flash and debug Rust on ESP32 from a desktop app, the command line or your coding agent.

#### Added

- [Desktop app](/docs/desktop) for Apple silicon Macs
- [`espx` command](/docs/cli/quick-start) for macOS and Linux
- [MCP server](/docs/agents/mcp) for coding agents
- [Panics resolved to file and line](/docs/cli/monitor)
- [Recordings with replay](/docs/desktop/recordings)
- [Agent permissions per project](/docs/agents/policy)
- [Signed releases and self-update](/docs/updating)
- [Nine ESP32 chips](/docs/reference/chips)
