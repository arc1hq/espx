use crate::output::{port_warnings, print_doctor, print_json, warn};
use espx_core::board;
use espx_core::doctor;
use espx_core::update;

pub fn run(json: bool) {
    let checks = doctor::checks();
    let notice = update::cached_notice().map(|check| {
        format!(
            "espx {} is available (you have {}). Run `espx update`.",
            check.latest, check.current
        )
    });
    if json {
        print_json(&checks);
        if let Some(notice) = &notice {
            warn(notice);
        }
    } else {
        print_doctor(&checks, notice.as_deref());
    }
    if let Ok(ports) = board::ports(false) {
        port_warnings(&ports);
    }
}
