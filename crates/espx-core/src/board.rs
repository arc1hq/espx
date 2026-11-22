#![expect(clippy::disallowed_methods)]

use crate::error::Error;
use crate::espflash::{self, Port, Usb};
use crate::event::Event;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serialport::{SerialPortInfo, SerialPortType};
use std::fmt;
use std::path::Path;
use std::time::Duration;

#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct BoardId(pub String);

impl BoardId {
    pub fn of(port: &Port) -> BoardId {
        port.usb
            .as_ref()
            .and_then(|usb| usb.serial_number.as_deref())
            .map(str::trim)
            .filter(|serial| !serial.is_empty())
            .map_or_else(
                || BoardId(port.path.clone()),
                |serial| BoardId(serial.to_string()),
            )
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_path(&self) -> bool {
        let id = self.0.as_str();
        id.starts_with('/')
            || id
                .get(..3)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("COM"))
                && id.len() > 3
                && id[3..].bytes().all(|byte| byte.is_ascii_digit())
    }

    pub fn file_name(&self) -> String {
        self.0
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>()
            .trim_matches(['_', '.'])
            .to_string()
    }
}

impl fmt::Display for BoardId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for BoardId {
    fn from(id: &str) -> BoardId {
        BoardId(id.to_string())
    }
}

pub fn ports(all: bool) -> Result<Vec<Port>, Error> {
    let found = serialport::available_ports().map_err(|e| Error::BoardUnreachable {
        port: None,
        detail: format!("could not list the serial ports: {}", e.description),
    })?;
    Ok(select(
        found.into_iter().map(port).collect(),
        all,
        cfg!(target_os = "macos"),
    ))
}

pub fn port(info: SerialPortInfo) -> Port {
    let (usb, description) = match info.port_type {
        SerialPortType::UsbPort(usb) => {
            let description = [usb.manufacturer.as_deref(), usb.product.as_deref()]
                .into_iter()
                .flatten()
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let usb = Usb {
                vid: usb.vid,
                pid: usb.pid,
                serial_number: usb.serial_number,
                manufacturer: usb.manufacturer,
                product: usb.product,
            };
            (Some(usb), description)
        }
        SerialPortType::PciPort => (None, "PCI serial port".to_string()),
        SerialPortType::BluetoothPort => (None, "Bluetooth serial port".to_string()),
        SerialPortType::Unknown => (None, "Unknown type of port".to_string()),
    };
    Port {
        board_id: usb
            .as_ref()
            .and_then(crate::boards::identify)
            .map(|board| board.id.to_string()),
        warning: espflash::PortWarning::of(
            usb.as_ref(),
            &info.port_name,
            cfg!(target_os = "macos"),
        ),
        path: info.port_name,
        usb,
        description,
    }
}

pub fn is_dev_board(port: &Port) -> bool {
    port.usb
        .as_ref()
        .is_some_and(|usb| usb.interface().is_some())
}

pub fn select(ports: Vec<Port>, all: bool, macos: bool) -> Vec<Port> {
    let mut ports: Vec<Port> = ports
        .into_iter()
        .filter(|port| !(macos && port.path.starts_with("/dev/tty.")))
        .filter(|port| all || is_dev_board(port))
        .collect();
    ports.sort_by(|a, b| a.path.cmp(&b.path));
    ports.dedup_by(|a, b| a.path == b.path);
    ports
}

pub fn find<'a>(ports: &'a [Port], wanted: &str) -> Option<&'a Port> {
    let callout = wanted
        .strip_prefix("/dev/tty.")
        .map(|name| format!("/dev/cu.{name}"));
    ports
        .iter()
        .find(|port| port.path == wanted)
        .or_else(|| {
            ports
                .iter()
                .find(|port| Some(&port.path) == callout.as_ref())
        })
        .or_else(|| {
            ports
                .iter()
                .find(|port| BoardId::of(port).as_str() == wanted)
        })
}

