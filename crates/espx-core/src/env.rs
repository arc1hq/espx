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
    let base = if export.is_file() {
        capture_sourced_env(&export)?
    } else {
        std::env::vars().collect()
    };
    Ok(compose(base, &paths::bin_dir(), &paths::fallback_bins()))
}

pub fn compose(mut env: EnvMap, bin: &Path, fallbacks: &[PathBuf]) -> EnvMap {
    env.remove("RUSTUP_TOOLCHAIN");
    let bin = bin.display().to_string();
    let path = env.remove("PATH").unwrap_or_default();
    let mut dirs: Vec<String> = vec![bin.clone()];
    dirs.extend(
        path.split(':')
            .filter(|dir| !dir.is_empty() && *dir != bin)
            .map(str::to_string),
    );
    for fallback in fallbacks {
        let fallback = fallback.display().to_string();
        if !dirs.contains(&fallback) {
            dirs.push(fallback);
        }
    }
    env.insert("PATH".to_string(), dirs.join(":"));
    env
}

pub fn shell_lines() -> Result<Vec<String>, Error> {
    let mut lines = vec![format!(
        "export PATH=\"{}:$PATH\"",
        paths::bin_dir().display()
    )];
    let export = paths::export_file();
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
    env.get("PATH")?
        .split(':')
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(program))
        .find(|candidate| is_executable(candidate))
}

pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_with_path(path: &str) -> EnvMap {
        EnvMap::from([("PATH".to_string(), path.to_string())])
    }

    #[test]
    fn compose_prepends_bin_once_and_drops_rustup_toolchain() {
        let mut base = env_with_path("/usr/bin:/home/me/.espx/bin:/bin");
        base.insert("RUSTUP_TOOLCHAIN".to_string(), "stable".to_string());
        base.insert("HOME".to_string(), "/home/me".to_string());

        let env = compose(base, Path::new("/home/me/.espx/bin"), &[]);
        assert_eq!(env["PATH"], "/home/me/.espx/bin:/usr/bin:/bin");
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
            "/home/me/.espx/bin:/usr/bin:/bin:/usr/sbin:/sbin:/home/me/.cargo/bin:/opt/homebrew/bin"
        );
        let shell = compose(
            env_with_path("/opt/homebrew/bin:/home/me/.cargo/bin:/usr/bin"),
            Path::new("/home/me/.espx/bin"),
            &fallbacks,
        );
        assert_eq!(
            shell["PATH"],
            "/home/me/.espx/bin:/opt/homebrew/bin:/home/me/.cargo/bin:/usr/bin"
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
        let found = find_on_path(&env_with_path("/nonexistent::/bin:/usr/bin"), "sh").unwrap();
        assert!(found.ends_with("sh"));
        assert!(find_on_path(&env_with_path("/bin"), "espx-not-a-real-tool").is_none());
        assert!(find_on_path(&EnvMap::new(), "sh").is_none());
    }
}
