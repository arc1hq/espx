use super::monitor;
use crate::output::{self, ok, step, warn};
use espx_core::board::BoardId;
use espx_core::cargo::Project;
use espx_core::chips::Chip;
use espx_core::config::{self, BoardTarget};
use espx_core::espflash::{self, Port};
use espx_core::footprint::{self, Query};
use espx_core::hub::{Handle, Server};
use espx_core::image;
use espx_core::paths::resolve_dir;
use espx_core::peek::{self, Target, Tick, ValueKind};
use espx_core::probe;
use espx_core::tools::{self, Tool};
use espx_core::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime};

pub fn size(dir: &str, query: &Query, json: bool) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    let narrowed = footprint::of_project(&project, None)?.narrow(query)?;
    if json {
        output::print_json(&narrowed);
    } else {
        output::print_footprint(&project, &narrowed, query);
    }
    Ok(())
}

fn borrowed<T>(
    dir: &Path,
    port: Option<&str>,
    client: &str,
    work: impl FnOnce(&Port) -> Result<T, Error>,
) -> Result<(BoardTarget, T), Error> {
    tools::ensure(&[Tool::Espflash])?;
    let target = config::resolve_board(Some(dir), port)?;
    let hub = Handle::connect(client);
    monitor::through(&hub);
    step(&format!(
        "reading the flash of {}; this resets the board",
        target.name.as_deref().unwrap_or(&target.port)
    ));
    let value = hub.borrow(&BoardId(target.id.clone()), None, work)?;
    Ok((target, value))
}

pub fn partitions(dir: &str, port: Option<&str>, json: bool) -> Result<(), Error> {
    let (target, partitions) =
        borrowed(&resolve_dir(dir), port, "espx memory partitions", |port| {
            image::read_table(&port.path)
        })?;
    if json {
        output::print_json(&partitions);
    } else {
        output::print_partitions(&target.port, &partitions);
    }
    Ok(())
}

pub fn firmware(dir: &str, port: Option<&str>, json: bool) -> Result<(), Error> {
    let dir = resolve_dir(dir);
    let project = Project::open(&dir).ok();
    let (target, read) = borrowed(&dir, port, "espx memory firmware", |port| {
        image::read_board(&port.path)
    })?;
    let build = project.as_ref().map(image::build_of);
    let flash = read.flash(
        build
            .as_ref()
            .map(|(name, sha256)| (name.as_str(), sha256.as_str())),
    );
    if json {
        output::print_json(&flash);
    } else {
        output::print_board_flash(&target.port, project.as_ref(), &flash);
    }
    Ok(())
}

pub fn dump(
    dir: &str,
    port: Option<&str>,
    address: u64,
    length: u64,
    file: Option<&str>,
) -> Result<(), Error> {
    espflash::check_range(address, length, None)?;
    let dir = resolve_dir(dir);
    if let Some(file) = file {
        let path = std::path::absolute(file)?;
        borrowed(&dir, port, "espx memory dump", |port| {
            espflash::read_flash(&port.path, address, length, &path)
        })?;
        ok(&format!(
            "wrote {length} bytes from {address:#x} to {}",
            path.display()
        ));
        return Ok(());
    }
    let (_, (bytes, _)) = borrowed(&dir, port, "espx memory dump", |port| {
        espflash::read_flash_bytes(&port.path, address, length)
    })?;
    output::print_hex(address, &bytes);
    Ok(())
}

pub struct Live<'a> {
    pub dir: &'a str,
    pub port: Option<&'a str>,
    pub chip: Option<&'a str>,
    pub watch: bool,
    pub rate: u32,
    pub json: bool,
}

struct Probed {
    hub: Handle,
    board: BoardId,
    chip: &'static Chip,
    dir: PathBuf,
    _server: Option<Server>,
}

fn probed(live: &Live, client: &str) -> Result<Probed, Error> {
    let dir = resolve_dir(live.dir);
    let project = Project::open(&dir).ok();
    let target = config::resolve_board(Some(&dir), live.port)?;
    let port = peek::port_of(&target);
    let label = target.name.clone().unwrap_or_else(|| target.port.clone());
    let chip = peek::chip_of(live.chip, project.as_ref(), port.as_ref(), &label)?;
    probe::chip(chip.id)?;
    let hub = Handle::connect(client);
    monitor::through(&hub);
    let server = hub.serve(client).ok();
    Ok(Probed {
        hub,
        board: BoardId(target.id),
        chip,
        dir,
        _server: server,
    })
}

fn pauses(chip: &Chip) {
    if chip.reads_pause() {
        warn(&format!(
            "each read pauses the {}'s CPU for a moment, longer for the pins",
            chip.name
        ));
    }
}