pub fn resolve(project: Option<&Path>, wanted: Option<&str>) -> Result<Port, Error> {
    let wanted = wanted
        .map(str::to_string)
        .or_else(|| project.and_then(espflash::pinned_port));
    let all = ports(true)?;
    if let Some(wanted) = wanted {
        return find(&all, &wanted)
            .cloned()
            .ok_or_else(|| Error::BoardUnreachable {
                port: Some(wanted.clone()),
                detail: "no such serial port is connected".to_string(),
            });
    }
    pick(&all)
}

pub fn pick(ports: &[Port]) -> Result<Port, Error> {
    let boards: Vec<&Port> = ports.iter().filter(|port| is_dev_board(port)).collect();
    match boards.as_slice() {
        [one] => Ok((*one).clone()),
        _ => Err(Error::PortRequired {
            ports: boards.into_iter().map(|p| p.path.clone()).collect(),
        }),
    }
}

pub fn changes(before: &[Port], after: &[Port]) -> Vec<Event> {
    let same = |a: &Port, b: &Port| a.path == b.path && BoardId::of(a) == BoardId::of(b);
    let detached = before
        .iter()
        .filter(|old| !after.iter().any(|new| same(old, new)))
        .map(|old| Event::Detached {
            path: old.path.clone(),
        });
    let attached = after
        .iter()
        .filter(|new| !before.iter().any(|old| same(old, new)))
        .map(|new| Event::Attached { port: new.clone() });
    detached.chain(attached).collect()
}

pub fn watch(
    interval: Duration,
    sink: &mut dyn FnMut(&Event) -> Result<(), Error>,
) -> Result<(), Error> {
    watch_with(&mut || ports(false), interval, sink)
}

