use crate::output;
use espx_core::config::Names;
use espx_core::error::Error;
use espx_core::espflash::{self, Device};
use espx_core::tools::{self, Tool};

pub fn run(all: bool, probe: bool, json: bool) -> Result<(), Error> {
    tools::ensure(&[Tool::Espflash])?;
    let ports = espflash::list_ports(all)?;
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
