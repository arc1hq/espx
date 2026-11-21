use crate::chips;
use crate::env;
use crate::manifest::is_newer;
use crate::paths;
use crate::rustup;
use crate::tools::Tool;
use crate::update;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", content = "detail", rename_all = "snake_case")]
pub enum Status {
    Ok(String),
    Missing,
    Outdated { installed: String, latest: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Check {
    pub name: String,
    #[serde(flatten)]
    pub status: Status,
    pub optional: bool,
    pub fix: String,
}

pub fn checks() -> Vec<Check> {
    let mut checks = Vec::new();
    let env = env::get().ok();

    checks.push(program_check("rustup", env.and_then(|_| rustup::version())));
    checks.push(program_check(
        "cargo",
        env.and_then(|_| rustup::cargo_version()),
    ));

    let latest = update::cached_tool_versions();
    for tool in Tool::CORE {
        checks.push(tool_check(
            tool,
            latest.get(tool.name()).map(String::as_str),
            false,
        ));
    }

    let components = rustup::installed_components().unwrap_or_default();
    checks.push(Check {
        name: "rust-src".to_string(),
        status: if rustup::missing(&["rust-src"], &components).is_empty() {
            Status::Ok("installed".to_string())
        } else {
            Status::Missing
        },
        optional: false,
        fix: "espx setup".to_string(),
    });

    let targets = rustup::installed_targets().unwrap_or_default();
    for target in chips::riscv_targets(chips::riscv()) {
        let example = chips::riscv()
            .into_iter()
            .find(|chip| chip.rust_target == target)
            .map_or("esp32c6", |chip| chip.id);
        checks.push(Check {
            name: target.to_string(),
            status: if rustup::missing(&[target], &targets).is_empty() {
                Status::Ok("installed".to_string())
            } else {
                Status::Missing
            },
            optional: false,
            fix: format!("espx setup --chip {example}"),
        });
    }

    checks.push(tool_check(
        Tool::Espup,
        latest.get("espup").map(String::as_str),
        true,
    ));
    checks.push(Check {
        name: "esp toolchain".to_string(),
        status: if rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) {
            Status::Ok("rustup toolchain `esp` (Xtensa: esp32, esp32s2, esp32s3)".to_string())
        } else {
            Status::Missing
        },
        optional: true,
        fix: "espx setup --chip esp32s3".to_string(),
    });
    let export = paths::export_file();
    checks.push(Check {
        name: "export file".to_string(),
        status: if export.is_file() {
            Status::Ok(export.display().to_string())
        } else {
            Status::Missing
        },
        optional: true,
        fix: "espx setup --chip esp32s3".to_string(),
    });
    checks.push(tool_check(
        Tool::ProbeRs,
        latest.get("probe-rs").map(String::as_str),
        true,
    ));
    checks
}

fn program_check(name: &str, version: Option<String>) -> Check {
    Check {
        name: name.to_string(),
        status: version.map_or(Status::Missing, Status::Ok),
        optional: false,
        fix: "install Rust from https://rustup.rs".to_string(),
    }
}

fn tool_check(tool: Tool, latest: Option<&str>, optional: bool) -> Check {
    let status = match (tool.installed_version(), latest) {
        (Some(installed), Some(latest)) if is_newer(latest, &installed) => Status::Outdated {
            installed,
            latest: latest.to_string(),
        },
        (Some(installed), _) => Status::Ok(installed),
        (None, _) => Status::Missing,
    };
    Check {
        name: tool.name().to_string(),
        status,
        optional,
        fix: match (tool, optional) {
            (Tool::ProbeRs, _) => "espx setup --probe".to_string(),
            (_, true) => "espx setup --chip esp32s3".to_string(),
            (_, false) => "espx setup".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_flatten_their_status() {
        let ok = Check {
            name: "cargo".to_string(),
            status: Status::Ok("1.90.0".to_string()),
            optional: false,
            fix: "install Rust".to_string(),
        };
        assert_eq!(
            serde_json::to_string(&ok).unwrap(),
            r#"{"name":"cargo","status":"ok","detail":"1.90.0","optional":false,"fix":"install Rust"}"#
        );
        let outdated = Check {
            status: Status::Outdated {
                installed: "4.4.0".to_string(),
                latest: "4.5.0".to_string(),
            },
            ..ok.clone()
        };
        let text = serde_json::to_string(&outdated).unwrap();
        assert!(
            text.contains(r#""status":"outdated","detail":{"installed":"4.4.0","latest":"4.5.0"}"#)
        );
        assert_eq!(serde_json::from_str::<Check>(&text).unwrap(), outdated);
        let missing = Check {
            status: Status::Missing,
            ..ok
        };
        assert!(serde_json::to_string(&missing)
            .unwrap()
            .contains(r#""status":"missing","optional""#));
    }

    #[test]
    fn tool_checks_compare_against_the_cached_latest() {
        let check = tool_check(Tool::Espup, Some("0.0.1"), true);
        assert_eq!(check.name, "espup");
        assert!(check.optional);
        assert_eq!(check.fix, "espx setup --chip esp32s3");
        assert!(!matches!(check.status, Status::Outdated { .. }));
        assert_eq!(program_check("rustup", None).status, Status::Missing);
        let probe = tool_check(Tool::ProbeRs, None, true);
        assert_eq!((probe.name.as_str(), probe.optional), ("probe-rs", true));
        assert_eq!(probe.fix, "espx setup --probe");
    }
}
