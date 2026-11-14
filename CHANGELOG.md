# Changelog

## Unreleased

## 0.1.0 (2026-11-14) cli, desktop

### First release

espx sets up the Rust toolchain for ESP32, creates esp-hal projects, and builds, flashes and watches the boards on your desk, as a desktop app for Apple silicon Macs, the `espx` command for macOS and Linux, and an MCP server for coding agents. It began as esparc 1.3.0, renamed and rebuilt as one Rust core behind those three.

#### Added

- [An installer](/docs/installation) for the command (`curl -fsSL https://espx.dev/install.sh | sh`) and the app (`sh -s -- --desktop`)
- Signed releases: every file has a SHA-256 and a minisign signature, checked before anything is installed
- [`espx update`](/docs/installation), and an app that updates itself and the command it carries
- [`espx setup`](/docs/cli/quick-start): pinned espflash, cargo-espflash and esp-generate, the RISC-V targets, and Espressif's Xtensa toolchain on request
- [`espx new`](/docs/cli/projects): esp-hal projects from esp-generate, with an `AGENTS.md` and an optional board binding
- [`espx build`, `flash` and `run`](/docs/cli/build-and-flash): release builds with compiler errors and the image size, flash progress, a retry at 115200 baud, and a note when a board needs BOOT or a replug
- [The monitor](/docs/cli/monitor): boot reasons, defmt, and panics and exceptions resolved to file and line
- [Scripting](/docs/cli/scripting): `--expect`, `--reject`, `--until` and `--timeout` with exit codes, `--json` events, and `monitor --record` with `espx replay`
- [Boards](/docs/cli/boards): `espx devices`, names, board info, erase, and one board shared by every espx process
- [The MCP server](/docs/agents/mcp): build, flash, run and monitor for coding agents, with symbolized panics and source lines, and `espx mcp install` for five clients
- [Agent policy](/docs/agents/policy): what agents may do to each project's boards, and `espx log` of every call
- [The desktop app](/docs/desktop): toolchain, boards with a live monitor, projects with Run, Build, Flash and Clean
- [Recordings](/docs/desktop/recordings): record a run or a monitor and replay it on a timeline of boots and crashes
- [AI agents in the app](/docs/desktop/agents): connect clients, set permissions, and follow their calls live
- [Settings](/docs/desktop/settings): a command palette, key bindings, five themes in light and dark, and your own themes
- [Chips](/docs/reference/chips): ESP32-C2, C3, C5, C6, C61 and H2, and ESP32, S2 and S3