pub fn watch_with(
    list: &mut dyn FnMut() -> Result<Vec<Port>, Error>,
    interval: Duration,
    sink: &mut dyn FnMut(&Event) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut seen = Vec::new();
    loop {
        let now = list()?;
        for event in changes(&seen, &now) {
            sink(&event)?;
        }
        seen = now;
        std::thread::sleep(interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serialport::UsbPortInfo;

    fn usb_info(path: &str, vid: u16, serial: Option<&str>) -> SerialPortInfo {
        SerialPortInfo {
            port_name: path.to_string(),
            port_type: SerialPortType::UsbPort(UsbPortInfo {
                vid,
                pid: 0x1001,
                serial_number: serial.map(str::to_string),
                manufacturer: Some("Espressif".to_string()),
                product: Some("USB JTAG/serial debug unit".to_string()),
            }),
        }
    }

    fn c6() -> Vec<Port> {
        vec![
            port(usb_info(
                "/dev/cu.usbmodem2101",
                0x303A,
                Some("58:8C:81:53:AD:2C"),
            )),
            port(usb_info(
                "/dev/tty.usbmodem2101",
                0x303A,
                Some("58:8C:81:53:AD:2C"),
            )),
            port(SerialPortInfo {
                port_name: "/dev/cu.Bluetooth-Incoming-Port".to_string(),
                port_type: SerialPortType::BluetoothPort,
            }),
            port(usb_info("/dev/cu.usbserial-1", 0xBEEF, None)),
        ]
    }

    #[test]
    fn an_id_without_a_serial_number_is_the_port_path() {
        assert!(BoardId("/dev/cu.usbserial-0001".into()).is_path());
        assert!(BoardId("COM3".into()).is_path());
        assert!(!BoardId("C0:4E:30:37:1B:BC".into()).is_path());
        assert!(!BoardId("COMET".into()).is_path());
        let bridged = BoardId::of(&port(usb_info("/dev/cu.usbserial-0001", 0x10C4, None)));
        assert!(bridged.is_path());
    }

    #[test]
    fn usb_ports_carry_serial_manufacturer_and_product() {
        let ports = c6();
        let usb = ports[0].usb.as_ref().unwrap();
        assert_eq!(usb.vid, 0x303A);
        assert_eq!(usb.serial_number.as_deref(), Some("58:8C:81:53:AD:2C"));
        assert_eq!(usb.manufacturer.as_deref(), Some("Espressif"));
        assert_eq!(ports[0].description, "Espressif USB JTAG/serial debug unit");
        assert_eq!(ports[0].board_id, None);
        assert_eq!(ports[2].usb, None);
        assert_eq!(ports[2].description, "Bluetooth serial port");
    }

    #[test]
    fn a_board_is_its_serial_number_else_its_path() {
        let ports = c6();
        assert_eq!(BoardId::of(&ports[0]).as_str(), "58:8C:81:53:AD:2C");
        assert_eq!(BoardId::of(&ports[3]).as_str(), "/dev/cu.usbserial-1");
        assert_eq!(
            BoardId::from("58:8C:81:53:AD:2C").file_name(),
            "58_8C_81_53_AD_2C"
        );
        assert_eq!(
            BoardId::from("/dev/cu.usbmodem1").file_name(),
            "dev_cu.usbmodem1"
        );
        assert_eq!(
            serde_json::to_string(&BoardId::of(&ports[0])).unwrap(),
            r#""58:8C:81:53:AD:2C""#
        );
    }

    #[test]
    fn macos_lists_only_the_callout_device_and_dev_boards_by_default() {
        let boards = select(c6(), false, true);
        assert_eq!(boards.len(), 1);
        assert_eq!(boards[0].path, "/dev/cu.usbmodem2101");
        let all = select(c6(), true, true);
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|p| !p.path.starts_with("/dev/tty.")));
        assert_eq!(select(c6(), true, false).len(), 4);
    }

    #[test]
    fn ports_are_found_by_path_or_board_id_and_one_board_is_picked() {
        let ports = select(c6(), true, true);
        assert_eq!(
            find(&ports, "58:8C:81:53:AD:2C").map(|p| p.path.as_str()),
            Some("/dev/cu.usbmodem2101")
        );
        assert!(find(&ports, "/dev/cu.usbserial-1").is_some());
        assert!(find(&ports, "/dev/cu.nothing").is_none());
        assert_eq!(
            find(&ports, "/dev/tty.usbmodem2101").map(|p| p.path.as_str()),
            Some("/dev/cu.usbmodem2101")
        );
        assert_eq!(pick(&ports).unwrap().path, "/dev/cu.usbmodem2101");
        assert!(matches!(
            pick(&[]),
            Err(Error::PortRequired { ports }) if ports.is_empty()
        ));
        let mut two = ports.clone();
        two.push(port(usb_info("/dev/cu.usbmodem9", 0x303A, Some("other"))));
        assert!(matches!(
            pick(&two),
            Err(Error::PortRequired { ports }) if ports.len() == 2
        ));
    }

    #[test]
    fn changes_report_detached_then_attached() {
        let before = select(c6(), false, true);
        assert_eq!(
            changes(&[], &before),
            vec![Event::Attached {
                port: before[0].clone()
            }]
        );
        assert!(changes(&before, &before).is_empty());
        assert_eq!(
            changes(&before, &[]),
            vec![Event::Detached {
                path: "/dev/cu.usbmodem2101".to_string()
            }]
        );
        let swapped = vec![port(usb_info(
            "/dev/cu.usbmodem2101",
            0x303A,
            Some("another"),
        ))];
        let events = changes(&before, &swapped);
        assert!(matches!(events[0], Event::Detached { .. }));
        assert!(matches!(events[1], Event::Attached { .. }));
    }

    #[test]
    fn watch_polls_until_the_sink_fails() {
        let board = select(c6(), false, true);
        let mut polls = vec![Vec::new(), board.clone(), board.clone(), Vec::new()].into_iter();
        let mut seen = Vec::new();
        let result = watch_with(
            &mut || Ok(polls.next().unwrap_or_default()),
            Duration::from_millis(1),
            &mut |event| {
                seen.push(event.clone());
                if seen.len() == 2 {
                    Err(Error::Interrupted)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(result, Err(Error::Interrupted)));
        assert!(
            matches!(&seen[0], Event::Attached { port } if port.path == "/dev/cu.usbmodem2101")
        );
        assert!(matches!(&seen[1], Event::Detached { path } if path == "/dev/cu.usbmodem2101"));
    }
}
