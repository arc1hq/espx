use crate::error::Error;
use crate::exec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// espx's own releases: `/v1/latest` and `install.sh`.
pub const DEFAULT_BASE_URL: &str = "https://espx.dev";
/// The pinned tool mirror (`/v1/tools`). esparc's mirror serves the same
/// espflash, cargo-espflash, esp-generate and espup builds until espx.dev
/// takes over.
pub const DEFAULT_TOOLS_URL: &str = "https://esparc.arc1.io";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Artifact {
    pub file: String,
    pub url: String,
    pub sha256: String,
    pub size: Option<u64>,
}

pub fn base_url() -> String {
    env_url("ESPX_BASE_URL").unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
}

/// `ESPX_TOOLS_URL`, else `ESPX_BASE_URL` (one local server can stand in for
/// both), else the mirror.
pub fn tools_url() -> String {
    env_url("ESPX_TOOLS_URL")
        .or_else(|| env_url("ESPX_BASE_URL"))
        .unwrap_or_else(|| DEFAULT_TOOLS_URL.to_string())
}

fn env_url(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|url| !url.trim().is_empty())
        .map(|url| url.trim_end_matches('/').to_string())
}

pub fn target_triple() -> Option<&'static str> {
    match (std::env::consts::ARCH, std::env::consts::OS) {
        ("aarch64", "macos") => Some("aarch64-apple-darwin"),
        ("aarch64", "linux") => Some("aarch64-unknown-linux-gnu"),
        ("x86_64", "linux") => Some("x86_64-unknown-linux-gnu"),
        _ => None,
    }
}

pub fn platform_description() -> String {
    format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
}

