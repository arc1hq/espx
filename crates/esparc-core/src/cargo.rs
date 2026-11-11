use crate::chips::{self, Chip};
use crate::env;
use crate::error::Error;
use crate::exec::{self, Sink};
use crate::rustup;
use crate::tools::{self, Tool};
use schemars::JsonSchema;
use serde::Serialize;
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

fn run_cargo(project: &Project, args: &[String], what: &str, sink: Sink) -> Result<(), Error> {
    rustup::ensure()?;
    ensure_toolchain(project)?;
    let env = env::get()?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let status = exec::run("cargo", &args, Some(env), Some(&project.dir), sink)?;
    exec::check_status(status, what)
}

pub fn build(project: &Project, extra: &[String], sink: Sink) -> Result<(), Error> {
    let mut args = vec!["build".to_string(), "--release".to_string()];
    args.extend(extra.iter().cloned());
    run_cargo(project, &args, "cargo build", sink)
}

pub fn clean(project: &Project, sink: Sink) -> Result<(), Error> {
    run_cargo(project, &["clean".to_string()], "cargo clean", sink)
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
    fn open_reads_a_generated_project() {
        let dir = std::env::temp_dir().join(format!("esparc-cargo-test-{}", std::process::id()));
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
