#![expect(clippy::print_stdout, clippy::print_stderr, clippy::disallowed_methods)]

use colored::Colorize;
use espx_core::audit::{self, Outcome};
use espx_core::boot::BootReason;
use espx_core::cargo::Project;
use espx_core::chips::Chip;
use espx_core::clients::{self, Change};
use espx_core::config::{self, AgentPolicy, Named, Names};
use espx_core::doctor::{Check, Status};
use espx_core::error::Error;
use espx_core::espflash::{BoardInfo, Device, FlashOutput, Port, Usb, Written};
use espx_core::event::{Event, Frame, Level};
use espx_core::footprint::{self, Footprint, Query, RegionUse};
use espx_core::recover::NeedsHuman;
use espx_core::size::Size;
use espx_core::update::UpdateCheck;
use serde::Serialize;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

static BAR: AtomicBool = AtomicBool::new(false);
const BAR_WIDTH: u32 = 40;

fn settle() {
    if BAR.swap(false, Ordering::SeqCst) {
        eprintln!();
    }
}

pub fn step(message: &str) {
    settle();
    eprintln!("{} {message}", "=>".cyan().bold());
}

pub fn ok(message: &str) {
    settle();
    println!("{} {message}", "ok".green().bold());
}

pub fn warn(message: &str) {
    settle();
    eprintln!("{} {message}", "warn:".yellow());
}

pub fn line(text: &str) {
    println!("{text}");
}

pub fn print_json<T: Serialize>(value: &T) {
    if let Ok(text) = serde_json::to_string_pretty(value) {
        println!("{text}");
    }
}

pub fn emit(event: &Event) {
    if let Ok(text) = serde_json::to_string(&event.stamped()) {
        println!("{text}");
    }
}

pub fn print_event(event: &Event) {
    settle();
    match event {
        Event::Line {
            text,
            level,
            location,
            ..
        } => print_line(text, *level, location.as_deref()),
        Event::Panic { message, frames } => print_panic(message, frames),
        Event::Exception {
            kind,
            address,
            frames,
        } => print_exception(kind, *address, frames),
        Event::Boot { reason, raw, .. } => print_boot(*reason, raw),
        Event::Diagnostic(diagnostic) => match &diagnostic.rendered {
            Some(rendered) => eprint!("{rendered}"),
            None => eprintln!("{}: {}", diagnostic.level, diagnostic.message),
        },
        Event::Size(size) => print_size(size),
        Event::Expected { pattern, index } => {
            step(&format!("expectation {} met: `{pattern}`", index + 1));
        }
        Event::Reset => step("board reset"),
        Event::Warning { message } => warn(message),
        Event::Attached { port } => println!(
            "{} {:<40} {:<14} {}",
            "attached".green(),
            port.path.bold(),
            port.usb
                .as_ref()
                .map(Usb::describe)
                .unwrap_or_default()
                .cyan(),
            port.description.dimmed()
        ),
        Event::Detached { path } => println!("{} {}", "detached".yellow(), path.bold()),
        Event::Reconnected { path } => step(&format!("reconnected on {path}")),
        Event::Flashing {
            percent,
            offset: None,
        } => step(&format!("flashing {percent}%")),
        Event::Flashed { bytes, ms } => step(&format!(
            "flashed {} in {:.1}s",
            if *bytes == 0 {
                "the app".to_string()
            } else {
                format!("{bytes} bytes")
            },
            *ms as f64 / 1000.0
        )),
        Event::Bytes { .. }
        | Event::Flashing {
            offset: Some(_), ..
        }
        | Event::Rejected { .. }
        | Event::Matched { .. }
        | Event::Timeout { .. }
        | Event::Done => {}
    }
}

fn print_boot(reason: BootReason, raw: &str) {
    let message = format!("board booted: {} ({raw})", reason.describe());
    match reason {
        BootReason::Watchdog | BootReason::Panic | BootReason::Brownout => warn(&message),
        _ => step(&message),
    }
}

