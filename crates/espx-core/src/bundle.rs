use crate::error::Error;
use crate::exec;
use crate::fetch;
use crate::paths;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_NAME: &str = "espx.app";

pub const APP_EXECUTABLE: &str = "espx-desktop";

pub const BUNDLED_CLI: &str = "espx";

pub const MARKER: &str = "espx-app.txt";

pub fn app_of(exe: &Path) -> Option<PathBuf> {
    bundle_of(exe).or_else(|| folder_of(exe))
}

fn folder_of(exe: &Path) -> Option<PathBuf> {
    let folder = exe.parent()?;
    (cfg!(windows) && folder.join(MARKER).is_file()).then(|| folder.to_path_buf())
}

fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let is_app = macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents"))
        && app.extension() == Some(OsStr::new("app"));
    is_app.then(|| app.to_path_buf())
}

pub fn running_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    app_of(&paths::canonical_or(exe))
}

pub fn bundled_cli(app: &Path) -> PathBuf {
    if cfg!(windows) {
        app.join(paths::program(BUNDLED_CLI))
    } else {
        app.join("Contents").join("MacOS").join(BUNDLED_CLI)
    }
}

pub fn install(zip: &Path, app: &Path) -> Result<(), Error> {
    if cfg!(windows) {
        install_folder(zip, app)
    } else {
        install_bundle(zip, app)
    }
}

const FOLDER: &str = "espx";

fn install_folder(zip: &Path, app: &Path) -> Result<(), Error> {
    let staging = app.join(format!(".espx-update-{}", std::process::id()));
    let result = unpack_folder(zip, &staging).and_then(|staged| {
        [
            paths::program(BUNDLED_CLI),
            MARKER.to_string(),
            paths::program(APP_EXECUTABLE),
        ]
        .iter()
        .try_for_each(|name| fetch::install(&staged.join(name), &app.join(name)))
    });
    let _ = fs::remove_dir_all(&staging);
    result
}

fn unpack_folder(zip: &Path, staging: &Path) -> Result<PathBuf, Error> {
    let _ = fs::remove_dir_all(staging);
    fs::create_dir_all(staging).map_err(|source| Error::InstallFailed {
        path: staging.display().to_string(),
        source,
    })?;
    let zip_arg = zip.to_string_lossy().into_owned();
    let staging_arg = staging.to_string_lossy().into_owned();
    let output = exec::capture("tar", &["-xf", &zip_arg, "-C", &staging_arg], None, None)?;
    if !output.status.success() {
        return Err(invalid(zip, &output.stderr, "it does not unpack"));
    }
    let staged = staging.join(FOLDER);
    for required in [
        paths::program(BUNDLED_CLI),
        MARKER.to_string(),
        paths::program(APP_EXECUTABLE),
    ] {
        if !staged.join(&required).is_file() {
            return Err(Error::BundleInvalid {
                path: zip.display().to_string(),
                detail: format!("it holds no {FOLDER}/{required}"),
            });
        }
    }
    Ok(staged)
}

fn install_bundle(zip: &Path, app: &Path) -> Result<(), Error> {
    let parent = app
        .parent()
        .ok_or_else(|| Error::NotBundled(app.display().to_string()))?;
    let staging = parent.join(format!(".espx-update-{}", std::process::id()));
    let result = unpack(zip, &staging).and_then(|staged| swap(&staged, app));
    let _ = fs::remove_dir_all(&staging);
    result
}

fn unpack(zip: &Path, staging: &Path) -> Result<PathBuf, Error> {
    let _ = fs::remove_dir_all(staging);
    fs::create_dir_all(staging).map_err(|source| Error::InstallFailed {
        path: staging.display().to_string(),
        source,
    })?;
    let zip_arg = zip.to_string_lossy().into_owned();
    let staging_arg = staging.to_string_lossy().into_owned();
    let output = exec::capture("ditto", &["-x", "-k", &zip_arg, &staging_arg], None, None)?;
    if !output.status.success() {
        return Err(invalid(zip, &output.stderr, "it does not unpack"));
    }
    let staged = staging.join(APP_NAME);
    for required in [APP_EXECUTABLE, BUNDLED_CLI] {
        if !staged
            .join("Contents")
            .join("MacOS")
            .join(required)
            .is_file()
        {
            return Err(Error::BundleInvalid {
                path: zip.display().to_string(),
                detail: format!("it holds no {APP_NAME}/Contents/MacOS/{required}"),
            });
        }
    }
    verify(&staged)?;
    Ok(staged)
}

pub fn verify(app: &Path) -> Result<(), Error> {
    let app_arg = app.to_string_lossy().into_owned();
    let output = exec::capture(
        "codesign",
        &["--verify", "--strict", "--deep", &app_arg],
        None,
        None,
    )?;
    if output.status.success() {
        return Ok(());
    }
    Err(invalid(
        app,
        &output.stderr,
        "its code signature does not verify",
    ))
}

