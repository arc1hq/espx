# Changelog

## Unreleased

### Plot what the board prints

Lines of numbers in the serial output become a live chart next to the log, with nothing to configure.

#### Added

- A plot of the numbers your firmware prints (`temp=21.5 hum=40`, `0.5,1.2,3`), next to the output of a project, a board and a recording
- Split lines with very different ranges into one chart each
- Agents get those numbers back as series with their minimum, maximum and last value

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