fn print_size(size: &Size) {
    let flash = bytes(size.flash);
    let ram = bytes(size.ram);
    match size.partition() {
        Some(partition) if partition.size > 0 => step(&format!(
            "image {flash} of a {} app partition {} ({}%), {ram} of static RAM",
            bytes(partition.size),
            partition.basis.describe(),
            size.flash * 100 / partition.size
        )),
        _ => step(&format!("image {flash}, {ram} of static RAM")),
    }
}

fn print_exception(kind: &str, address: Option<u64>, frames: &[Frame]) {
    let at = address.map_or_else(String::new, |a| format!(" at 0x{a:08x}"));
    println!("{}", format!("exception: {kind}{at}").red().bold());
    print_frames(frames);
}

fn print_line(text: &str, level: Option<Level>, location: Option<&str>) {
    let Some(level) = level else {
        line(text);
        return;
    };
    let tag = format!("[{}]", level.tag());
    let tag = match level {
        Level::Error => tag.red().bold(),
        Level::Warn => tag.yellow().bold(),
        Level::Info => tag.green(),
        Level::Debug => tag.blue(),
        Level::Trace => tag.dimmed(),
    };
    match location {
        Some(location) => println!("{tag} {text} {}", format!("({location})").dimmed()),
        None => println!("{tag} {text}"),
    }
}

fn print_panic(message: &str, frames: &[Frame]) {
    println!("{}", format!("panic: {message}").red().bold());
    print_frames(frames);
}

fn print_frames(frames: &[Frame]) {
    for frame in frames {
        let function = frame.function.as_deref().unwrap_or("??");
        let at = match (&frame.file, frame.line) {
            (Some(file), Some(line)) => format!("{file}:{line}"),
            (Some(file), None) => file.clone(),
            _ => "??".to_string(),
        };
        println!(
            "  {} {}",
            format!("0x{:08x}", frame.address).yellow(),
            function.bold()
        );
        println!("      at {}", at.dimmed());
    }
}

pub fn error(error: &Error) {
    settle();
    eprintln!("{} {error}", "error:".red().bold());
}

pub fn stdin_is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

pub fn tool_line(text: &str) {
    settle();
    eprintln!("{text}");
}

pub fn flash_output(output: FlashOutput, emit_progress: bool) {
    match output {
        FlashOutput::Line(text) => tool_line(text),
        FlashOutput::Written(written) if emit_progress => emit(&Event::Flashing {
            percent: written.percent(),
            offset: Some(written.offset),
        }),
        FlashOutput::Written(written) => {
            use std::io::IsTerminal;
            if std::io::stderr().is_terminal() {
                draw_bar(written);
            }
        }
    }
}

fn draw_bar(written: Written) {
    let total = written.total.max(1);
    let done = written.done.min(total);
    let filled = done * BAR_WIDTH / total;
    let head = u32::from(filled < BAR_WIDTH && done > 0);
    let bar = format!(
        "{}{}{}",
        "=".repeat(filled as usize),
        ">".repeat(head as usize),
        " ".repeat((BAR_WIDTH - filled - head) as usize)
    );
    let width = total.to_string().len();
    eprint!(
        "\r{:<#9x} [{}] {done:>width$}/{total}",
        written.offset,
        bar.cyan()
    );
    BAR.store(!written.finished(), Ordering::SeqCst);
    if written.finished() {
        eprintln!();
    }
}

pub fn retrying() {
    step("the bootloader did not answer; trying again at 115200 baud");
}

pub fn needs_human(needs: &NeedsHuman) {
    settle();
    eprintln!("{} {}", "needs a person:".yellow().bold(), needs.message);
}

pub fn forward_stdin(mut send: impl FnMut(String) -> bool) {
    use std::io::BufRead;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else {
            return;
        };
        if !send(line) {
            return;
        }
    }
}

pub fn confirm(question: &str) -> bool {
    use std::io::{BufRead, Write};
    eprint!("{} {question} {} ", "?".cyan().bold(), "[y/N]".dimmed());
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim(), "y" | "Y" | "yes" | "YES")
}

pub fn print_chips(chips: &[Chip]) {
    println!("{}", "Supported chips:".bold());
    for chip in chips {
        let stable = if chip.stable {
            "stable".green()
        } else {
            "preview".yellow()
        };
        println!(
            "  {:<10} {:<10} {:<7} {:<30} {}",
            chip.id.bold(),
            chip.name,
            chip.arch.label().dimmed(),
            chip.rust_target,
            stable
        );
    }
}