fn invalid(path: &Path, stderr: &[u8], fallback: &str) -> Error {
    let stderr = String::from_utf8_lossy(stderr);
    Error::BundleInvalid {
        path: path.display().to_string(),
        detail: match stderr.trim() {
            "" => fallback.to_string(),
            detail => format!("{fallback} ({detail})"),
        },
    }
}

fn swap(staged: &Path, app: &Path) -> Result<(), Error> {
    let fail = |source: std::io::Error| Error::InstallFailed {
        path: app.display().to_string(),
        source,
    };
    let old = app.with_file_name(format!(".espx-old-{}.app", std::process::id()));
    let had_app = app.exists();
    if had_app {
        fs::rename(app, &old).map_err(fail)?;
    }
    if let Err(error) = fs::rename(staged, app) {
        if had_app {
            let _ = fs::rename(&old, app);
        }
        return Err(fail(error));
    }
    if had_app {
        let _ = fs::remove_dir_all(&old);
    }
    Ok(())
}

pub const RELAUNCH_ENV: &[&str] = &["ESPX_HOME", "ESPX_BASE_URL", "ESPX_TOOLS_URL"];

const RELAUNCH: &str = "pid=$1; app=$2; shift 2; while kill -0 \"$pid\" 2>/dev/null; do sleep 0.1; done; open \"$@\" \"$app\" || open \"$app\"";

pub fn relaunch_args(pid: u32, app: &Path, env: &[(String, String)]) -> Vec<String> {
    let mut args = vec![
        "-c".to_string(),
        RELAUNCH.to_string(),
        "sh".to_string(),
        pid.to_string(),
        app.to_string_lossy().into_owned(),
    ];
    for (name, value) in env {
        args.push("--env".to_string());
        args.push(format!("{name}={value}"));
    }
    args
}

pub fn relaunch(app: &Path) {
    if cfg!(windows) {
        exec::start_after_exit(&app.join(paths::program(APP_EXECUTABLE)));
    } else {
        reopen(app);
    }
}

fn reopen(app: &Path) {
    let env: Vec<(String, String)> = RELAUNCH_ENV
        .iter()
        .filter_map(|name| {
            let value = std::env::var(name).ok().filter(|value| !value.is_empty())?;
            Some(((*name).to_string(), value))
        })
        .collect();
    let args = relaunch_args(std::process::id(), app, &env);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    exec::spawn_detached("/bin/sh", &args);
}

pub fn cli_link() -> PathBuf {
    paths::bin_dir().join(BUNDLED_CLI)
}

pub fn linked_cli(app: &Path) -> bool {
    let target = bundled_cli(app);
    fs::canonicalize(cli_link())
        .is_ok_and(|link| fs::canonicalize(&target).is_ok_and(|target| link == target))
}

pub fn link_cli(app: &Path) -> Result<PathBuf, Error> {
    let target = bundled_cli(app);
    let link = cli_link();
    let fail = |source: std::io::Error| Error::InstallFailed {
        path: link.display().to_string(),
        source,
    };
    if !target.is_file() {
        return Err(Error::NotBundled(app.display().to_string()));
    }
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    let staged = link.with_file_name(format!("{BUNDLED_CLI}.new"));
    let _ = fs::remove_file(&staged);
    symlink(&target, &staged).map_err(fail)?;
    if let Err(error) = fs::rename(&staged, &link) {
        let _ = fs::remove_file(&staged);
        return Err(fail(error));
    }
    Ok(link)
}

#[cfg(unix)]
fn symlink(target: &Path, staged: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, staged)
}

