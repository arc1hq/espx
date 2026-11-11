use crate::error::Error;
use crate::exec;
use crate::fetch;
use crate::manifest::{self, field, is_newer};
use crate::paths;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct UpdateCheck {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes_url: Option<String>,
    pub artifact: Option<fetch::Artifact>,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn check() -> Result<UpdateCheck, Error> {
    let target = fetch::target_triple()
        .ok_or_else(|| Error::UnsupportedPlatform(fetch::platform_description()))?;
    let current = current_version();
    let url = format!(
        "{}/v1/latest.txt?target={target}&current={current}",
        fetch::base_url()
    );
    let release = manifest::parse_release(&fetch::text(&url)?)?;
    let check = UpdateCheck {
        available: is_newer(&release.version, current),
        current: current.to_string(),
        latest: release.version,
        notes_url: release.notes_url,
        artifact: release.artifact,
    };

    let tools_url = format!("{}/v1/tools.txt?target={target}", fetch::base_url());
    let tools = fetch::text(&tools_url)
        .and_then(|body| manifest::parse_tools(&body))
        .map(|tools| {
            tools
                .into_iter()
                .map(|(name, release)| (name, release.version))
                .collect()
        })
        .unwrap_or_default();

    write_cache(&check, &tools);
    Ok(check)
}

pub fn cached_tool_versions() -> BTreeMap<String, String> {
    if disabled() {
        return BTreeMap::new();
    }
    fs::read_to_string(paths::update_cache())
        .map(|content| parse_tool_versions(&content))
        .unwrap_or_default()
}

pub fn parse_tool_versions(content: &str) -> BTreeMap<String, String> {
    content
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let name = key.trim().strip_prefix("tool.")?;
            Some((name.to_string(), value.trim().to_string()))
        })
        .collect()
}

pub fn install(check: &UpdateCheck) -> Result<PathBuf, Error> {
    let artifact = check
        .artifact
        .as_ref()
        .ok_or_else(|| Error::UnsupportedPlatform(fetch::platform_description()))?;
    let exe = std::env::current_exe()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    fetch::fetch_binary(artifact, "esparc", &exe)?;
    Ok(exe)
}

pub fn spawn_background_check() {
    if disabled() || cache_age().is_some_and(|age| age < CHECK_INTERVAL_SECS) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    exec::spawn_detached(&exe, &["update", "--check", "--quiet"]);
}

pub fn cached_notice() -> Option<UpdateCheck> {
    if disabled() {
        return None;
    }
    let cache = read_cache()?;
    cache.available.then_some(cache)
}

fn disabled() -> bool {
    std::env::var_os("ESPARC_NO_UPDATE_CHECK").is_some()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn cache_age() -> Option<u64> {
    let content = fs::read_to_string(paths::update_cache()).ok()?;
    let checked_at: u64 = field(&content, "checked_at")?.parse().ok()?;
    Some(now_secs().saturating_sub(checked_at))
}

fn read_cache() -> Option<UpdateCheck> {
    let content = fs::read_to_string(paths::update_cache()).ok()?;
    let latest = field(&content, "latest")?.to_string();
    let current = current_version();
    Some(UpdateCheck {
        available: is_newer(&latest, current),
        current: current.to_string(),
        latest,
        notes_url: field(&content, "notes_url").map(str::to_string),
        artifact: None,
    })
}

fn write_cache(check: &UpdateCheck, tools: &BTreeMap<String, String>) {
    let path = paths::update_cache();
    let mut content = format!("checked_at={}\nlatest={}\n", now_secs(), check.latest);
    if let Some(notes) = &check.notes_url {
        let _ = writeln!(content, "notes_url={notes}");
    }
    for (name, version) in tools {
        let _ = writeln!(content, "tool.{name}={version}");
    }
    if path.parent().is_some_and(|p| fs::create_dir_all(p).is_ok()) {
        let _ = fs::write(path, content);
    }
}

#[cfg(test)]
mod tests {
    use super::parse_tool_versions;

    #[test]
    fn tool_versions_come_from_the_tool_prefix() {
        let cache = "checked_at=1\nlatest=1.0.0\ntool.espflash=4.5.0\ntool.espup=0.17.1\n";
        let tools = parse_tool_versions(cache);
        assert_eq!(tools.len(), 2);
        assert_eq!(tools["espflash"], "4.5.0");
        assert!(parse_tool_versions("latest=1.0.0\n").is_empty());
    }
}
