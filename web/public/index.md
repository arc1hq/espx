# esparc

Rust on ESP32. Zero setup.

One binary that installs the esp-rs tools, scaffolds a bare-metal esp-hal
project, then builds, flashes and monitors your board.

## Install

```sh
curl -fsSL https://esparc.arc1.io/install.sh | sh
```

The script picks the build for your platform, verifies its SHA-256 against the
release manifest, and installs to `/usr/local/bin`, or `~/.local/bin` when that
is not writable. `ESPARC_INSTALL_DIR` chooses the directory, `ESPARC_VERSION`
pins a release. rustup with a stable toolchain is the only prerequisite.

## Quick start

### Manually

```sh
esparc setup             # tools and targets, once
esparc new blinky        # an esp-hal project for the ESP32-C6
cd blinky
esparc run               # build, flash, open the monitor
```

Pick another chip with `--chip`. Xtensa parts need Espressif's Rust fork, which
`esparc setup --chip esp32s3` installs.

### With an agent

Paste into Claude Code, Codex, Cursor or any agent with a shell:

> Install esparc with `curl -fsSL https://esparc.arc1.io/install.sh | sh`,
> then read https://esparc.arc1.io/llms.txt for the commands.

Every esparc command is headless, so the agent never gets stuck on a prompt.

## How it works

- Installs: pinned espflash, cargo-espflash and esp-generate, SHA-256 checked,
  in a directory it owns.
- Delegates: builds, flashing and project generation stay with cargo and the
  esp-rs tools. esparc reads serial output for automation, decoded logs and replay.
- Stays out of the way: no config file, no prompts, no daemon unless you
  start one. Built for scripts and agents first, humans with `-i`.

## Build with an agent

- Know the board and API: `esparc boards` lists board models and pin facts.
  Create with `new --board`, then use `deps` and `examples` to read the exact
  esp-hal API your project uses.
- Read what happened: wait for a message with `run --until`, decode defmt logs
  and panic backtraces, or record a monitor session and replay it without a board.
- Share a board: `esparc serve` provides JSON-RPC over stdio or a Unix socket.
  Port leases keep multiple clients from flashing or monitoring the same board
  at once.

## Chips

ESP32, C2, C3, C6, H2, S2, S3. C5 and C61 as preview silicon.

## API

What the CLI and the install script read. Append `.txt` to any path for flat
`key=value` output. No authentication, CORS open to any origin.

```
GET /v1/latest?target=<triple>&current=<version>&version=<pin>
GET /v1/tools?target=<triple>
GET /v1/manifest.json
GET /v1/download/<version>/<file>
GET /v1/download/tools/<tool>/<version>/<file>
```

```sh
curl -s "https://esparc.arc1.io/v1/tools.txt?target=aarch64-apple-darwin"
```

Builds exist for `aarch64-apple-darwin`, `aarch64-unknown-linux-gnu` and
`x86_64-unknown-linux-gnu`. Anything else, Intel macs included, builds from
source.

Source: https://github.com/arc1hq/esparc
