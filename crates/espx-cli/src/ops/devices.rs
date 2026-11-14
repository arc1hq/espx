use crate::output;
use espx_core::board::{self, BoardId};
use espx_core::config::Names;
use espx_core::error::Error;
use espx_core::espflash::{self, Device};
use espx_core::hub::Handle;
use espx_core::lease::Lease;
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
        output::port_warnings(&ports);
        return Ok(());
    }

    tools::ensure(&[Tool::Espflash])?;
    let hub = Handle::connect("espx devices");
    super::monitor::through(&hub);
    let mut devices = Vec::with_capacity(ports.len());
    for port in ports {
        let id = BoardId::of(&port);
        let lease = hub.holder(&id).map(|holder| Lease {
            board: id.clone(),
            holder,
        });
        let probed = if hub.is_remote() {
            hub.borrow(&id, None, |port| espflash::board_info(Some(&port.path)))
        } else {
            espflash::board_info(Some(&port.path))
        };
        let (board, error) = match probed {
            Ok(info) => (Some(info), None),
            Err(Error::Interrupted) => return Err(Error::Interrupted),
            Err(e) => (None, Some(e.to_string())),
        };
        devices.push(Device {
            port,
            board,
            error,
            lease,
        });
    }
    if json {
        output::print_json(&devices);
    } else {
        output::print_devices(&devices, &names);
    }
    output::port_warnings(devices.iter().map(|device| &device.port));
    Ok(())
}