pub fn print_ports(ports: &[Port], names: &Names) {
    if ports.is_empty() {
        println!(
            "No boards found. Connect one, or run `espx devices --all` to list every serial port."
        );
        return;
    }
    for port in ports {
        let usb = port.usb.as_ref().map(Usb::describe).unwrap_or_default();
        println!(
            "{:<40} {:<14} {}",
            port.path.bold(),
            usb.cyan(),
            named(
                port,
                names,
                port.board_id.as_deref().unwrap_or(&port.description)
            )
        );
    }
}

pub fn print_devices(devices: &[Device], names: &Names) {
    if devices.is_empty() {
        print_ports(&[], names);
        return;
    }
    for device in devices {
        let port = &device.port;
        let usb = port.usb.as_ref().map(Usb::describe).unwrap_or_default();
        match (&device.board, &device.error) {
            (Some(info), _) => println!(
                "{:<40} {:<10} {:<14} {}",
                port.path.bold(),
                info.chip.cyan(),
                usb.dimmed(),
                named(
                    port,
                    names,
                    port.board_id.as_deref().unwrap_or(&port.description)
                )
            ),
            (None, error) => println!(
                "{:<40} {:<10} {:<14} {}",
                port.path.bold(),
                "unknown".yellow(),
                usb.dimmed(),
                named(port, names, error.as_deref().unwrap_or(&port.description))
            ),
        }
    }
}

pub fn port_warnings<'a>(ports: impl IntoIterator<Item = &'a Port>) {
    for port in ports {
        if let Some(warning) = &port.warning {
            warn(&format!("{}: {}", port.path, warning.message));
        }
    }
}

fn named(port: &Port, names: &Names, rest: &str) -> String {
    match names.name_of(&config::board_id(port)) {
        Some(name) => format!("{} {}", name.green().bold(), rest.dimmed()),
        None => rest.dimmed().to_string(),
    }
}

pub fn print_agent_policy(file: &Path, policy: &AgentPolicy, bound: bool, names: &Names) {
    println!("agents working in {} may:", file.display());
    let label = |id: &String| match names.name_of(id) {
        Some(name) => format!("{id} ({name})"),
        None => id.clone(),
    };
    let boards = if policy.boards.is_empty() {
        "none".dimmed().to_string()
    } else {
        policy
            .boards
            .iter()
            .map(label)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let from = match (bound, policy.boards.is_empty()) {
        (true, false) => " (the project's [board] id)",
        (true, true) => " (no boards list, and no [board] id to default to)",
        (false, _) => "",
    };
    let yes = |allowed: bool| {
        if allowed {
            "yes".green().to_string()
        } else {
            "no".yellow().to_string()
        }
    };
    println!("  boards: {boards}{from}");
    println!(
        "  flash:  {}",
        yes(policy.flash && !policy.boards.is_empty())
    );
    println!(
        "  erase:  {}",
        yes(policy.erase && !policy.boards.is_empty())
    );
    println!("  reset:  {}", yes(!policy.boards.is_empty()));
}

pub fn print_named(named: &Named) {
    ok(&format!("{} is now {}", named.id, named.name.bold()));
}

pub fn print_log(entries: &[audit::Entry]) {
    if entries.is_empty() {
        println!("No agent activity yet. Entries appear here when an agent calls espx through `espx mcp`.");
        return;
    }
    for entry in entries {
        let outcome = match &entry.outcome {
            Outcome::Ok => "ok".green(),
            Outcome::Denied(_) => "denied".yellow(),
            Outcome::Failed(_) => "failed".red(),
        };
        println!(
            "{} {:<14} {:<14} {:<7} {:>7} {}",
            utc(entry.ts).dimmed(),
            entry.client,
            entry.tool.bold(),
            outcome,
            format!("{}ms", entry.ms).dimmed(),
            entry.board.as_deref().unwrap_or("").cyan()
        );
        if let Outcome::Denied(report) | Outcome::Failed(report) = &entry.outcome {
            println!("    {}", report.message.dimmed());
        }
    }
}

fn utc(ms: u64) -> String {
    let secs = ms / 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or_default();
    let time = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z",
        time / 3600,
        time % 3600 / 60,
        time % 60
    )
}

