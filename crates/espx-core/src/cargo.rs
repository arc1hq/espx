use crate::chips::{self, Chip};
use crate::env;
use crate::error::Error;
use crate::event::Event;
use crate::exec::{self, Sink};
use crate::rustup;
use crate::size::{self, Size};
use crate::tools::{self, Tool};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Project {
    pub dir: PathBuf,
    pub name: String,
    pub channel: Option<String>,
    pub target: Option<String>,
    pub chip: Option<&'static Chip>,
    pub defmt: bool,
}

impl Project {
    pub fn open(dir: &Path) -> Result<Project, Error> {
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml"))
            .map_err(|_| Error::NotProject(dir.display().to_string()))?;
        let toolchain = std::fs::read_to_string(dir.join("rust-toolchain.toml")).ok();
        let config = std::fs::read_to_string(dir.join(".cargo").join("config.toml")).ok();

        let target = config.as_deref().and_then(parse_build_target);
        Ok(Project {
            dir: dir.to_path_buf(),
            name: parse_bin_name(&manifest).unwrap_or_else(|| {
                dir.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            }),
            channel: toolchain.as_deref().and_then(parse_channel),
            defmt: parse_defmt(&manifest),
            chip: target
                .as_deref()
                .and_then(|target| parse_chip(&manifest, target)),
            target,
        })
    }

    pub fn wants_esp_toolchain(&self) -> bool {
        self.channel.as_deref() == Some(rustup::XTENSA_TOOLCHAIN)
    }

    pub fn release_binary(&self) -> Option<PathBuf> {
        let path = self
            .dir
            .join("target")
            .join(self.target.as_deref()?)
            .join("release")
            .join(&self.name);
        path.is_file().then_some(path)
    }

    pub fn describe(&self) -> String {
        match self.chip {
            Some(chip) => format!("{} for the {}", self.name, chip.name),
            None => self.name.clone(),
        }
    }
}

fn without_comment(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if quote == Some('"') && ch == '\\' {
            escaped = true;
            continue;
        }
        if matches!(ch, '\'' | '"') {
            if quote == Some(ch) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(ch);
            }
        }
        if ch == '#' && quote.is_none() {
            return &line[..index];
        }
    }
    line
}

pub fn toml_string(content: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;
    for line in content.lines() {
        let line = without_comment(line).trim();
        if line.starts_with('[') {
            if in_section {
                return None;
            }
            let name = line.trim_matches(|c| c == '[' || c == ']').trim();
            in_section = name == section;
            continue;
        }
        if !in_section {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            return Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
        }
    }
    None
}

pub fn parse_channel(toolchain_toml: &str) -> Option<String> {
    toml_string(toolchain_toml, "toolchain", "channel")
}

pub fn parse_build_target(config_toml: &str) -> Option<String> {
    toml_string(config_toml, "build", "target")
}

pub fn parse_bin_name(cargo_toml: &str) -> Option<String> {
    toml_string(cargo_toml, "bin", "name").or_else(|| toml_string(cargo_toml, "package", "name"))
}

pub fn parse_defmt(cargo_toml: &str) -> bool {
    toml_string(cargo_toml, "dependencies", "defmt").is_some()
}

pub fn parse_chip(cargo_toml: &str, target: &str) -> Option<&'static Chip> {
    let candidates: Vec<&'static Chip> = chips::CHIPS
        .iter()
        .filter(|chip| chip.rust_target == target)
        .collect();
    match candidates.as_slice() {
        [] => None,
        [only] => Some(only),
        many => {
            let mut named = many
                .iter()
                .filter(|chip| cargo_toml.contains(&format!("\"{}\"", chip.id)));
            let first = named.next();
            named.next().map_or(first.copied(), |_| None)
        }
    }
}

fn ensure_toolchain(project: &Project) -> Result<(), Error> {
    if project.wants_esp_toolchain() && !rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) {
        return Err(Error::XtensaToolchainMissing {
            chip: project.chip.map_or("esp32s3", |chip| chip.id).to_string(),
        });
    }
    Ok(())
}