pub fn text(url: &str) -> Result<String, Error> {
    let output = exec::capture(
        "curl",
        &[
            "-sSL",
            "--max-time",
            "15",
            "--retry",
            "1",
            "-w",
            "\nhttp_status=%{http_code}\n",
            url,
        ],
        None,
        None,
    )?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(Error::Fetch {
            url: url.to_string(),
            detail: if detail.is_empty() {
                "no response".to_string()
            } else {
                detail.to_string()
            },
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn download(artifact: &Artifact, workdir: &Path) -> Result<PathBuf, Error> {
    fs::create_dir_all(workdir)?;
    let archive = workdir.join(&artifact.file);
    let archive_arg = archive.to_string_lossy().into_owned();

    let output = exec::capture(
        "curl",
        &[
            "-fsSL",
            "--retry",
            "2",
            "--max-time",
            "600",
            "-o",
            &archive_arg,
            &artifact.url,
        ],
        None,
        None,
    )?;
    exec::check_status(output.status, &format!("downloading {}", artifact.file))?;

    let actual = sha256_file(&archive)?;
    if actual != artifact.sha256.to_ascii_lowercase() {
        return Err(Error::ChecksumMismatch {
            file: artifact.file.clone(),
            expected: artifact.sha256.clone(),
            actual,
        });
    }
    Ok(archive)
}

pub fn extract(archive: &Path, workdir: &Path, name: &str) -> Result<PathBuf, Error> {
    let archive_arg = archive.to_string_lossy().into_owned();
    let workdir_arg = workdir.to_string_lossy().into_owned();
    let output = exec::capture(
        "tar",
        &["-xzf", &archive_arg, "-C", &workdir_arg],
        None,
        None,
    )?;
    exec::check_status(output.status, &format!("extracting {}", archive.display()))?;

    let binary = workdir.join(name);
    if !binary.is_file() {
        return Err(Error::ArchiveMissing {
            file: archive
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            name: name.to_string(),
        });
    }
    Ok(binary)
}

pub fn install(binary: &Path, dest: &Path) -> Result<(), Error> {
    let fail = |source: std::io::Error| Error::InstallFailed {
        path: dest.display().to_string(),
        source,
    };
    let staged = dest.with_file_name(format!(
        "{}.new",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    fs::copy(binary, &staged).map_err(fail)?;
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).map_err(fail)?;
    if let Err(e) = fs::rename(&staged, dest) {
        let _ = fs::remove_file(&staged);
        return Err(fail(e));
    }
    Ok(())
}

pub fn fetch_binary(artifact: &Artifact, name: &str, dest: &Path) -> Result<(), Error> {
    let workdir = std::env::temp_dir().join(format!("espx-fetch-{}-{}", name, std::process::id()));
    let result = download(artifact, &workdir)
        .and_then(|archive| extract(&archive, &workdir, name))
        .and_then(|binary| install(&binary, dest));
    let _ = fs::remove_dir_all(&workdir);
    result
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        }))
}

pub fn source_archive(url: &str, dest: &Path) -> Result<PathBuf, Error> {
    static CACHE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let _guard = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if dest.join(".complete").is_file() {
        return Ok(dest.to_path_buf());
    }
    let parent = dest
        .parent()
        .ok_or_else(|| Error::Examples("cache path has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let stage = parent.join(format!(
        ".fetch-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir(&stage)?;
    let result = (|| {
        let archive = stage.join("source.tar.gz");
        let output = exec::capture(
            "curl",
            &[
                "-fsSL",
                "--retry",
                "2",
                "--max-time",
                "120",
                "-o",
                &archive.to_string_lossy(),
                url,
            ],
            None,
            None,
        )?;
        if output.status.code().is_none() {
            return Err(Error::Interrupted);
        }
        if !output.status.success() {
            return Err(Error::Fetch {
                url: url.into(),
                detail: String::from_utf8_lossy(&output.stderr).trim().into(),
            });
        }
        let unpacked = stage.join("source");
        fs::create_dir(&unpacked)?;
        let output = exec::capture(
            "tar",
            &[
                "-xzf",
                &archive.to_string_lossy(),
                "--strip-components=1",
                "-C",
                &unpacked.to_string_lossy(),
            ],
            None,
            None,
        )?;
        exec::check_status(output.status, "extracting esp-hal examples")?;
        if !unpacked.join("examples").is_dir() {
            return Err(Error::Examples(
                "tag archive contains no examples directory".into(),
            ));
        }
        fs::write(unpacked.join(".complete"), url)?;
        match fs::rename(&unpacked, dest) {
            Ok(()) => (),
            Err(_) if dest.join(".complete").is_file() => (),
            Err(error) => return Err(error.into()),
        }
        Ok(dest.to_path_buf())
    })();
    let _ = fs::remove_dir_all(stage);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("espx-fetch-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn source_cache_is_published_after_extraction_and_reused_offline() {
        let root = scratch("source-cache");
        let source = root.join("tag/examples");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("hello.rs"), "fn main() {}\n").unwrap();
        let archive = root.join("source.tar.gz");
        assert!(std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&root)
            .arg("tag")
            .status()
            .unwrap()
            .success());
        let url = format!("file://{}", archive.display());
        let dest = root.join("cache/esp-hal-v1.1.0");
        assert_eq!(source_archive(&url, &dest).unwrap(), dest);
        fs::remove_file(&archive).unwrap();
        assert_eq!(source_archive(&url, &dest).unwrap(), dest);
        assert!(dest.join("examples/hello.rs").is_file());
        let failed = root.join("cache/failed");
        assert!(source_archive(&url, &failed).is_err());
        assert!(!failed.exists());
        assert_eq!(fs::read_dir(root.join("cache")).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hashes_a_file_off_disk() {
        let dir = scratch("sha");
        let path = dir.join("abc");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_finds_the_named_binary_or_fails() {
        let dir = scratch("extract");
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("espflash"), b"#!/bin/sh\n").unwrap();
        let archive = dir.join("espflash.tar.gz");
        let status = std::process::Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(&src)
            .arg("espflash")
            .status()
            .unwrap();
        assert!(status.success());

        let out = dir.join("out");
        fs::create_dir_all(&out).unwrap();
        let binary = extract(&archive, &out, "espflash").unwrap();
        assert!(binary.is_file());
        assert!(matches!(
            extract(&archive, &out, "espup"),
            Err(Error::ArchiveMissing { name, .. }) if name == "espup"
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_creates_the_parent_and_marks_executable() {
        let dir = scratch("install");
        let binary = dir.join("tool");
        fs::write(&binary, b"bin").unwrap();
        let dest = dir.join("bin").join("tool");
        install(&binary, &dest).unwrap();
        let mode = fs::metadata(&dest).unwrap().permissions().mode();
        assert_eq!(mode & 0o755, 0o755);
        assert!(!dir.join("bin").join("tool.new").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn base_url_defaults_to_production() {
        assert!(base_url().starts_with("http"));
        assert!(!base_url().ends_with('/'));
        assert!(tools_url().starts_with("http"));
        assert!(!tools_url().ends_with('/'));
    }
}