pub fn print_board_info(port: Option<&str>, info: &BoardInfo) {
    match port {
        Some(port) => println!("{} {}", "Board on".bold(), port.bold()),
        None => println!("{}", "Board".bold()),
    }
    let row = |label: &str, value: &str| println!("  {label:<10} {value}");
    let chip = match &info.revision {
        Some(revision) => format!("{} ({revision})", info.chip),
        None => info.chip.clone(),
    };
    row("chip:", &chip);
    if let Some(features) = &info.features {
        row("features:", features);
    }
    if let Some(crystal) = &info.crystal {
        row("crystal:", crystal);
    }
    if let Some(flash) = &info.flash_size {
        row("flash:", flash);
    }
    if let Some(mac) = &info.mac {
        row("MAC:", mac);
    }
}

pub fn print_doctor(checks: &[Check], notice: Option<&str>) {
    for check in checks {
        match &check.status {
            Status::Ok(detail) => println!(
                "  {} {:<30} {}",
                "ok".green().bold(),
                check.name,
                detail.dimmed()
            ),
            Status::Missing if check.optional => println!(
                "  {} {:<30} {}",
                "--".dimmed(),
                check.name.dimmed(),
                format!("not installed ({})", check.fix).dimmed()
            ),
            Status::Missing => println!(
                "  {} {:<30} missing: run {}",
                "!!".red().bold(),
                check.name,
                check.fix.bold()
            ),
            Status::Outdated { installed, latest } => println!(
                "  {} {:<30} {installed} installed, {latest} available: run {}",
                "!!".yellow().bold(),
                check.name,
                check.fix.bold()
            ),
        }
    }
    if let Some(notice) = notice {
        println!();
        println!("{} {notice}", "update".yellow().bold());
    }
}

pub fn print_up_to_date(version: &str) {
    println!(
        "{} espx {version} is the latest release",
        "ok".green().bold()
    );
}

pub fn print_update_available(check: &UpdateCheck) {
    println!(
        "{} espx {} is available (you have {})",
        "update".green().bold(),
        check.latest.bold(),
        check.current
    );
    if let Some(notes) = &check.notes_url {
        println!("  release notes: {}", notes.dimmed());
    }
    println!("  run {} to install it", "espx update".bold());
}

pub fn print_update_installed(check: &UpdateCheck, path: &Path) {
    println!(
        "{} updated espx {} -> {}",
        "ok".green().bold(),
        check.current,
        check.latest.bold()
    );
    println!("  {}", path.display().to_string().dimmed());
    println!(
        "  signed by the espx release key {}",
        espx_core::signature::KEY_ID.dimmed()
    );
    if let Some(notes) = &check.notes_url {
        println!("  release notes: {}", notes.dimmed());
    }
}

pub fn update_notice(check: &UpdateCheck) {
    eprintln!(
        "{} espx {} is available (you have {}). Run {}.",
        "update:".yellow().bold(),
        check.latest.bold(),
        check.current,
        "espx update".bold()
    );
}

pub fn print_downloading(name: &str, version: &str, size: Option<u64>) {
    match size {
        Some(size) => step(&format!("downloading {name} {version} ({})", bytes(size))),
        None => step(&format!("downloading {name} {version}")),
    }
}

pub fn print_boards(boards: &[espx_core::boards::Board]) {
    for board in boards {
        println!("{:<30} {:<10} {}", board.id, board.chip, board.name);
    }
}
pub fn print_board(board: &espx_core::boards::Board) {
    println!("{} ({})\nchip: {}", board.name, board.id, board.chip);
    if let Some(pin) = board.led {
        println!("LED: GPIO{pin} ({})", board.led_kind);
    } else {
        println!("LED: {}", board.led_kind);
    }
    println!(
        "button: GPIO{} (BOOT, active-low)\nUART: TX GPIO{}, RX GPIO{}",
        board.button, board.uart_tx, board.uart_rx
    );
    for usb in board.usb {
        println!("USB: {:04X}:{:04X}", usb.vid, usb.pid);
    }
    println!("{}", board.link);
}
fn bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let kib = bytes as f64 / KIB;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if kib < 10.0 {
        format!("{kib:.1} KB")
    } else if kib < KIB {
        format!("{kib:.0} KB")
    } else {
        format!("{:.1} MB", kib / KIB)
    }
}