fn prepare(project: &Project) -> Result<&'static exec::EnvMap, Error> {
    rustup::ensure()?;
    ensure_toolchain(project)?;
    env::get()
}

fn run_cargo(project: &Project, args: &[String], what: &str, sink: Sink) -> Result<(), Error> {
    let env = prepare(project)?;
    run_cargo_in(project, env, args, what, sink)
}

fn run_cargo_in(
    project: &Project,
    env: &exec::EnvMap,
    args: &[String],
    what: &str,
    sink: Sink,
) -> Result<(), Error> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let status = exec::run("cargo", &args, Some(env), Some(&project.dir), sink)?;
    exec::check_status(status, what)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Diagnostic {
    pub level: String,
    pub code: Option<String>,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub rendered: Option<String>,
}

impl Diagnostic {
    pub fn is_summary(&self) -> bool {
        self.file.is_none()
            && (self.message.ends_with("emitted") || self.message.starts_with("aborting due to"))
    }

    pub fn place(&self) -> Option<String> {
        let file = self.file.as_deref()?;
        Some(match (self.line, self.column) {
            (Some(line), Some(column)) => format!("{file}:{line}:{column}"),
            (Some(line), None) => format!("{file}:{line}"),
            _ => file.to_string(),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    Diagnostic(Diagnostic),
    Executable { name: String, path: PathBuf },
    Other,
    Text(String),
}

pub fn parse_message(line: &str) -> Message {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Message::Text(line.to_string());
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    let number = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    match value.get("reason").and_then(Value::as_str) {
        Some("compiler-message") => {
            let Some(message) = value.get("message") else {
                return Message::Other;
            };
            let span = message
                .get("spans")
                .and_then(Value::as_array)
                .and_then(|spans| {
                    spans
                        .iter()
                        .find(|s| s.get("is_primary").and_then(Value::as_bool) == Some(true))
                });
            Message::Diagnostic(Diagnostic {
                level: text(message, "level").unwrap_or_default(),
                code: message.get("code").and_then(|code| text(code, "code")),
                message: text(message, "message").unwrap_or_default(),
                file: span.and_then(|s| text(s, "file_name")),
                line: span.and_then(|s| number(s, "line_start")),
                column: span.and_then(|s| number(s, "column_start")),
                rendered: text(message, "rendered"),
            })
        }
        Some("compiler-artifact") => match (
            value.get("target").and_then(|t| text(t, "name")),
            text(&value, "executable"),
        ) {
            (Some(name), Some(path)) => Message::Executable {
                name,
                path: PathBuf::from(path),
            },
            _ => Message::Other,
        },
        Some(_) => Message::Other,
        None => Message::Text(line.to_string()),
    }
}

fn build_args(color: bool, extra: &[String]) -> Vec<String> {
    let format = if color {
        "--message-format=json-diagnostic-rendered-ansi"
    } else {
        "--message-format=json"
    };
    let mut args = vec![
        "build".to_string(),
        "--release".to_string(),
        format.to_string(),
    ];
    args.extend(extra.iter().cloned());
    args
}

pub fn build(
    project: &Project,
    extra: &[String],
    color: bool,
    board_flash: Option<u64>,
    sink: Sink,
    on_event: &mut dyn FnMut(&Event),
) -> Result<Option<Size>, Error> {
    let env = prepare(project)?;
    let args = build_args(color, extra);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut errors = 0;
    let mut executables = Vec::new();
    let status = exec::run_split(
        "cargo",
        &args,
        Some(env),
        Some(&project.dir),
        &mut |line| match parse_message(&line) {
            Message::Diagnostic(diagnostic) => {
                if diagnostic.level == "error" {
                    errors += 1;
                }
                on_event(&Event::Diagnostic(diagnostic));
            }
            Message::Executable { name, path } => executables.push((name, path)),
            Message::Text(text) => on_event(&Event::line(text)),
            Message::Other => {}
        },
        sink,
    )?;
    match status.code() {
        None => return Err(Error::Interrupted),
        Some(code) if code != 0 => return Err(Error::BuildFailed { errors, code }),
        Some(_) => {}
    }
    let elf = executables
        .iter()
        .rev()
        .find(|(name, _)| *name == project.name)
        .or(executables.last())
        .map(|(_, path)| path.clone())
        .or_else(|| project.release_binary());
    let (Some(elf), Some(target)) = (elf, project.target.as_deref()) else {
        return Ok(None);
    };
    let size = match size::read(&elf, target, &project.dir, board_flash) {
        Ok(size) => size,
        Err(message) => {
            on_event(&Event::Warning { message });
            return Ok(None);
        }
    };
    on_event(&Event::Size(size));
    match size.partition() {
        Some(partition) if !size.fits() => Err(Error::ImageTooLarge {
            flash: size.flash,
            partition: partition.size,
            basis: partition.basis,
        }),
        _ => Ok(Some(size)),
    }
}

pub fn clean(project: &Project, sink: Sink) -> Result<(), Error> {
    run_cargo(project, &["clean".to_string()], "cargo clean", sink)
}

const FLASH_LOG: &str = "info,espflash::connection=debug";

fn logged(env: &exec::EnvMap) -> exec::EnvMap {
    let mut env = env.clone();
    env.insert("RUST_LOG".to_string(), FLASH_LOG.to_string());
    env
}

fn flash_args(
    defmt: bool,
    port: Option<&str>,
    baud: Option<u32>,
    monitor: bool,
    interactive: bool,
    extra: &[String],
) -> Vec<String> {
    let mut args: Vec<String> = ["espflash", "flash", "--release"]
        .into_iter()
        .map(str::to_string)
        .collect();
    if let Some(port) = port {
        args.extend(["--port".to_string(), port.to_string()]);
    }
    if let Some(baud) = baud {
        args.extend(["--baud".to_string(), baud.to_string()]);
    }
    if monitor {
        args.push("--monitor".to_string());
        if defmt {
            args.extend(["--log-format".to_string(), "defmt".to_string()]);
        }
    }
    if !interactive {
        args.push("--non-interactive".to_string());
    }
    args.extend(extra.iter().cloned());
    args
}

pub fn flash(
    project: &Project,
    port: Option<&str>,
    baud: Option<u32>,
    monitor: bool,
    interactive: bool,
    extra: &[String],
    sink: Sink,
) -> Result<(), Error> {
    tools::ensure(&[Tool::CargoEspflash, Tool::Espflash])?;
    let args = flash_args(project.defmt, port, baud, monitor, interactive, extra);
    run_cargo(project, &args, "cargo espflash flash", sink)
}

pub fn flash_logged(
    project: &Project,
    port: &str,
    baud: Option<u32>,
    extra: &[String],
    line: &mut dyn FnMut(String),
) -> Result<(), Error> {
    tools::ensure(&[Tool::CargoEspflash, Tool::Espflash])?;
    let args = flash_args(project.defmt, Some(port), baud, false, false, extra);
    let env = logged(prepare(project)?);
    run_cargo_in(
        project,
        &env,
        &args,
        "cargo espflash flash",
        Sink::Lines(line),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const C6_CARGO: &str = include_str!("../../../tests/fixtures/Cargo-c6.toml");
    const C6_DEFMT_CARGO: &str = include_str!("../../../tests/fixtures/Cargo-c6-defmt.toml");
    const C6_CONFIG: &str = include_str!("../../../tests/fixtures/cargo-config-c6.toml");
    const S3_CONFIG: &str = include_str!("../../../tests/fixtures/cargo-config-s3.toml");
    const C6_TOOLCHAIN: &str = include_str!("../../../tests/fixtures/rust-toolchain-c6.toml");
    const S3_TOOLCHAIN: &str = include_str!("../../../tests/fixtures/rust-toolchain-s3.toml");

    #[test]
    fn toolchain_channel_survives_padding_comments_and_quotes() {
        assert_eq!(parse_channel(C6_TOOLCHAIN).as_deref(), Some("stable"));
        assert_eq!(parse_channel(S3_TOOLCHAIN).as_deref(), Some("esp"));
        assert_eq!(
            parse_channel("[toolchain]\nchannel = 'nightly' # pinned\n").as_deref(),
            Some("nightly")
        );
        assert_eq!(parse_channel("[toolchain]\n"), None);
        assert_eq!(parse_channel("[other]\nchannel = \"esp\"\n"), None);
    }

    #[test]
    fn build_target_is_read_from_the_build_section_only() {
        assert_eq!(
            parse_build_target(C6_CONFIG).as_deref(),
            Some("riscv32imac-unknown-none-elf")
        );
        assert_eq!(
            parse_build_target(S3_CONFIG).as_deref(),
            Some("xtensa-esp32s3-none-elf")
        );
        assert_eq!(
            parse_build_target("[target.riscv32imac-unknown-none-elf]\nrunner = \"x\"\n"),
            None
        );
    }

    #[test]
    fn bin_name_prefers_the_bin_table() {
        assert_eq!(parse_bin_name(C6_CARGO).as_deref(), Some("c6demo"));
        assert_eq!(
            parse_bin_name("[package]\nname = \"pkg\"\n").as_deref(),
            Some("pkg")
        );
        assert_eq!(
            parse_bin_name("[package]\nname = \"pkg\"\n\n[[bin]]\nname = \"firmware\"\n")
                .as_deref(),
            Some("firmware")
        );
        assert_eq!(parse_bin_name("[dependencies]\n"), None);
    }

    #[test]
    fn chip_comes_from_the_target_or_the_esp_hal_feature() {
        assert_eq!(
            parse_chip(C6_CARGO, "riscv32imac-unknown-none-elf").map(|c| c.id),
            Some("esp32c6")
        );
        assert_eq!(
            parse_chip("", "xtensa-esp32s3-none-elf").map(|c| c.id),
            Some("esp32s3")
        );
        assert_eq!(parse_chip("", "riscv32imac-unknown-none-elf"), None);
        assert_eq!(
            parse_chip(
                "features = [\"esp32c6\", \"esp32h2\"]",
                "riscv32imac-unknown-none-elf"
            ),
            None
        );
        assert_eq!(parse_chip(C6_CARGO, "thumbv7em-none-eabi"), None);
    }

    #[test]
    fn defmt_is_a_dependency_not_a_feature() {
        assert!(parse_defmt(C6_DEFMT_CARGO));
        assert!(!parse_defmt(C6_CARGO));
        assert!(!parse_defmt(
            "[dependencies]\nesp-hal = { version = \"1\", features = [\"defmt\"] }\n"
        ));
        assert!(parse_defmt(
            "[dependencies]\ndefmt = { version = \"1.0\" }\n"
        ));
        assert!(!parse_defmt("[dev-dependencies]\ndefmt = \"1.0\"\n"));
    }

    #[test]
    fn a_logged_flash_asks_espflash_for_its_connection_log_and_keeps_the_rest() {
        let base: exec::EnvMap = [
            ("PATH".to_string(), "/bin".to_string()),
            ("RUST_LOG".to_string(), "trace".to_string()),
        ]
        .into();
        let env = logged(&base);
        assert_eq!(
            env.get("RUST_LOG").map(String::as_str),
            Some("info,espflash::connection=debug")
        );
        assert_eq!(env.get("PATH").map(String::as_str), Some("/bin"));
        assert_eq!(base.get("RUST_LOG").map(String::as_str), Some("trace"));
    }

    #[test]
    fn flash_args_spell_the_flags_and_keep_extras_last() {
        assert_eq!(
            flash_args(
                true,
                Some("/dev/x"),
                Some(460_800),
                true,
                false,
                &["--erase-parts".to_string(), "otadata".to_string()]
            ),
            [
                "espflash",
                "flash",
                "--release",
                "--port",
                "/dev/x",
                "--baud",
                "460800",
                "--monitor",
                "--log-format",
                "defmt",
                "--non-interactive",
                "--erase-parts",
                "otadata",
            ]
        );
        assert_eq!(
            flash_args(true, None, None, false, true, &[]),
            ["espflash", "flash", "--release"]
        );
    }

    #[test]
    fn a_failed_build_reports_its_error_and_warning() {
        let messages: Vec<Message> =
            include_str!("../../../tests/fixtures/cargo-build-c6-error.jsonl")
                .lines()
                .map(parse_message)
                .collect();
        let diagnostics: Vec<&Diagnostic> = messages
            .iter()
            .filter_map(|m| match m {
                Message::Diagnostic(d) => Some(d),
                _ => None,
            })
            .collect();
        assert_eq!(diagnostics.len(), 3);
        let warning = diagnostics[0];
        assert_eq!(warning.level, "warning");
        assert_eq!(warning.code.as_deref(), Some("unused_parens"));
        assert_eq!(warning.file.as_deref(), Some("src/bin/main.rs"));
        assert_eq!((warning.line, warning.column), (Some(14), Some(22)));
        let error = diagnostics[1];
        assert_eq!(error.level, "error");
        assert_eq!(error.code.as_deref(), Some("E0308"));
        assert_eq!(error.message, "mismatched types");
        assert_eq!((error.line, error.column), (Some(16), Some(26)));
        assert!(error.rendered.as_deref().unwrap().contains("\u{1b}["));
        assert_eq!(diagnostics[2].level, "failure-note");
        assert_eq!(diagnostics[2].file, None);
        assert!(!messages
            .iter()
            .any(|m| matches!(m, Message::Executable { name, .. } if name == "broken")));
    }

    #[test]
    fn a_good_build_names_its_binary() {
        let executables: Vec<Message> =
            include_str!("../../../tests/fixtures/cargo-build-c6-ok.jsonl")
                .lines()
                .map(parse_message)
                .filter(|m| matches!(m, Message::Executable { .. }))
                .collect();
        assert_eq!(
            executables,
            [Message::Executable {
                name: "sig".to_string(),
                path: PathBuf::from(
                    "/private/tmp/espx-b/sig/target/riscv32imac-unknown-none-elf/release/sig"
                ),
            }]
        );
        assert_eq!(
            parse_message("   Compiling sig v0.1.0"),
            Message::Text("   Compiling sig v0.1.0".to_string())
        );
        assert_eq!(
            parse_message(r#"{"reason":"build-finished","success":true}"#),
            Message::Other
        );
        assert_eq!(
            build_args(false, &["--features".to_string(), "wifi".to_string()]),
            [
                "build",
                "--release",
                "--message-format=json",
                "--features",
                "wifi"
            ]
        );
        assert_eq!(
            build_args(true, &[])[2],
            "--message-format=json-diagnostic-rendered-ansi"
        );
    }

    #[test]
    fn open_reads_a_generated_project() {
        let dir = std::env::temp_dir().join(format!("espx-cargo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".cargo")).unwrap();
        assert!(matches!(Project::open(&dir), Err(Error::NotProject(_))));

        std::fs::write(dir.join("Cargo.toml"), C6_CARGO).unwrap();
        std::fs::write(dir.join("rust-toolchain.toml"), C6_TOOLCHAIN).unwrap();
        std::fs::write(dir.join(".cargo/config.toml"), C6_CONFIG).unwrap();

        let project = Project::open(&dir).unwrap();
        assert_eq!(project.name, "c6demo");
        assert_eq!(project.channel.as_deref(), Some("stable"));
        assert_eq!(project.chip.map(|c| c.id), Some("esp32c6"));
        assert!(!project.wants_esp_toolchain());
        assert!(!project.defmt);
        assert_eq!(project.release_binary(), None);

        let bin = dir.join("target/riscv32imac-unknown-none-elf/release");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("c6demo"), b"elf").unwrap();
        assert_eq!(project.release_binary(), Some(bin.join("c6demo")));
        assert_eq!(project.describe(), "c6demo for the ESP32-C6");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
