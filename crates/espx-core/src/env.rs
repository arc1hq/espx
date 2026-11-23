use crate::error::Error;
use crate::exec::{self, EnvMap};
use crate::paths;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ENV: OnceLock<Result<EnvMap, String>> = OnceLock::new();

pub fn get() -> Result<&'static EnvMap, Error> {
    match ENV.get_or_init(build) {
        Ok(env) => Ok(env),
        Err(message) => Err(Error::EnvCapture {
            path: paths::export_file().display().to_string(),
            message: message.clone(),
        }),
    }
}

fn build() -> Result<EnvMap, String> {
    let export = paths::export_file();
    let base = if !export.is_file() {
        std::env::vars().collect()
    } else if cfg!(windows) {
        let content = std::fs::read_to_string(&export).map_err(|e| e.to_string())?;
        apply_powershell(std::env::vars().collect(), &content)
    } else {
        capture_sourced_env(&export)?
    };
    Ok(compose(base, &paths::bin_dir(), &paths::fallback_bins()))
}

pub fn compose(mut env: EnvMap, bin: &Path, fallbacks: &[PathBuf]) -> EnvMap {
    take(&mut env, "RUSTUP_TOOLCHAIN");
    let bin = bin.display().to_string();
    let path = take(&mut env, "PATH").unwrap_or_default();
    let mut dirs: Vec<String> = vec![bin.clone()];
    dirs.extend(
        path.split(LIST_SEPARATOR)
            .filter(|dir| !dir.is_empty() && *dir != bin)
            .map(str::to_string),
    );
    for fallback in fallbacks {
        let fallback = fallback.display().to_string();
        if !dirs.contains(&fallback) {
            dirs.push(fallback);
        }
    }
    env.insert("PATH".to_string(), join(&dirs));
    env
}

pub const LIST_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

pub fn join(dirs: &[String]) -> String {
    dirs.join(&LIST_SEPARATOR.to_string())
}

fn key_of(env: &EnvMap, name: &str) -> Option<String> {
    if cfg!(windows) {
        env.keys()
            .find(|key| key.eq_ignore_ascii_case(name))
            .cloned()
    } else {
        env.contains_key(name).then(|| name.to_string())
    }
}

pub fn take(env: &mut EnvMap, name: &str) -> Option<String> {
    let key = key_of(env, name)?;
    env.remove(&key)
}

fn powershell_assignment(line: &str) -> Option<(&str, &str, bool)> {
    let (variable, value) = line.split_once('=')?;
    let variable = variable.trim();
    let name = variable
        .get(..5)
        .filter(|prefix| prefix.eq_ignore_ascii_case("$env:"))
        .and_then(|_| variable.get(5..))?;
    let (literal, rest) = value.trim().strip_prefix('"')?.split_once('"')?;
    let rest = rest.trim();
    let appended = rest
        .strip_prefix('+')
        .is_some_and(|tail| tail.trim().eq_ignore_ascii_case(variable));
    (appended || rest.is_empty()).then_some((name, literal, appended))
}

pub fn apply_powershell(mut env: EnvMap, content: &str) -> EnvMap {
    for line in export_lines(content) {
        let Some((name, literal, appended)) = powershell_assignment(&line) else {
            continue;
        };
        let before = take(&mut env, name).unwrap_or_default();
        let value = if appended {
            format!("{literal}{before}")
        } else {
            literal.to_string()
        };
        env.insert(name.to_string(), value);
    }
    env
}

fn msys(path: &str) -> String {
    let slashes = path.replace('\\', "/");
    match slashes.split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => {
            format!("/{}/{rest}", drive.to_ascii_lowercase())
        }
        _ => slashes,
    }
}

