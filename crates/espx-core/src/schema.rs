use crate::cargo::Project;
use crate::chips::Chip;
use crate::doctor::Check;
use crate::error::ErrorReport;
use crate::espflash::{BoardInfo, Device, Port};
use crate::event::{Event, Stamped};
use crate::fetch::Artifact;
use crate::lease::Lease;
use crate::manifest::{Release, ToolRelease};
use crate::rpc::{
    BuildParams, DevicesParams, DirParams, FlashParams, HelloParams, Method, MonitorParams,
    NewParams, Notification, PortParams, ReplayParams, Request, Response, RunParams, Session,
};
use crate::tools::Sync;
use crate::update::UpdateCheck;
use schemars::generate::SchemaSettings;
use serde_json::{json, Value};

pub const FILE: &str = "schema/espx.json";

pub fn document() -> Value {
    let mut generator = SchemaSettings::draft2020_12().into_generator();
    generator.subschema_for::<Chip>();
    generator.subschema_for::<crate::boards::Board>();
    generator.subschema_for::<crate::deps::Dependency>();
    generator.subschema_for::<crate::rpc::BoardParams>();
    generator.subschema_for::<crate::rpc::ExamplesParams>();
    generator.subschema_for::<Port>();
    generator.subschema_for::<BoardInfo>();
    generator.subschema_for::<Project>();
    generator.subschema_for::<Artifact>();
    generator.subschema_for::<Release>();
    generator.subschema_for::<ToolRelease>();
    generator.subschema_for::<Sync>();
    generator.subschema_for::<UpdateCheck>();
    generator.subschema_for::<Check>();
    generator.subschema_for::<Event>();
    generator.subschema_for::<crate::boot::BootReason>();
    generator.subschema_for::<crate::cargo::Diagnostic>();
    generator.subschema_for::<crate::size::Size>();
    generator.subschema_for::<Stamped>();
    generator.subschema_for::<ErrorReport>();
    generator.subschema_for::<Device>();
    generator.subschema_for::<Lease>();
    generator.subschema_for::<Session>();
    generator.subschema_for::<Request>();
    generator.subschema_for::<Response>();
    generator.subschema_for::<Notification>();
    generator.subschema_for::<Method>();
    generator.subschema_for::<HelloParams>();
    generator.subschema_for::<DevicesParams>();
    generator.subschema_for::<PortParams>();
    generator.subschema_for::<DirParams>();
    generator.subschema_for::<NewParams>();
    generator.subschema_for::<BuildParams>();
    generator.subschema_for::<FlashParams>();
    generator.subschema_for::<RunParams>();
    generator.subschema_for::<MonitorParams>();
    generator.subschema_for::<ReplayParams>();
    generator.subschema_for::<crate::config::ProjectConfig>();
    generator.subschema_for::<crate::config::BoardTarget>();
    generator.subschema_for::<crate::config::Named>();
    generator.subschema_for::<crate::config::AgentPolicy>();
    generator.subschema_for::<crate::config::Action>();
    generator.subschema_for::<crate::audit::Entry>();
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "espx",
        "description": "Every type espx-core returns, as espx --json prints it and as espx serve sends it over JSON-RPC. Generated from the Rust types by cargo test; do not edit.",
        "$defs": generator.take_definitions(true),
    })
}

pub fn text() -> String {
    let mut text = serde_json::to_string_pretty(&document()).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chips;
    use crate::espflash::Usb;
    use std::path::Path;

    #[test]
    fn committed_schema_matches_the_types() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join(FILE);
        let current = text();
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        if committed != current {
            std::fs::write(&path, &current).unwrap();
        }
        assert!(
            committed == current,
            "{FILE} did not match the Rust types and has been rewritten; review and commit it"
        );
    }

    #[test]
    fn every_wire_type_is_defined() {
        let defs = document()["$defs"].as_object().unwrap().clone();
        for name in [
            "AgentAction",
            "AgentPolicy",
            "AuditEntry",
            "BoardTarget",
            "ProjectConfig",
            "Selection",
            "Arch",
            "Artifact",
            "BoardInfo",
            "Check",
            "Chip",
            "Device",
            "ErrorCode",
            "ErrorReport",
            "Event",
            "FlashParams",
            "Frame",
            "Level",
            "MonitorParams",
            "ReplayParams",
            "Stamped",
            "Lease",
            "Method",
            "Notice",
            "Notification",
            "Port",
            "Request",
            "Response",
            "RpcError",
            "Session",
            "Project",
            "Release",
            "Sync",
            "ToolRelease",
            "UpdateCheck",
            "Usb",
        ] {
            assert!(defs.contains_key(name), "{name} missing from the schema");
        }
        let codes = defs["ErrorCode"]["enum"].as_array().unwrap();
        assert!(codes.iter().any(|code| code == "tool_missing"));
        assert!(codes.iter().any(|code| code == "interrupted"));
        assert!(codes.iter().any(|code| code == "port_leased"));
        assert!(codes.iter().any(|code| code == "policy_denied"));
        let methods = defs["Method"]["enum"].as_array().unwrap();
        assert!(methods.iter().any(|method| method == "port.lease"));
        assert!(methods.iter().any(|method| method == "replay"));
        let events = defs["Event"]["oneOf"].as_array().unwrap();
        assert!(events
            .iter()
            .any(|e| e["properties"]["event"]["const"] == "panic"));
    }

    #[test]
    fn chips_and_ports_serialize_in_snake_case() {
        let chip = serde_json::to_value(chips::find("esp32c6").unwrap()).unwrap();
        assert_eq!(chip["arch"], "riscv");
        assert_eq!(chip["rust_target"], "riscv32imac-unknown-none-elf");
        let s3 = serde_json::to_value(chips::find("esp32s3").unwrap()).unwrap();
        assert_eq!(s3["arch"], "xtensa");
        let port = Port {
            path: "/dev/x".to_string(),
            usb: Some(Usb {
                vid: 0x303A,
                pid: 0x1001,
            }),
            description: "board".to_string(),
            board_id: None,
        };
        let text = serde_json::to_string(&port).unwrap();
        assert_eq!(
            text,
            r#"{"path":"/dev/x","usb":{"vid":12346,"pid":4097},"description":"board"}"#
        );
        assert_eq!(serde_json::from_str::<Port>(&text).unwrap(), port);
    }
}
