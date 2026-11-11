use crate::output::{print_doctor, print_json, warn};
use esparc_core::doctor;
use esparc_core::update;

pub fn run(json: bool) {
    let checks = doctor::checks();
    let notice = update::cached_notice().map(|check| {
        format!(
            "esparc {} is available (you have {}). Run `esparc update`.",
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
}
