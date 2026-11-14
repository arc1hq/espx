use crate::bundle;
use crate::error::Error;
use crate::exec;
use crate::fetch;
use crate::manifest::{self, field, is_newer};
use crate::paths;
use crate::signature;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Product {
    Cli,
    Desktop,
}

impl Product {
    pub fn name(self) -> &'static str {
        match self {
            Product::Cli => "cli",
            Product::Desktop => "desktop",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct UpdateCheck {
    pub product: Product,
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes_url: Option<String>,
    pub artifact: Option<fetch::Artifact>,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn latest_url(base: &str, product: Product, target: &str, current: &str) -> String {
    format!(
        "{base}/v1/latest.txt?product={}&target={target}&current={current}",
        product.name()
    )
}

pub fn check(product: Product) -> Result<UpdateCheck, Error> {
    let target = fetch::target_triple()
        .ok_or_else(|| Error::UnsupportedPlatform(fetch::platform_description()))?;
    let current = current_version();
    let url = latest_url(&fetch::base_url(), product, target, current);
    let check = checked(product, current, &fetch::text(&url)?)?;
    match product {
        Product::Cli => {
            let tools_url = format!("{}/v1/tools.txt?target={target}", fetch::tools_url());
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
        }
        Product::Desktop => {}
    }
    Ok(check)
}

pub fn checked(product: Product, current: &str, body: &str) -> Result<UpdateCheck, Error> {
    let release = manifest::parse_release(body)?;
    Ok(UpdateCheck {
        product,
        available: is_newer(&release.version, current),
        current: current.to_string(),
        latest: release.version,
        notes_url: release.notes_url,
        artifact: release.artifact,
    })
}

pub fn download(check: &UpdateCheck, workdir: &Path) -> Result<PathBuf, Error> {
    download_signed(check, workdir, signature::PUBLIC_KEY)
}

fn download_signed(check: &UpdateCheck, workdir: &Path, key: &str) -> Result<PathBuf, Error> {
    let artifact = check
        .artifact
        .as_ref()
        .ok_or_else(|| Error::UnsupportedPlatform(fetch::platform_description()))?;
    let signature_url =
        artifact
            .signature_url
            .as_deref()
            .ok_or_else(|| Error::SignatureMissing {
                file: artifact.file.clone(),
            })?;
    let file = fetch::download(artifact, workdir)?;
    let signature_file = workdir.join(format!("{}.minisig", artifact.file));
    fetch::get(signature_url, &signature_file)?;
    let signature = fs::read_to_string(&signature_file)?;
    if let Err(error) = signature::verify_with(key, &file, &signature, &check.latest) {
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    Ok(file)
}

pub fn workdir(product: Product) -> PathBuf {
    std::env::temp_dir().join(format!(
        "espx-update-{}-{}",
        product.name(),
        std::process::id()
    ))
}

pub fn cargo_bin() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| paths::user_home().map(|home| home.join(".cargo")))
        .map(|dir| dir.join("bin"))
}

pub fn updatable(exe: &Path) -> Result<(), Error> {
    if let Some(app) = bundle::app_of(exe) {
        return Err(Error::ManagedByApp {
            app: app.display().to_string(),
        });
    }
    let in_cargo = cargo_bin().is_some_and(|bin| {
        let bin = bin.canonicalize().unwrap_or(bin);
        exe.parent() == Some(bin.as_path())
    });
    if in_cargo {
        return Err(Error::ManagedByCargo {
            path: exe.display().to_string(),
        });
    }
    Ok(())
}

pub fn running_cli() -> Result<PathBuf, Error> {
    let exe = std::env::current_exe()?;
    Ok(exe.canonicalize().unwrap_or(exe))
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
    let exe = running_cli()?;
    updatable(&exe)?;
    let workdir = workdir(Product::Cli);
    let result = download(check, &workdir)
        .and_then(|archive| fetch::extract(&archive, &workdir, "espx"))
        .and_then(|binary| fetch::install(&binary, &exe));
    let _ = fs::remove_dir_all(&workdir);
    result.map(|()| exe)
}

pub fn spawn_background_check() {
    if disabled() || cache_age().is_some_and(|age| age < CHECK_INTERVAL_SECS) {
        return;
    }
    if running_cli().and_then(|exe| updatable(&exe)).is_err() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    exec::spawn_detached(&exe, &["update", "--check", "--quiet"]);
}

pub fn cached_notice() -> Option<UpdateCheck> {
    if disabled() || running_cli().and_then(|exe| updatable(&exe)).is_err() {
        return None;
    }
    let cache = read_cache()?;
    cache.available.then_some(cache)
}

fn disabled() -> bool {
    std::env::var_os("ESPX_NO_UPDATE_CHECK").is_some()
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
        product: Product::Cli,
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
    use super::*;

    const TEST_KEY: &str = include_str!("../../../tests/fixtures/release/test-key.pub");

    fn release_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/release")
            .canonicalize()
            .unwrap()
    }

    fn test_key() -> &'static str {
        TEST_KEY.lines().nth(1).unwrap().trim()
    }