pub fn shell_lines() -> Result<Vec<String>, Error> {
    let bin = paths::bin_dir().display().to_string();
    let export = paths::export_file();
    if cfg!(windows) {
        if std::env::var_os("SHELL").is_some() {
            return Ok(vec![format!("export PATH=\"{}:$PATH\"", msys(&bin))]);
        }
        let mut lines = vec![format!("$env:PATH = \"{bin};$env:PATH\"")];
        if export.is_file() {
            lines.extend(export_lines(&std::fs::read_to_string(&export)?));
        }
        return Ok(lines);
    }
    let mut lines = vec![format!("export PATH=\"{bin}:$PATH\"")];
    if export.is_file() {
        let content = std::fs::read_to_string(&export)?;
        lines.extend(export_lines(&content));
    }
    Ok(lines)
}

pub fn export_lines(content: &str) -> Vec<String> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

pub fn capture_sourced_env(file: &Path) -> Result<EnvMap, String> {
    let script = r#"source "$1" >/dev/null && env -0"#;
    let file_str = file.display().to_string();
    let output = exec::capture("bash", &["-c", script, "bash", &file_str], None, None)
        .map_err(|e| e.to_string())?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{} exited with {}\n{}",
            file.display(),
            output.status,
            stderr.trim()
        ));
    }
    Ok(parse_env0(&output.stdout))
}

pub fn parse_env0(bytes: &[u8]) -> EnvMap {
    let mut env = EnvMap::new();
    for chunk in bytes.split(|&b| b == 0) {
        if chunk.is_empty() {
            continue;
        }
        let chunk = String::from_utf8_lossy(chunk);
        let Some((key, value)) = chunk.split_once('=') else {
            continue;
        };
        if key.is_empty() || key.starts_with("BASH_FUNC_") || key.contains('%') {
            continue;
        }
        env.insert(key.to_string(), value.to_string());
    }
    env
}

pub fn find_on_path(env: &EnvMap, program: &str) -> Option<PathBuf> {
    key_of(env, "PATH")
        .and_then(|key| env.get(&key))?
        .split(LIST_SEPARATOR)
        .filter(|dir| !dir.is_empty())
        .find_map(|dir| program_in(Path::new(dir), program))
}

pub fn program_in(dir: &Path, program: &str) -> Option<PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    suffixes
        .iter()
        .map(|suffix| dir.join(format!("{program}{suffix}")))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