fn region_line(region: &RegionUse) -> String {
    if region.used == 0 {
        return "nothing".to_string();
    }
    let mut text = bytes(region.used);
    if let (Some(capacity), Some(fraction)) = (region.capacity, region.fraction()) {
        let _ = write!(
            text,
            " of {} {} ({:.0}%)",
            bytes(capacity),
            region.kind.capacity(),
            fraction * 100.0
        );
        if let Some(basis) = region.basis {
            let _ = write!(text, " {}", basis.describe());
        }
    }
    if let Some(stack) = region.stack {
        let _ = write!(text, ", the rest ({}) goes to the stack", bytes(stack));
    }
    text
}

pub fn print_footprint(project: &Project, footprint: &Footprint, query: &Query) {
    println!("{}", project.describe().bold());
    println!("{}", footprint.elf.dimmed());
    let width = footprint
        .regions
        .iter()
        .map(|region| region.name.len())
        .max()
        .unwrap_or(0);
    println!();
    for region in &footprint.regions {
        println!("{:<width$}  {}", region.name, region_line(region));
    }
    let within = query
        .region
        .as_deref()
        .and_then(|name| footprint.region_named(name).ok())
        .map(|region| format!(" in {}", region.name))
        .unwrap_or_default();
    if !footprint.crates.is_empty() {
        println!("\n{}", format!("Crates{within}").bold());
        let width = footprint
            .crates
            .iter()
            .map(|crate_use| footprint::crate_label(crate_use.name.as_deref()).len())
            .max()
            .unwrap_or(0);
        for crate_use in &footprint.crates {
            println!(
                "  {:<width$}  {:>8}  {:<8}  {} symbol{}",
                footprint::crate_label(crate_use.name.as_deref()),
                bytes(crate_use.bytes),
                crate_use.region,
                crate_use.symbols,
                if crate_use.symbols == 1 { "" } else { "s" }
            );
        }
    }
    if footprint.symbols.is_empty() {
        println!("\nNo symbols match.");
        return;
    }
    println!("\n{}", format!("Symbols{within}").bold());
    for symbol in &footprint.symbols {
        println!(
            "  {:>8}  {:#010x}  {:<14}  {}",
            bytes(symbol.size),
            symbol.address,
            symbol.section,
            symbol.name
        );
    }
}

pub fn print_partitions(port: &str, partitions: &[espx_core::size::Partition]) {
    println!("{} {}", "Partitions on".bold(), port.bold());
    if partitions.is_empty() {
        println!("  no partition table at 0x8000; the flash may be erased");
        return;
    }
    let width = partitions
        .iter()
        .map(|partition| partition.name.len())
        .max()
        .unwrap_or(0);
    for partition in partitions {
        let offset = partition
            .offset
            .map_or_else(|| "?".to_string(), |offset| format!("{offset:#x}"));
        println!(
            "  {:<width$}  {:<4} {:<9} {:>9}  {:>8}{}",
            partition.name,
            partition.kind,
            partition.subtype,
            offset,
            bytes(partition.size),
            if partition.encrypted {
                "  encrypted"
            } else {
                ""
            }
        );
    }
}