    fn served(file: &str, signature: Option<&str>) -> String {
        let dir = release_dir();
        let path = dir.join(file);
        let sha = fetch::sha256_file(&path).unwrap();
        let mut body = format!(
            "product=cli\nversion=9.9.9\nfile={file}\nsha256={sha}\nurl=file://{}\n",
            path.display()
        );
        if let Some(signature) = signature {
            let _ = writeln!(
                body,
                "signature_url=file://{}",
                dir.join(signature).display()
            );
        }
        body.push_str("http_status=200\n");
        body
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("espx-update-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    const ARCHIVE: &str = "espx-9.9.9-aarch64-apple-darwin.tar.gz";

    #[test]
    fn tool_versions_come_from_the_tool_prefix() {
        let cache = "checked_at=1\nlatest=1.0.0\ntool.espflash=4.5.0\ntool.espup=0.17.1\n";
        let tools = parse_tool_versions(cache);
        assert_eq!(tools.len(), 2);
        assert_eq!(tools["espflash"], "4.5.0");
        assert!(parse_tool_versions("latest=1.0.0\n").is_empty());
    }

    #[test]
    fn the_latest_url_names_the_product() {
        assert_eq!(
            latest_url("https://espx.dev", Product::Desktop, "aarch64-apple-darwin", "0.1.0"),
            "https://espx.dev/v1/latest.txt?product=desktop&target=aarch64-apple-darwin&current=0.1.0"
        );
    }

    #[test]
    fn a_newer_release_is_available_and_an_older_one_is_not() {
        let body = include_str!("../../../tests/fixtures/latest-desktop.txt");
        let check = checked(Product::Desktop, "0.1.0", body).unwrap();
        assert!(check.available);
        assert_eq!(check.product, Product::Desktop);
        assert!(!checked(Product::Desktop, "0.2.0", body).unwrap().available);
        assert!(!checked(Product::Desktop, "0.3.0", body).unwrap().available);
    }

    #[test]
    fn downloads_and_verifies_a_signed_release() {
        let check = checked(
            Product::Cli,
            "0.1.0",
            &served(ARCHIVE, Some(&format!("{ARCHIVE}.minisig"))),
        )
        .unwrap();
        let workdir = scratch("ok");
        let file = download_signed(&check, &workdir, test_key()).unwrap();
        assert_eq!(file.file_name().unwrap(), ARCHIVE);
        let binary = fetch::extract(&file, &workdir, "espx").unwrap();
        assert!(binary.is_file());
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn a_release_signed_by_another_key_is_refused_and_removed() {
        let check = checked(
            Product::Cli,
            "0.1.0",
            &served(ARCHIVE, Some(&format!("{ARCHIVE}.minisig"))),
        )
        .unwrap();
        let workdir = scratch("key");
        let error = download(&check, &workdir).unwrap_err();
        assert!(matches!(error, Error::SignatureInvalid { .. }), "{error}");
        assert!(!workdir.join(ARCHIVE).exists());
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn a_signature_of_another_file_is_refused() {
        let other = "espx-9.9.9-macos-arm64.zip.minisig";
        let check = checked(Product::Cli, "0.1.0", &served(ARCHIVE, Some(other))).unwrap();
        let workdir = scratch("other");
        let error = download_signed(&check, &workdir, test_key()).unwrap_err();
        assert!(matches!(error, Error::SignatureInvalid { .. }), "{error}");
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn an_unsigned_release_is_refused() {
        let check = checked(Product::Cli, "0.1.0", &served(ARCHIVE, None)).unwrap();
        let workdir = scratch("unsigned");
        let error = download_signed(&check, &workdir, test_key()).unwrap_err();
        assert!(matches!(error, Error::SignatureMissing { .. }), "{error}");
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn a_wrong_checksum_is_refused_before_the_signature() {
        let body =
            served(ARCHIVE, Some(&format!("{ARCHIVE}.minisig"))).replace("sha256=", "sha256=00");
        let check = checked(Product::Cli, "0.1.0", &body).unwrap();
        let workdir = scratch("sha");
        let error = download_signed(&check, &workdir, test_key()).unwrap_err();
        assert!(matches!(error, Error::ChecksumMismatch { .. }), "{error}");
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn an_espx_inside_the_app_or_from_cargo_does_not_update_itself() {
        assert!(matches!(
            updatable(Path::new(
                "/Users/me/Applications/espx.app/Contents/MacOS/espx"
            )),
            Err(Error::ManagedByApp { .. })
        ));
        if let Some(bin) = cargo_bin() {
            assert!(matches!(
                updatable(&bin.canonicalize().unwrap_or(bin).join("espx")),
                Err(Error::ManagedByCargo { .. })
            ));
        }
        assert!(updatable(Path::new("/Users/me/.espx/bin/espx")).is_ok());
    }
}
