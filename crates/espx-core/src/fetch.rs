use crate::error::Error;
use crate::exec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_BASE_URL: &str = "https://www.espx.dev";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Artifact {
    pub file: String,
    pub url: String,
    pub sha256: String,
    pub size: Option<u64>,
    pub signature_url: Option<String>,
}

pub fn base_url() -> String {
    env_url("ESPX_BASE_URL").unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
}

pub fn tools_url() -> String {
    env_url("ESPX_TOOLS_URL").unwrap_or_else(base_url)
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
        ("x86_64", "windows") => Some("x86_64-pc-windows-msvc"),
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

pub fn get(url: &str, dest: &Path) -> Result<(), Error> {
    let dest_arg = dest.to_string_lossy().into_owned();
    let output = exec::capture(
        "curl",
        &[
            "-fsSL",
            "--retry",
            "2",
            "--max-time",
            "600",
            "-o",
            &dest_arg,
            url,
        ],
        None,
        None,
    )?;
    if output.status.success() {
        return Ok(());
    }
    exec::exit_code(output.status)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(Error::Fetch {
        url: url.to_string(),
        detail: match stderr.trim() {
            "" => "the download failed".to_string(),
            detail => detail.to_string(),
        },
    })
}

pub fn download(artifact: &Artifact, workdir: &Path) -> Result<PathBuf, Error> {
    fs::create_dir_all(workdir)?;
    let archive = workdir.join(&artifact.file);
    get(&artifact.url, &archive)?;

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
    executable(&staged).map_err(fail)?;
    if let Err(e) = replace(&staged, dest) {
        let _ = fs::remove_file(&staged);
        return Err(fail(e));
    }
    Ok(())
}

#[cfg(unix)]
fn executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(windows)]
fn executable(path: &Path) -> std::io::Result<()> {
    fs::metadata(path).map(|_| ())
}

const ASIDE: &str = ".espx-old-";

fn aside(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}{ASIDE}{}", std::process::id()))
}

fn sweep_aside(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let prefix = format!("{}{ASIDE}", name.to_string_lossy());
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn replace(staged: &Path, dest: &Path) -> std::io::Result<()> {
    if cfg!(windows) {
        sweep_aside(dest);
    }
    let Err(error) = fs::rename(staged, dest) else {
        return Ok(());
    };
    if !cfg!(windows) || !dest.is_file() {
        return Err(error);
    }
    let old = aside(dest);
    fs::rename(dest, &old)?;
    if let Err(error) = fs::rename(staged, dest) {
        let _ = fs::rename(&old, dest);
        return Err(error);
    }
    let _ = fs::remove_file(&old);
    Ok(())
}

pub fn remove_program(path: &Path) -> std::io::Result<()> {
    let beside = path.parent().unwrap_or(path);
    remove_program_from(path, beside)
}

pub fn remove_program_from(path: &Path, same_drive: &Path) -> std::io::Result<()> {
    let Err(error) = fs::remove_file(path) else {
        return Ok(());
    };
    if !cfg!(windows) || !path.is_file() {
        return Err(error);
    }
    let name = aside(path);
    let name = name.file_name().unwrap_or_default();
    let elsewhere = std::env::temp_dir().join(name);
    let old = if fs::rename(path, &elsewhere).is_ok() {
        elsewhere
    } else {
        let near = same_drive.join(name);
        fs::rename(path, &near)?;
        near
    };
    exec::remove_after_exit(&old);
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
    Ok(hex(&hasher.finalize()))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex(&Sha256::digest(bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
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

    fn tar(archive: &Path, dir: &Path, name: &str) {
        let archive = archive.to_str().unwrap();
        let dir = dir.to_str().unwrap();
        let output = exec::capture("tar", &["-czf", archive, "-C", dir, name], None, None).unwrap();
        assert!(output.status.success());
    }

    #[cfg(windows)]
    #[test]
    fn a_running_program_is_replaced_and_removed() {
        let dir = scratch("running");
        let root = std::env::var_os("SystemRoot").unwrap();
        let ping = Path::new(&root).join("System32").join("ping.exe");
        let program = dir.join("espx-test-tool.exe");
        fs::copy(&ping, &program).unwrap();
        let arguments = ["-n", "30", "127.0.0.1"];
        let run = |program: PathBuf| {
            std::thread::spawn(move || exec::capture(&program, &arguments, None, None));
            std::thread::sleep(std::time::Duration::from_secs(1));
        };
        run(program.clone());
        let newer = dir.join("newer");
        fs::write(&newer, b"newer").unwrap();
        install(&newer, &program).unwrap();
        assert_eq!(fs::read(&program).unwrap(), b"newer");

        let other = dir.join("espx-test-other.exe");
        fs::copy(&ping, &other).unwrap();
        run(other.clone());
        remove_program(&other).unwrap();
        assert!(!other.exists());
        let _ = exec::capture(
            "taskkill",
            &["/IM", "espx-test-tool.exe*", "/F"],
            None,
            None,
        );
        let _ = exec::capture(
            "taskkill",
            &["/IM", "espx-test-other.exe*", "/F"],
            None,
            None,
        );
        let _ = fs::remove_dir_all(&dir);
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
        tar(&archive, &src, "espflash");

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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dest).unwrap().permissions().mode();
            assert_eq!(mode & 0o755, 0o755);
        }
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
