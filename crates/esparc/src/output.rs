use colored::Colorize;
use esparc_core::chips::Chip;
use esparc_core::doctor::{Check, Status};
use esparc_core::espflash::{BoardInfo, Device, Port, Usb};
use esparc_core::event::{Event, Frame, Level};
use esparc_core::update::UpdateCheck;
use serde::Serialize;
use std::path::Path;

pub fn step(message: &str) {
    eprintln!("{} {message}", "=>".cyan().bold());
}

pub fn ok(message: &str) {
    println!("{} {message}", "ok".green().bold());
}

pub fn warn(message: &str) {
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
    match event {
        Event::Line {
            text,
            level,
            location,
            ..
        } => print_line(text, *level, location.as_deref()),
        Event::Panic { message, frames } => print_panic(message, frames),
        Event::Reset => step("board reset"),
        Event::Warning { message } => warn(message),
        Event::Bytes { .. } | Event::Matched { .. } | Event::Timeout { .. } | Event::Done => {}
    }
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

pub fn print_ports(ports: &[Port]) {
    if ports.is_empty() {
        println!(
            "No boards found. Connect one, or run `esparc devices --all` to list every serial port."
        );
        return;
    }
    for port in ports {
        let usb = port.usb.map(Usb::describe).unwrap_or_default();
        println!(
            "{:<40} {:<14} {}",
            port.path.bold(),
            usb.cyan(),
            port.board_id
                .as_deref()
                .unwrap_or(&port.description)
                .dimmed()
        );
    }
}

pub fn print_devices(devices: &[Device]) {
    if devices.is_empty() {
        print_ports(&[]);
        return;
    }
    for device in devices {
        let port = &device.port;
        let usb = port.usb.map(Usb::describe).unwrap_or_default();
        match (&device.board, &device.error) {
            (Some(info), _) => println!(
                "{:<40} {:<10} {:<14} {}",
                port.path.bold(),
                info.chip.cyan(),
                usb.dimmed(),
                port.board_id
                    .as_deref()
                    .unwrap_or(&port.description)
                    .dimmed()
            ),
            (None, error) => println!(
                "{:<40} {:<10} {:<14} {}",
                port.path.bold(),
                "unknown".yellow(),
                usb.dimmed(),
                error.as_deref().unwrap_or(&port.description).dimmed()
            ),
        }
    }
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
        "{} esparc {version} is the latest release",
        "ok".green().bold()
    );
}

pub fn print_update_available(check: &UpdateCheck) {
    println!(
        "{} esparc {} is available (you have {})",
        "update".green().bold(),
        check.latest.bold(),
        check.current
    );
    if let Some(notes) = &check.notes_url {
        println!("  release notes: {}", notes.dimmed());
    }
    println!("  run {} to install it", "esparc update".bold());
}

pub fn print_update_installed(check: &UpdateCheck, path: &Path) {
    println!(
        "{} updated esparc {} -> {}",
        "ok".green().bold(),
        check.current,
        check.latest.bold()
    );
    println!("  {}", path.display().to_string().dimmed());
    if let Some(notes) = &check.notes_url {
        println!("  release notes: {}", notes.dimmed());
    }
}

pub fn update_notice(check: &UpdateCheck) {
    eprintln!(
        "{} esparc {} is available (you have {}). Run {}.",
        "update:".yellow().bold(),
        check.latest.bold(),
        check.current,
        "esparc update".bold()
    );
}

pub fn print_downloading(name: &str, version: &str, size: Option<u64>) {
    match size {
        Some(bytes) => step(&format!(
            "downloading {name} {version} ({})",
            human_size(bytes)
        )),
        None => step(&format!("downloading {name} {version}")),
    }
}

fn human_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    if (bytes as f64) < MB {
        format!("{:.0} KB", (bytes as f64) / 1024.0)
    } else {
        format!("{:.1} MB", (bytes as f64) / MB)
    }
}

pub fn print_boards(boards: &[esparc_core::boards::Board]) {
    for board in boards {
        println!("{:<30} {:<10} {}", board.id, board.chip, board.name);
    }
}
pub fn print_board(board: &esparc_core::boards::Board) {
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
pub fn print_deps(deps: &[esparc_core::deps::Dependency]) {
    for dep in deps {
        println!("{} {}", dep.name, dep.version);
    }
}
pub fn print_source(source: &str) {
    print!("{source}");
}
