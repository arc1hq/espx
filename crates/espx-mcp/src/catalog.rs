use crate::params;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Effect {
    Reads,
    Changes,
    Destroys,
}

fn tool<T: JsonSchema + 'static>(
    name: &'static str,
    title: &str,
    effect: Effect,
    open_world: bool,
    description: &'static str,
) -> Tool {
    let annotations = ToolAnnotations::with_title(title)
        .read_only(matches!(effect, Effect::Reads))
        .destructive(matches!(effect, Effect::Destroys))
        .open_world(open_world);
    let annotations = match effect {
        Effect::Reads => annotations.idempotent(true),
        Effect::Changes | Effect::Destroys => annotations.idempotent(false),
    };
    Tool::new(name, description, Arc::new(JsonObject::new()))
        .with_title(title)
        .with_input_schema::<T>()
        .annotate(annotations)
}

pub const JOBS: &[&str] = &["setup", "build", "flash", "erase", "run", "flash_read"];

pub fn tools() -> Vec<Tool> {
    use Effect::{Changes, Destroys, Reads};
    vec![
        tool::<params::Nothing>("doctor", "Check the toolchain", Reads, false,
            "Check rustup, cargo, espflash, cargo-espflash, esp-generate and the Rust targets, offline. Run it first; anything missing is fixed by setup."),
        tool::<params::Setup>("setup", "Install the toolchain", Changes, true,
            "Install the pinned esp-rs tools into ~/.espx/bin and the Rust targets (and, for Xtensa chips, Espressif's Rust fork). Idempotent. A job: progress notifications while it runs."),
        tool::<params::Nothing>("chips", "List chips", Reads, false,
            "List the supported ESP32 chips with architecture, Rust target and whether they are stable."),
        tool::<params::BoardCatalog>("board_catalog", "Board pins", Reads, false,
            "Pin facts for known dev boards (LED, button, UART pins, documentation). Use the pins from here, never from memory."),
        tool::<params::Nothing>("devices", "List attached boards", Reads, false,
            "List the attached dev boards: board id, port, USB interface, name, open monitor session and who is using it. Does not touch the boards."),
        tool::<params::Board>("board_info", "Read board info", Changes, false,
            "Connect to a board and read chip, revision, crystal, flash size and MAC. This resets the board."),
        tool::<params::New>("project_new", "Create a project", Changes, false,
            "Create a bare-metal esp-hal project with esp-generate, plus AGENTS.md describing the espx loop, the board's pins and the esp-hal version. Pass board_id to bind the attached board in espx.toml so flash and reset are allowed."),
        tool::<params::Dir>("project_info", "Describe a project", Reads, false,
            "Name, chip, target, toolchain, release binary and size, espx.toml binding and resolved esp-rs crates of a project."),
        tool::<params::Dir>("deps", "Resolved crate versions", Reads, false,
            "The esp-hal family crates (esp-hal, esp-println, esp-backtrace, esp-radio, embassy-executor, defmt, ...) and their exact versions from Cargo.lock."),
        tool::<params::MemoryMap>("memory_map", "Firmware memory map", Reads, false,
            "What the release build puts in flash and RAM: each region's use against the app partition or usable RAM (the rest of RAM is the stack), the sections, and the biggest crates and symbols (demangled, with address, size and section). Narrow with region, crate and top. Reads the ELF only; no board needed. Answers \"why is my image too big\" and \"where is this static\"."),
        tool::<params::Board>("board_firmware", "Which firmware the board runs", Changes, false,
            "Read the board's partition table and app descriptor from its flash and say whether it runs this project's current release build (the descriptor's ELF sha256 equals the build's), a different build of the same project, or another firmware. Also returns the partitions with offsets and sizes and the flash size. This resets the board; an open monitor session pauses and follows the new boot."),
        tool::<params::FlashRead>("flash_read", "Read the board's flash", Changes, false,
            "Read bytes from the board's flash: up to 4096 as hex (with the ASCII), or any length into a file with path. This resets the board; an open monitor session pauses and follows the new boot. A job."),
        tool::<params::MemoryRead>("memory_read", "Read a static on the board", Reads, false,
            "Read a static of the release build (by name) or an address from the running board's RAM over its built-in USB-JTAG, with probe-rs: the value as the type asked for (or guessed from its size) and the bytes as hex. Nothing is reset or flashed and the board keeps running, but an ESP32-S3 pauses its CPU for a moment during each read. The address comes from the local release build, so flash it first if the board may run another one. Waits up to a second while a flash, reset or flash read holds the board. Needs probe-rs, which the setup tool does not install: on probe_missing, ask the person to run `espx setup --probe`. Needs a chip with a USB-JTAG (C3, C5, C6, C61, H2, S3)."),
        tool::<params::PinsRead>("pins_read", "Read the GPIO pins", Reads, false,
            "Read every GPIO of the running board over its USB-JTAG: level, input or output, the driven level, the IO_MUX function or routed peripheral signal (UART0 TX, LEDC ...), pull, input enable and drive, from one read of the IO_MUX and GPIO registers. The board keeps running; an ESP32-S3 pauses its CPU during the read, longer than for memory_read. Known for the ESP32-C6 and ESP32-S3. Needs probe-rs, like memory_read."),
        tool::<params::Context>("context", "Project context", Reads, false,
            "Everything an agent needs to write firmware for this project: chip, board pins, esp-hal version and features, the link to the esp-hal examples of that exact release, attached boards and open monitor sessions. The same text as AGENTS.md plus live state."),
        tool::<params::Build>("build", "Build", Changes, false,
            "cargo build --release. Compiler errors and warnings come back as diagnostics with file, line and rustc's rendered message. A job: returns {job, state: \"running\"} after wait_s, with progress notifications."),
        tool::<params::Flash>("flash", "Flash", Destroys, false,
            "Build and write the release binary to the board (cargo espflash flash --release), then reset it. An open monitor session pauses and follows the new boot. Retries at 115200 baud before returning needs_human. Needs the board bound in espx.toml. A job."),
        tool::<params::Erase>("erase", "Erase flash", Destroys, false,
            "Erase the board's entire flash. The board has no firmware afterwards. Needs [agent] erase = true in espx.toml. A job."),
        tool::<params::Board>("reset", "Reset the board", Changes, false,
            "Reset the board through the serial lines. An open monitor session sees the new boot."),
        tool::<params::Run>("run", "Build, flash and watch", Destroys, false,
            "Build, flash, open a monitor session and read the boot log until `until` matches or timeout_s passes. Panics come back symbolized with source lines. The session stays open for monitor_read. A job."),
        tool::<params::MonitorStart>("monitor_start", "Open a monitor session", Changes, false,
            "Open (or join the already open) monitor session on a board. espx reads the port itself, decodes defmt and symbolizes panics against the project's release binary. Opening resets the board unless reset is false. A session that is already open (the desktop app's, a terminal's, or this agent's) is joined: reading starts at the join, reset goes through the project's policy like the reset tool, and a session decoding without a binary takes the project's. joined says which happened, elf which binary the session decodes with."),
        tool::<params::MonitorRead>("monitor_read", "Read the log", Reads, false,
            "Read a monitor session: new events since the last read, or since boot, filtered by level, module or regex, waiting up to wait_s or until a line matches `until`. Repeated lines collapse (×N); panics include the source lines around each project frame. Lines of numbers (temp=21.5 hum=40, or 1.2,3.4) come back as series with min, max and last. Pass the returned cursor back to page."),
        tool::<params::MonitorWrite>("monitor_write", "Write to the board", Changes, false,
            "Send text to the board's serial input."),
        tool::<params::MonitorStop>("monitor_stop", "Close a monitor session", Changes, false,
            "Close a monitor session and release the port."),
        tool::<params::Job>("job_status", "Job status", Reads, false,
            "State (running, done, failed, cancelled), progress and the last output lines of a job."),
        tool::<params::JobWait>("job_wait", "Wait for a job", Reads, false,
            "Wait up to wait_s for a job and return its result, or {job, state: \"running\"} again. Cancelling this call cancels the job."),
        tool::<params::Job>("job_cancel", "Cancel a job", Changes, false,
            "Stop a running job; a build or flash in progress is killed."),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_schema_and_honest_hints() {
        let tools = tools();
        assert_eq!(tools.len(), 27);
        for tool in &tools {
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
            let hints = tool.annotations.as_ref().unwrap();
            assert!(hints.read_only_hint.is_some() && hints.destructive_hint.is_some());
        }
        let find = |name: &str| tools.iter().find(|tool| tool.name == name).unwrap();
        let flash = find("flash").annotations.clone().unwrap();
        assert_eq!(flash.destructive_hint, Some(true));
        assert_eq!(flash.read_only_hint, Some(false));
        assert_eq!(
            find("chips").annotations.clone().unwrap().read_only_hint,
            Some(true)
        );
        let read = &find("monitor_read").input_schema;
        assert!(read["properties"]["since"].is_object());
        assert!(read["properties"]["until"]["description"].is_string());
        let new = &find("project_new").input_schema;
        assert_eq!(new["required"], serde_json::json!(["name"]));
    }
}
