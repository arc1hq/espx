use crate::output;
use espx_core::board;
use espx_core::config::Names;
use espx_core::error::Error;
use espx_core::espflash::{self, Device};
use espx_core::tools::{self, Tool};
use std::time::Duration;

pub fn watch(json: bool) -> Result<(), Error> {
    output::step("watching for boards (Ctrl+C exits)");
    board::watch(Duration::from_millis(500), &mut super::monitor::print(json))
}

pub fn run(all: bool, probe: bool, json: bool) -> Result<(), Error> {
    let ports = board::ports(all)?;
    let names = Names::load().unwrap_or_else(|e| {
        output::warn(&e.to_string());
        Names::default()
    });
    if !probe {
        if json {
            output::print_json(&ports);
        } else {
            output::print_ports(&ports, &names);
        }
        return Ok(());
    }

    tools::ensure(&[Tool::Espflash])?;
    let mut devices = Vec::with_capacity(ports.len());
    for port in ports {
        let (board, error) = match espflash::board_info(Some(&port.path)) {
            Ok(info) => (Some(info), None),
            Err(Error::Interrupted) => return Err(Error::Interrupted),
            Err(e) => (None, Some(e.to_string())),
        };
        devices.push(Device {
            port,
            board,
            error,
            lease: None,
        });
    }
    if json {
        output::print_json(&devices);
    } else {
        output::print_devices(&devices, &names);
    }
    Ok(())
}
