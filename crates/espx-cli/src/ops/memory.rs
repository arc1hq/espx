use super::monitor;
use crate::output::{self, ok, step};
use espx_core::board::BoardId;
use espx_core::cargo::Project;
use espx_core::config::{self, BoardTarget};
use espx_core::espflash::{self, Port};
use espx_core::footprint::{self, Query};
use espx_core::hub::Handle;
use espx_core::image;
use espx_core::paths::resolve_dir;
use espx_core::tools::{self, Tool};
use espx_core::Error;
use std::path::Path;

pub fn size(dir: &str, query: &Query, json: bool) -> Result<(), Error> {
    let project = Project::open(&resolve_dir(dir))?;
    let narrowed = footprint::of_project(&project)?.narrow(query)?;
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
