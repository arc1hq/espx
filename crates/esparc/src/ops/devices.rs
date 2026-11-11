use crate::output;
use esparc_core::error::Error;
use esparc_core::espflash::{self, Device};
use esparc_core::tools::{self, Tool};

pub fn run(all: bool, probe: bool, json: bool) -> Result<(), Error> {
    tools::ensure(&[Tool::Espflash])?;
    let ports = espflash::list_ports(all)?;
    if !probe {
        if json {
            output::print_json(&ports);
        } else {
            output::print_ports(&ports);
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
        output::print_devices(&devices);
    }
    Ok(())
}