pub fn print_board_flash(
    port: &str,
    project: Option<&Project>,
    flash: &espx_core::image::BoardFlash,
) {
    println!("{} {}", "Board on".bold(), port.bold());
    let row = |label: &str, value: &str| println!("  {label:<10} {value}");
    row("runs:", &flash.describe());
    if let Some(project) = project {
        row("compared:", &format!("with {}", project.describe()));
    }
    if let Some(descriptor) = flash.descriptor() {
        row("ELF:", &format!("sha256 {}", descriptor.elf_sha256));
    }
    if let Some(app) = &flash.app_partition {
        let offset = app
            .offset
            .map_or_else(String::new, |offset| format!(" at {offset:#x}"));
        row(
            "app:",
            &format!("{}{offset}, {}", app.name, bytes(app.size)),
        );
    }
    if let Some(size) = flash.flash_size {
        row("flash:", &bytes(size));
    }
    if !flash.partitions.is_empty() {
        let names: Vec<String> = flash
            .partitions
            .iter()
            .map(|partition| partition.name.clone())
            .collect();
        row("table:", &names.join(", "));
    }
}

pub fn print_json_line<T: Serialize>(value: &T) {
    if let Ok(text) = serde_json::to_string(value) {
        println!("{text}");
    }
}

pub fn print_reading(reading: &espx_core::peek::Reading) {
    settle();
    let target = &reading.target;
    println!("{} = {}", target.label().bold(), reading.value.bold());
    let section = target
        .section
        .as_deref()
        .map_or_else(String::new, |section| format!(" in {section}"));
    let truncated = if reading.truncated {
        ", the first 1024 read"
    } else {
        ""
    };
    println!(
        "  {} at {:#010x}, {}{section}{truncated}",
        reading.kind.name(),
        target.address,
        bytes(target.size)
    );
    if let Some(data) = espx_core::event::unhex(&reading.hex) {
        for line in espx_core::image::hex_lines(target.address, &data) {
            println!("  {}", line.dimmed());
        }
    }
}

fn elapsed(since: std::time::Duration) -> String {
    format!("{:>8.1} s", since.as_secs_f64())
}

pub fn print_reading_change(since: std::time::Duration, reading: &espx_core::peek::Reading) {
    settle();
    println!("{}  {}", elapsed(since).dimmed(), reading.value);
}

fn pin_row(pin: &espx_core::gpio::PinState) -> String {
    let level = if pin.shown_level() { "high" } else { "low" };
    let direction = if pin.is_output() { "output" } else { "input" };
    let function = pin.label.as_deref().unwrap_or("GPIO");
    format!("GPIO{:<3} {level:<5} {direction:<7} {function}", pin.gpio)
}

pub fn print_pins(chip: &Chip, pins: &[espx_core::gpio::PinState]) {
    settle();
    println!("{} {}", "Pins of the".bold(), chip.name.bold());
    for pin in pins {
        let pad = format!(
            "{}{}, drive {}",
            pin.pad.pull.label(),
            if pin.pad.input_enabled {
                ", input on"
            } else {
                ""
            },
            pin.pad.drive
        );
        println!("  {}  {}", pin_row(pin), pad.dimmed());
    }
}

pub fn print_pin_change(since: std::time::Duration, pin: &espx_core::gpio::PinState) {
    settle();
    println!("{}  {}", elapsed(since).dimmed(), pin_row(pin));
}

pub fn print_hex(address: u64, data: &[u8]) {
    for line in espx_core::image::hex_lines(address, data) {
        println!("{line}");
    }
}

pub fn print_deps(deps: &[espx_core::deps::Dependency]) {
    for dep in deps {
        println!("{} {}", dep.name, dep.version);
    }
}
pub fn print_source(source: &str) {
    print!("{source}");
}

pub fn print_mcp_install(client: &str, change: &Change, written: bool) {
    match change {
        Change::Command { program, args, .. } => {
            eprintln!("{} run this to add espx to {client}:", "=>".cyan().bold());
            println!("{}", clients::shell_line(program, args));
        }
        Change::File { path, content } if !written => {
            eprintln!("{} add this to {}:", "=>".cyan().bold(), path.display());
            print!("{content}");
        }
        Change::File { path, .. } => {
            ok(&format!("added espx to {client} in {}", path.display()));
            println!("  restart {client} to load it");
        }
        Change::Unchanged => ok(&format!("espx is already set up in {client}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_print_as_utc() {
        assert_eq!(utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(utc(951_782_400_000), "2000-02-29 00:00:00Z");
        assert_eq!(utc(1_762_862_645_123), "2025-11-11 12:04:05Z");
    }
}