fn rate_text(rate: u32) -> String {
    if rate == 1 {
        "once a second".to_string()
    } else {
        format!("{rate} times a second")
    }
}

fn every(rate: u32) -> Duration {
    Duration::from_millis(1000 / u64::from(rate.max(1)))
}

fn release_stamp(dir: &Path) -> Option<SystemTime> {
    let project = Project::open(dir).ok()?;
    std::fs::metadata(project.release_binary()?)
        .ok()?
        .modified()
        .ok()
}

fn paused(holder: &str) {
    let who = if holder.is_empty() {
        "another program"
    } else {
        holder
    };
    warn(&format!(
        "paused: {who} has the board; reading resumes after it"
    ));
}

pub fn peek(
    live: &Live,
    what: &str,
    kind: Option<ValueKind>,
    length: Option<u64>,
) -> Result<(), Error> {
    let probed = probed(live, "espx memory peek")?;
    let dir = probed.dir.clone();
    let load = || footprint::of_project(&Project::open(&dir)?, None);
    let mut target = peek::target(what, length, kind, load)?;
    let kind = kind.unwrap_or_else(|| ValueKind::guess(target.size));
    if let Some(width) = kind.width().filter(|width| *width > target.size) {
        target.size = width;
    }
    let read =
        |target: &Target| peek::read(&probed.hub, &probed.board, probed.chip, target, kind, None);
    if !live.watch {
        let reading = read(&target)?;
        if live.json {
            output::print_json(&reading);
        } else {
            output::print_reading(&reading);
        }
        return Ok(());
    }
    step(&format!(
        "watching {} {} (Ctrl+C stops)",
        target.label(),
        rate_text(live.rate)
    ));
    pauses(probed.chip);
    let mut stamp = release_stamp(&dir);
    let mut last: Option<String> = None;
    let started = Instant::now();
    let cancel = AtomicBool::new(false);
    peek::follow(
        every(live.rate),
        &cancel,
        |resumed| {
            let now = release_stamp(&dir);
            if resumed && target.mangled.is_some() && now != stamp {
                stamp = now;
                let footprint = footprint::of_project(&Project::open(&dir)?, None)?;
                let moved = target
                    .again(&footprint)
                    .ok_or_else(|| Error::UnknownSymbol {
                        name: target.label(),
                        elf: footprint.elf.clone(),
                    })?;
                if moved.address != target.address {
                    step(&format!(
                        "{} is at {:#010x} in the new build",
                        moved.label(),
                        moved.address
                    ));
                }
                target = Target {
                    size: target.size.max(moved.size),
                    ..moved
                };
            }
            read(&target)
        },
        |tick| match tick {
            Tick::Read(reading) => {
                if last.as_deref() != Some(reading.hex.as_str()) {
                    last = Some(reading.hex.clone());
                    if live.json {
                        output::print_json_line(&reading);
                    } else {
                        output::print_reading_change(started.elapsed(), &reading);
                    }
                }
            }
            Tick::Paused(holder) => paused(&holder),
            Tick::Resumed => step("resumed"),
        },
    )
}

pub fn pins(live: &Live) -> Result<(), Error> {
    let probed = probed(live, "espx memory pins")?;
    peek::gpio_map(probed.chip)?;
    let read = || peek::read_pins(&probed.hub, &probed.board, probed.chip, None);
    if !live.watch {
        let pins = read()?;
        if live.json {
            output::print_json(&pins);
        } else {
            output::print_pins(probed.chip, &pins.pins);
        }
        return Ok(());
    }
    step(&format!(
        "watching the pins {} (Ctrl+C stops)",
        rate_text(live.rate)
    ));
    pauses(probed.chip);
    let mut last: Option<Vec<espx_core::gpio::PinState>> = None;
    let started = Instant::now();
    let cancel = AtomicBool::new(false);
    peek::follow(
        every(live.rate),
        &cancel,
        |_| read(),
        |tick| match tick {
            Tick::Read(mut pins) => {
                let changed = match &last {
                    Some(before) => peek::changed(before, &pins.pins),
                    None => pins.pins.clone(),
                };
                let first = last.is_none();
                last = Some(pins.pins.clone());
                if changed.is_empty() {
                    return;
                }
                if live.json {
                    pins.pins = changed;
                    output::print_json_line(&pins);
                } else if first {
                    output::print_pins(probed.chip, &changed);
                } else {
                    for pin in &changed {
                        output::print_pin_change(started.elapsed(), pin);
                    }
                }
            }
            Tick::Paused(holder) => paused(&holder),
            Tick::Resumed => step("resumed"),
        },
    )
}