#[cfg(windows)]
pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_with_path(path: &str) -> EnvMap {
        EnvMap::from([("PATH".to_string(), listed(path))])
    }

    fn listed(path: &str) -> String {
        path.replace(':', &LIST_SEPARATOR.to_string())
    }

    #[test]
    fn compose_prepends_bin_once_and_drops_rustup_toolchain() {
        let mut base = env_with_path("/usr/bin:/home/me/.espx/bin:/bin");
        base.insert("RUSTUP_TOOLCHAIN".to_string(), "stable".to_string());
        base.insert("HOME".to_string(), "/home/me".to_string());

        let env = compose(base, Path::new("/home/me/.espx/bin"), &[]);
        assert_eq!(env["PATH"], listed("/home/me/.espx/bin:/usr/bin:/bin"));
        assert!(!env.contains_key("RUSTUP_TOOLCHAIN"));
        assert_eq!(env["HOME"], "/home/me");

        let empty = compose(EnvMap::new(), Path::new("/x/bin"), &[]);
        assert_eq!(empty["PATH"], "/x/bin");
    }

    #[test]
    fn compose_appends_cargo_and_homebrew_when_an_app_launch_left_them_out() {
        let fallbacks = [
            PathBuf::from("/home/me/.cargo/bin"),
            PathBuf::from("/opt/homebrew/bin"),
        ];
        let app = compose(
            env_with_path("/usr/bin:/bin:/usr/sbin:/sbin"),
            Path::new("/home/me/.espx/bin"),
            &fallbacks,
        );
        assert_eq!(
            app["PATH"],
            listed("/home/me/.espx/bin:/usr/bin:/bin:/usr/sbin:/sbin:/home/me/.cargo/bin:/opt/homebrew/bin")
        );
        let shell = compose(
            env_with_path("/opt/homebrew/bin:/home/me/.cargo/bin:/usr/bin"),
            Path::new("/home/me/.espx/bin"),
            &fallbacks,
        );
        assert_eq!(
            shell["PATH"],
            listed("/home/me/.espx/bin:/opt/homebrew/bin:/home/me/.cargo/bin:/usr/bin")
        );
    }

    #[test]
    fn parses_env0_entries() {
        let input = b"PATH=/usr/bin:/bin\0MULTI=line one\nline two\0OPTS=-a=1 -b=2\0";
        let env = parse_env0(input);
        assert_eq!(env["PATH"], "/usr/bin:/bin");
        assert_eq!(env["MULTI"], "line one\nline two");
        assert_eq!(env["OPTS"], "-a=1 -b=2");
    }

    #[test]
    fn skips_exported_functions_and_malformed_entries() {
        let input = b"BASH_FUNC_foo%%=() { echo hi\n}\0notanentry\0GOOD=1\0\0";
        let env = parse_env0(input);
        assert_eq!(env.len(), 1);
        assert_eq!(env["GOOD"], "1");
    }

    #[cfg(windows)]
    #[test]
    fn the_path_variable_is_found_whatever_its_case() {
        let base = EnvMap::from([("Path".to_string(), r"C:\Windows".to_string())]);
        let env = compose(base, Path::new(r"D:\espx\bin"), &[]);
        assert_eq!(env["PATH"], r"D:\espx\bin;C:\Windows");
        assert_eq!(env.len(), 1);
    }

    #[test]
    fn an_espup_powershell_export_sets_and_prepends_variables() {
        let content = include_str!("../../../tests/fixtures/export-esp.ps1");
        let base = EnvMap::from([("PATH".to_string(), r"C:\Windows".to_string())]);
        let env = apply_powershell(base, content);
        let esp = r"D:\coding\.espx-target\rustup\toolchains\esp";
        let gcc = format!(r"{esp}\xtensa-esp-elf\bin");
        let clang = format!(r"{esp}\xtensa-esp32-elf-clang\esp-clang\bin");
        assert_eq!(env["PATH"], format!(r"{gcc};{clang};C:\Windows"));
        assert_eq!(env["LIBCLANG_PATH"], format!(r"{clang}\libclang.dll"));
        assert_eq!(env.len(), 2);
        assert!(apply_powershell(EnvMap::new(), "Write-Host hi\n").is_empty());
    }

    #[test]
    fn a_windows_path_is_spelled_for_git_bash() {
        assert_eq!(msys(r"C:\Users\me\.espx\bin"), "/c/Users/me/.espx/bin");
        assert_eq!(msys("/home/me"), "/home/me");
    }

    #[cfg(unix)]
    #[test]
    fn sources_a_real_export_file() {
        let dir = std::env::temp_dir().join(format!("espx-env-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("export-esp.sh");
        std::fs::write(&file, include_str!("../../../tests/fixtures/export-esp.sh")).unwrap();

        let env = capture_sourced_env(&file).unwrap();
        assert!(env["PATH"].starts_with("/Users/rds_agi/.rustup/toolchains/esp/xtensa-esp-elf/"));
        assert!(env["LIBCLANG_PATH"].ends_with("esp-clang/lib"));

        std::fs::write(&file, "exit 3\n").unwrap();
        assert!(capture_sourced_env(&file).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_lines_keep_only_statements() {
        let lines = export_lines(include_str!("../../../tests/fixtures/export-esp.sh"));
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("export PATH="));
        assert!(lines[1].starts_with("export LIBCLANG_PATH="));
        assert!(export_lines("# comment\n\n").is_empty());
    }

    #[test]
    fn finds_an_executable_on_the_env_path() {
        let dir = std::env::temp_dir().join(format!("espx-env-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(paths::program("espx-sample"));
        std::fs::write(&program, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = join(&[
            "/nonexistent".into(),
            String::new(),
            dir.display().to_string(),
        ]);
        let env = EnvMap::from([("PATH".to_string(), path)]);
        assert_eq!(find_on_path(&env, "espx-sample"), Some(program));
        assert!(find_on_path(&env, "espx-not-a-real-tool").is_none());
        assert!(find_on_path(&EnvMap::new(), "espx-sample").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
