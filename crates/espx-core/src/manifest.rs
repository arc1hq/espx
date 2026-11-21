use crate::error::Error;
use crate::fetch::Artifact;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Release {
    pub version: String,
    pub notes_url: Option<String>,
    pub artifact: Option<Artifact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct ToolRelease {
    pub version: String,
    pub artifact: Artifact,
}

pub type Tools = BTreeMap<String, ToolRelease>;

pub fn field<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    content.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim())
    })
}

fn check_status(body: &str) -> Result<(), Error> {
    if let Some(message) = field(body, "error") {
        return Err(Error::Manifest(message.to_string()));
    }
    match field(body, "http_status") {
        Some(status) if status != "200" => Err(Error::Manifest(format!(
            "the release API answered HTTP {status}"
        ))),
        _ => Ok(()),
    }
}

fn artifact(body: &str, prefix: &str) -> Option<Artifact> {
    let get = |key: &str| field(body, &format!("{prefix}{key}"));
    Some(Artifact {
        file: get("file")?.to_string(),
        url: get("url")?.to_string(),
        sha256: get("sha256")?.to_string(),
        size: get("size").and_then(|s| s.parse().ok()),
        signature_url: get("signature_url").map(str::to_string),
    })
}

pub fn parse_release(body: &str) -> Result<Release, Error> {
    check_status(body)?;
    let version = field(body, "version")
        .ok_or_else(|| Error::Manifest("the response had no version".to_string()))?
        .to_string();
    Ok(Release {
        version,
        notes_url: field(body, "notes_url").map(str::to_string),
        artifact: artifact(body, ""),
    })
}

pub fn parse_tools(body: &str) -> Result<Tools, Error> {
    check_status(body)?;
    let mut tools = Tools::new();
    for line in body.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some((name, "version")) = key.trim().split_once('.') else {
            continue;
        };
        let prefix = format!("{name}.");
        let artifact = artifact(body, &prefix).ok_or_else(|| {
            Error::Manifest(format!(
                "the tools manifest lists {name} without an artifact"
            ))
        })?;
        tools.insert(
            name.to_string(),
            ToolRelease {
                version: value.trim().to_string(),
                artifact,
            },
        );
    }
    if tools.is_empty() {
        return Err(Error::Manifest("the tools manifest is empty".to_string()));
    }
    Ok(tools)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (a_nums, a_pre) = split_version(candidate);
    let (b_nums, b_pre) = split_version(current);

    for i in 0..a_nums.len().max(b_nums.len()) {
        let a = a_nums.get(i).copied().unwrap_or(0);
        let b = b_nums.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    b_pre && !a_pre
}

fn split_version(version: &str) -> (Vec<u64>, bool) {
    let version = version.trim().trim_start_matches('v');
    let (core, pre) = match version.find(['-', '+']) {
        Some(i) => (&version[..i], true),
        None => (version, false),
    };
    let nums = core
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect();
    (nums, pre)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATEST: &str = include_str!("../../../tests/fixtures/latest.txt");
    const LATEST_DESKTOP: &str = include_str!("../../../tests/fixtures/latest-desktop.txt");
    const TOOLS: &str = include_str!("../../../tests/fixtures/tools.txt");

    #[test]
    fn version_ordering() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("0.2", "0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.1.0"));
        assert!(is_newer("0.2.0", "0.2.0-rc.1"));
        assert!(!is_newer("0.2.0-rc.1", "0.2.0"));
    }

    #[test]
    fn parses_a_latest_response() {
        let release = parse_release(LATEST).unwrap();
        assert_eq!(release.version, "0.2.0");
        assert_eq!(
            release.notes_url.as_deref(),
            Some("https://www.espx.dev/changelog#0.2.0")
        );
        let artifact = release.artifact.unwrap();
        assert_eq!(artifact.file, "espx-0.2.0-aarch64-apple-darwin.tar.gz");
        assert_eq!(artifact.size, Some(538_922));
        assert!(artifact
            .url
            .starts_with("https://www.espx.dev/v1/download/0.2.0/"));
        assert_eq!(
            artifact.signature_url.as_deref(),
            Some(
                "https://www.espx.dev/v1/download/0.2.0/espx-0.2.0-aarch64-apple-darwin.tar.gz.minisig"
            )
        );
    }

    #[test]
    fn parses_a_desktop_latest_response() {
        let release = parse_release(LATEST_DESKTOP).unwrap();
        assert_eq!(release.version, "0.2.0");
        let artifact = release.artifact.unwrap();
        assert_eq!(artifact.file, "espx-0.2.0-macos-arm64.zip");
        assert!(artifact.signature_url.unwrap().ends_with(".zip.minisig"));
    }

    #[test]
    fn incomplete_artifact_is_dropped_not_fatal() {
        let body = "version=0.3.1\nfile=espx.tar.gz\nurl=https://example.test/espx.tar.gz\n";
        let release = parse_release(body).unwrap();
        assert_eq!(release.version, "0.3.1");
        assert!(release.artifact.is_none());
    }

    #[test]
    fn api_errors_and_bad_statuses_surface() {
        assert!(parse_release("error=no build for target 'x'\nhttp_status=404\n").is_err());
        assert!(parse_release("http_status=502\n").is_err());
        assert!(parse_release("version=0.2.0\nhttp_status=200\n").is_ok());
        assert!(parse_tools("error=no tools published yet\nhttp_status=404\n").is_err());
        assert!(parse_tools("http_status=200\n").is_err());
    }

    #[test]
    fn parses_the_tools_manifest() {
        let tools = parse_tools(TOOLS).unwrap();
        assert_eq!(
            tools.keys().cloned().collect::<Vec<_>>(),
            [
                "cargo-espflash",
                "esp-generate",
                "espflash",
                "espup",
                "probe-rs"
            ]
        );
        let espflash = &tools["espflash"];
        assert_eq!(espflash.version, "4.5.0");
        assert_eq!(
            espflash.artifact.file,
            "espflash-4.5.0-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            espflash.artifact.url,
            "https://esparc.arc1.io/v1/download/tools/espflash/4.5.0/espflash-4.5.0-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(tools["espup"].version, "0.17.1");
        assert_eq!(tools["probe-rs"].version, "0.32.0");
        assert_eq!(tools["esp-generate"].artifact.size, Some(2_345_678));
    }

    #[test]
    fn a_tool_without_an_artifact_is_an_error() {
        assert!(parse_tools("espflash.version=4.5.0\n").is_err());
    }

    #[test]
    fn field_reads_the_first_match() {
        let content = "checked_at=1756700000\nlatest=0.9.0\nnotes_url=https://example.test\n";
        assert_eq!(field(content, "latest"), Some("0.9.0"));
        assert_eq!(field(content, "checked_at"), Some("1756700000"));
        assert_eq!(field(content, "missing"), None);
    }
}
