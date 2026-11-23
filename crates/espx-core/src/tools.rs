use crate::chips::{Arch, Chip};
use crate::error::Error;
use crate::exec::{self, Sink};
use crate::fetch;
use crate::manifest::Tools;
use crate::paths;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Espflash,
    CargoEspflash,
    EspGenerate,
    Espup,
    ProbeRs,
}

impl Tool {
    pub const CORE: [Tool; 3] = [Tool::Espflash, Tool::CargoEspflash, Tool::EspGenerate];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Espflash => "espflash",
            Tool::CargoEspflash => "cargo-espflash",
            Tool::EspGenerate => "esp-generate",
            Tool::Espup => "espup",
            Tool::ProbeRs => "probe-rs",
        }
    }

    pub fn path(self) -> PathBuf {
        paths::bin_dir().join(paths::program(self.name()))
    }

    pub fn is_installed(self) -> bool {
        self.path().is_file()
    }

    pub fn installed_version(self) -> Option<String> {
        let output = exec::capture(self.path(), &["--version"], None, None).ok()?;
        if !output.status.success() {
            return None;
        }
        parse_version_line(&String::from_utf8_lossy(&output.stdout))
    }
}

pub fn parse_version_line(stdout: &str) -> Option<String> {
    let first_line = stdout.lines().find(|line| !line.trim().is_empty())?;
    let version = first_line.split_whitespace().nth(1)?;
    Some(version.to_string())
}

pub fn generate_project(
    chip: &str,
    name: &str,
    dir: &Path,
    options: &[String],
    interactive: bool,
    sink: Sink,
) -> Result<(), Error> {
    let dir_str = dir.display().to_string();
    let mut args = vec!["--chip", chip, "--skip-update-check"];
    if !options.iter().any(|option| option == "defmt") {
        args.extend(["--option", "log"]);
    }
    if !interactive {
        args.push("--headless");
    }
    for option in options.iter().filter(|option| *option != "log") {
        args.push("--option");
        args.push(option);
    }
    args.extend(["--output-path", &dir_str, name]);
    let status = exec::run(Tool::EspGenerate.path(), &args, None, Some(dir), sink)?;
    exec::check_status(status, "esp-generate")
}

pub fn espup_install(chips: &[&Chip]) -> Result<(), Error> {
    let targets = chips
        .iter()
        .filter(|chip| chip.arch == Arch::Xtensa)
        .map(|chip| chip.id)
        .collect::<Vec<_>>()
        .join(",");
    let export = paths::export_file().display().to_string();
    let status = exec::run(
        Tool::Espup.path(),
        &["install", "--targets", &targets, "--export-file", &export],
        None,
        None,
        Sink::Stderr,
    )?;
    exec::check_status(status, "espup install")
}

pub fn espup_uninstall() -> Result<(), Error> {
    let status = exec::run(
        Tool::Espup.path(),
        &["uninstall"],
        None,
        None,
        Sink::Inherit,
    )?;
    exec::check_status(status, "espup uninstall")
}

pub fn ensure(tools: &[Tool]) -> Result<(), Error> {
    match tools.iter().find(|tool| !tool.is_installed()) {
        Some(Tool::ProbeRs) => Err(Error::ProbeMissing),
        Some(missing) => Err(Error::ToolMissing(missing.name())),
        None => Ok(()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "sync", content = "detail", rename_all = "snake_case")]
pub enum Sync {
    UpToDate(String),
    Install {
        version: String,
        size: Option<u64>,
        previous: Option<String>,
    },
}

pub fn plan(tool: Tool, tools: &Tools) -> Result<Sync, Error> {
    let release = tools
        .get(tool.name())
        .ok_or_else(|| Error::ToolUnavailable {
            tool: tool.name(),
            target: fetch::target_triple().unwrap_or("this platform"),
        })?;
    let installed = tool.installed_version();
    if installed.as_deref() == Some(release.version.as_str()) {
        return Ok(Sync::UpToDate(release.version.clone()));
    }
    Ok(Sync::Install {
        version: release.version.clone(),
        size: release.artifact.size,
        previous: installed,
    })
}

pub fn install(tool: Tool, tools: &Tools) -> Result<(), Error> {
    let release = tools
        .get(tool.name())
        .ok_or_else(|| Error::ToolUnavailable {
            tool: tool.name(),
            target: fetch::target_triple().unwrap_or("this platform"),
        })?;
    fetch::fetch_binary(
        &release.artifact,
        &paths::program(tool.name()),
        &tool.path(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_line_takes_the_second_word() {
        let versions = include_str!("../../../tests/fixtures/versions.txt");
        let parsed: Vec<_> = versions
            .lines()
            .map(|line| parse_version_line(line).unwrap())
            .collect();
        assert_eq!(
            parsed,
            ["4.5.0", "4.5.0", "1.3.0", "0.17.1", "0.32.0", "1.29.0", "1.98.1"]
        );
        assert_eq!(
            parse_version_line("\nesp-generate 0.6.0").as_deref(),
            Some("0.6.0")
        );
        assert_eq!(parse_version_line("nonsense"), None);
        assert_eq!(parse_version_line(""), None);
    }

    #[test]
    fn tool_paths_live_in_the_bin_dir() {
        let installed = |name: &str| paths::bin_dir().join(paths::program(name));
        assert_eq!(Tool::Espflash.path(), installed("espflash"));
        assert_eq!(Tool::CargoEspflash.path(), installed("cargo-espflash"));
        assert_eq!(
            Tool::CORE.map(Tool::name),
            ["espflash", "cargo-espflash", "esp-generate"]
        );
        assert_eq!(Tool::ProbeRs.path(), installed("probe-rs"));
        assert!(!Tool::CORE.contains(&Tool::ProbeRs));
    }

    #[test]
    fn plan_reports_missing_tools_in_the_manifest() {
        let tools = Tools::new();
        assert!(matches!(
            plan(Tool::Espflash, &tools),
            Err(Error::ToolUnavailable {
                tool: "espflash",
                ..
            })
        ));
    }
}