#[cfg(windows)]
fn symlink(target: &Path, staged: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, staged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_an_executable_runs_in() {
        assert_eq!(
            app_of(Path::new(
                "/Users/me/Applications/espx.app/Contents/MacOS/espx"
            )),
            Some(PathBuf::from("/Users/me/Applications/espx.app"))
        );
        assert_eq!(
            app_of(Path::new(
                "/Applications/Other.app/Contents/MacOS/espx-desktop"
            )),
            Some(PathBuf::from("/Applications/Other.app"))
        );
        assert_eq!(app_of(Path::new("/Users/me/.espx/bin/espx")), None);
        assert_eq!(app_of(Path::new("/repo/target/release/espx-desktop")), None);
        assert_eq!(
            app_of(Path::new("/x/espx.app/Contents/Resources/espx")),
            None
        );
        assert_eq!(app_of(Path::new("espx")), None);
    }

    #[test]
    fn a_relaunch_waits_for_this_process_and_keeps_the_espx_environment() {
        let env = [("ESPX_HOME".to_string(), "/tmp/espx home".to_string())];
        let args = relaunch_args(42, Path::new("/A/espx.app"), &env);
        assert_eq!(args[0], "-c");
        assert!(args[1].contains("kill -0"));
        assert_eq!(
            args[2..],
            [
                "sh",
                "42",
                "/A/espx.app",
                "--env",
                "ESPX_HOME=/tmp/espx home"
            ]
        );
        assert_eq!(relaunch_args(42, Path::new("/A/espx.app"), &[]).len(), 5);
    }

    #[cfg(windows)]
    mod windows {
        use super::super::*;

        fn scratch(name: &str) -> PathBuf {
            let dir =
                std::env::temp_dir().join(format!("espx-bundle-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn zip(dir: &Path, files: &[&str]) -> PathBuf {
            let folder = dir.join(FOLDER);
            fs::create_dir_all(&folder).unwrap();
            for name in files {
                fs::write(folder.join(name), format!("new {name}")).unwrap();
            }
            let zip = dir.join("app.zip");
            let (zip_arg, dir_arg) = (zip.display().to_string(), dir.display().to_string());
            let args = ["-a", "-cf", &zip_arg, "-C", &dir_arg, FOLDER];
            assert!(exec::capture("tar", &args, None, None)
                .unwrap()
                .status
                .success());
            zip
        }

        #[test]
        fn an_app_folder_is_known_by_its_marker_and_updated_in_place() {
            let dir = scratch("folder");
            let app = dir.join("installed");
            fs::create_dir_all(&app).unwrap();
            let exe = app.join("espx-desktop.exe");
            fs::write(&exe, "old").unwrap();
            assert_eq!(app_of(&exe), None);
            fs::write(app.join(MARKER), "old").unwrap();
            assert_eq!(app_of(&exe), Some(app.clone()));
            let zip = zip(&dir, &["espx.exe", "espx-desktop.exe", MARKER]);
            install(&zip, &app).unwrap();
            assert_eq!(fs::read_to_string(&exe).unwrap(), "new espx-desktop.exe");
            assert_eq!(
                fs::read_to_string(bundled_cli(&app)).unwrap(),
                "new espx.exe"
            );
            let mut names: Vec<_> = fs::read_dir(&app)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            assert_eq!(names, [MARKER, "espx-desktop.exe", "espx.exe"]);
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_zip_without_the_app_changes_nothing() {
            let dir = scratch("incomplete");
            let app = dir.join("installed");
            fs::create_dir_all(&app).unwrap();
            fs::write(app.join("espx.exe"), "old").unwrap();
            let zip = zip(&dir, &["espx.exe", MARKER]);
            let error = install(&zip, &app).unwrap_err();
            assert!(matches!(error, Error::BundleInvalid { .. }), "{error}");
            assert_eq!(fs::read_to_string(app.join("espx.exe")).unwrap(), "old");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_bundled_cli_sits_beside_the_app() {
        assert_eq!(
            bundled_cli(Path::new("/A/espx.app")),
            PathBuf::from("/A/espx.app/Contents/MacOS/espx")
        );
    }

    #[cfg(target_os = "macos")]
    mod macos {
        use super::super::*;

        fn fixture(name: &str) -> PathBuf {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/release")
                .join(name)
        }

        fn scratch(name: &str) -> PathBuf {
            let dir =
                std::env::temp_dir().join(format!("espx-bundle-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        #[test]
        fn installs_a_signed_app_over_the_old_one() {
            let dir = scratch("install");
            let app = dir.join(APP_NAME);
            fs::create_dir_all(app.join("Contents")).unwrap();
            fs::write(app.join("Contents").join("old"), b"old").unwrap();
            install(&fixture("espx-9.9.9-macos-arm64.zip"), &app).unwrap();
            assert!(bundled_cli(&app).is_file());
            assert!(!app.join("Contents").join("old").exists());
            let leftovers: Vec<_> = fs::read_dir(&dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(leftovers, [APP_NAME]);
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn an_app_changed_after_signing_is_refused_and_nothing_is_replaced() {
            let dir = scratch("tampered");
            let app = dir.join(APP_NAME);
            fs::create_dir_all(app.join("Contents")).unwrap();
            fs::write(app.join("Contents").join("old"), b"old").unwrap();
            let error = install(&fixture("espx-9.9.9-macos-arm64-tampered.zip"), &app).unwrap_err();
            assert!(matches!(error, Error::BundleInvalid { .. }), "{error}");
            assert!(app.join("Contents").join("old").is_file());
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_file_that_is_not_a_zip_is_refused() {
            let dir = scratch("notzip");
            let app = dir.join(APP_NAME);
            let error =
                install(&fixture("espx-9.9.9-aarch64-apple-darwin.tar.gz"), &app).unwrap_err();
            assert!(matches!(error, Error::BundleInvalid { .. }), "{error}");
            assert!(!app.exists());
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
