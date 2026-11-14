use crate::board;
use crate::boards::{self, Board};
use crate::cargo::{toml_string, Project};
use crate::chips::Chip;
use crate::config::ProjectConfig;
use crate::deps::{self, Dependency, API_CRATES};
use crate::error::Error;
use crate::espflash::Port;
use schemars::JsonSchema;
use serde::Serialize;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const BOARD_MARK: &str = "Board: `";
const EXAMPLES: &str = "https://github.com/esp-rs/esp-hal";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Context {
    pub project: Project,
    pub chip: Option<&'static Chip>,
    pub board: Option<&'static Board>,
    pub bound: Option<String>,
    pub locked: bool,
    pub crates: Vec<Dependency>,
    pub hal_features: Vec<String>,
    pub binary: Option<PathBuf>,
    pub examples: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached: Option<Vec<Port>>,
}

impl Context {
    pub fn hal(&self) -> Option<&Dependency> {
        self.crates.iter().find(|dep| dep.name == "esp-hal")
    }
}

pub fn gather(dir: &Path, board: Option<&str>) -> Result<Context, Error> {
    let project = Project::open(dir)?;
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
    let locked = deps::read(&project);
    let crates = match &locked {
        Ok(deps) => deps.clone(),
        Err(_) => requirements(&manifest),
    };
    let board = match board {
        Some(id) => Some(boards::find(id)?),
        None => recorded_board(dir),
    };
    let examples = deps::hal(&project)
        .ok()
        .and_then(|hal| examples_url(&hal.version));
    let bound = ProjectConfig::load(dir)
        .ok()
        .and_then(|config| config.board_id().map(str::to_string));
    Ok(Context {
        chip: project.chip,
        board,
        bound,
        locked: locked.is_ok(),
        crates,
        hal_features: inline_list(
            &toml_string(&manifest, "dependencies", "esp-hal").unwrap_or_default(),
            "features",
        ),
        binary: project.release_binary(),
        examples,
        attached: None,
        project,
    })
}

pub fn examples_url(version: &str) -> Option<String> {
    let valid = !version.is_empty()
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-+".contains(&byte));
    valid.then(|| format!("{EXAMPLES}/tree/esp-hal-v{version}/examples"))
}

pub fn attached() -> Vec<Port> {
    board::ports(false).unwrap_or_default()
}

pub fn recorded_board(dir: &Path) -> Option<&'static Board> {
    ["AGENTS.md", "README.md"].iter().find_map(|name| {
        let text = std::fs::read_to_string(dir.join(name)).ok()?;
        parse_board(&text).and_then(|id| boards::find(&id).ok())
    })
}

pub fn parse_board(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = &line[line.find(BOARD_MARK)? + BOARD_MARK.len()..];
        Some(rest[..rest.find('`')?].to_string())
    })
}

pub fn requirements(manifest: &str) -> Vec<Dependency> {
    let mut crates: Vec<Dependency> = API_CRATES
        .iter()
        .filter_map(|name| {
            let raw = toml_string(manifest, "dependencies", name)?;
            let version = if raw.trim_start().starts_with('{') {
                inline_string(&raw, "version")?
            } else {
                raw
            };
            Some(Dependency {
                name: (*name).to_string(),
                version,
                source: None,
            })
        })
        .collect();
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    crates
}

fn inline_string(table: &str, key: &str) -> Option<String> {
    let start = table.find(&format!("{key} "))?;
    let rest = table[start + key.len()..].trim_start().strip_prefix('=')?;
    let rest = rest.trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let value = &rest[1..];
    Some(value[..value.find(quote)?].to_string())
}

fn inline_list(table: &str, key: &str) -> Vec<String> {
    let Some(start) = table.find(&format!("{key} ")) else {
        return Vec::new();
    };
    let rest = &table[start..];
    let (Some(open), Some(close)) = (rest.find('['), rest.find(']')) else {
        return Vec::new();
    };
    rest.get(open + 1..close)
        .unwrap_or_default()
        .split(',')
        .map(|item| item.trim().trim_matches(|c| c == '"' || c == '\''))
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn markdown(context: &Context) -> String {
    let mut text = String::new();
    let project = &context.project;
    let chip = context.chip.map_or("an ESP32", |chip| chip.name);
    let _ = writeln!(text, "# {}\n", project.name);
    let _ = writeln!(
        text,
        "Bare-metal Rust firmware (esp-hal, `no_std`) for the {chip}, built and flashed with espx.\n"
    );
    text.push_str(LOOP);
    target_section(context, &mut text);
    examples_section(context, &mut text);
    if let Some(ports) = &context.attached {
        attached_section(ports, &mut text);
    }
    text
}

fn target_section(context: &Context, text: &mut String) {
    let project = &context.project;
    text.push_str("\n## Target\n\n");
    if let Some(chip) = context.chip {
        let _ = writeln!(
            text,
            "- Chip: {} (`{}`), target `{}`, toolchain `{}`",
            chip.name,
            chip.id,
            chip.rust_target,
            project.channel.as_deref().unwrap_or("stable")
        );
    }
    match context.board {
        Some(board) => {
            let _ = writeln!(text, "- {BOARD_MARK}{}` ({})", board.id, board.name);
            let led = board.led.map_or_else(
                || format!("no user LED ({})", board.led_kind),
                |pin| format!("LED on GPIO{pin} ({})", board.led_kind),
            );
            let _ = writeln!(
                text,
                "- Pins: {led}, button on GPIO{}, UART TX GPIO{} / RX GPIO{}",
                board.button, board.uart_tx, board.uart_rx
            );
            let _ = writeln!(text, "- Board documentation: {}", board.link);
        }
        None => text.push_str(
            "- Board: not recorded. Check the pins against your board's documentation before driving a GPIO; `espx boards` lists the boards espx knows.\n",
        ),
    }
    match &context.bound {
        Some(id) => {
            let _ = writeln!(
                text,
                "- Bound board: `{id}` (espx.toml `[board] id`); agents may flash and reset it"
            );
        }
        None => text.push_str("- Bound board: none. Agents may only flash, reset or erase a board that espx.toml binds with `[board] id`.\n"),
    }
    if let Some(hal) = context.hal() {
        let pinned = if context.locked {
            "resolved in Cargo.lock"
        } else {
            "requirement from Cargo.toml; build once to pin it in Cargo.lock"
        };
        let _ = writeln!(text, "- esp-hal {} ({pinned})", hal.version);
    }
    if !context.hal_features.is_empty() {
        let _ = writeln!(
            text,
            "- esp-hal features: {}",
            context.hal_features.join(", ")
        );
    }
    let others: Vec<String> = context
        .crates
        .iter()
        .filter(|dep| dep.name != "esp-hal")
        .map(|dep| format!("{} {}", dep.name, dep.version))
        .collect();
    if !others.is_empty() {
        let _ = writeln!(text, "- Other esp-rs crates: {}", others.join(", "));
    }
    if project.defmt {
        text.push_str("- Logging: defmt over esp-println; espx decodes the frames against the release binary.\n");
    }
    if let Some(binary) = &context.binary {
        let _ = writeln!(text, "- Release binary: `{}`", binary.display());
    }
}

fn examples_section(context: &Context, text: &mut String) {
    text.push_str("\n## Examples\n\n");
    text.push_str("Take esp-hal usage from the examples of the exact esp-hal release this project resolves, never from memory or from another version: the API changes between releases. ");
    match &context.examples {
        Some(url) => {
            let _ = writeln!(text, "They are at {url}; keep to the ones that support this chip.");
        }
        None => text.push_str("Their link appears here once Cargo.lock pins esp-hal from crates.io, so build first.\n"),
    }
}

fn attached_section(ports: &[Port], text: &mut String) {
    text.push_str("\n## Attached\n\n");
    if ports.is_empty() {
        text.push_str("No dev board is attached.\n");
    }
    for port in ports {
        let usb = port
            .usb
            .as_ref()
            .map(|usb| format!(", {}", usb.describe()))
            .unwrap_or_default();
        let known = port
            .board_id
            .as_deref()
            .map(|id| format!(", looks like {id}"))
            .unwrap_or_default();
        let _ = writeln!(text, "- `{}`{usb}{known}", port.path);
    }
}

const LOOP: &str = "## The espx loop\n\n\
Work in this loop and let espx run the tools. Each step is an `espx mcp` tool, with the same step on the command line in brackets.\n\n\
1. `build` (`espx build`): compiles with `--release`; compiler errors come back with file, line and the rendered message.\n\
2. `flash` (`espx flash`): writes the release binary and resets the board. `run` (`espx run --until <re> --timeout 30s`) is build, flash and monitor in one step.\n\
3. `monitor_start` then `monitor_read` with `until` and `wait_s` (`espx monitor --until <re> --timeout 30s`): read what the firmware logs. `since: \"boot\"` shows the current boot only.\n\
4. A panic or exception comes back with its backtrace symbolized and the source lines around each frame in this project.\n\
5. Fix the code and go round again. `context` shows these facts plus what is attached now.\n\n\
Long steps return `{job, state: \"running\"}` after `wait_s` seconds; continue with `job_wait`. Never ask a person to press a button unless a tool returns `needs_human`.\n";

#[cfg(test)]
mod tests {
    use super::*;

    const C6_CARGO: &str = include_str!("../../../tests/fixtures/Cargo-c6.toml");
    const C6_CONFIG: &str = include_str!("../../../tests/fixtures/cargo-config-c6.toml");
    const C6_TOOLCHAIN: &str = include_str!("../../../tests/fixtures/rust-toolchain-c6.toml");

    #[test]
    fn unlocked_projects_report_the_cargo_toml_requirements() {
        let crates = requirements(C6_CARGO);
        let names: Vec<(&str, &str)> = crates
            .iter()
            .map(|dep| (dep.name.as_str(), dep.version.as_str()))
            .collect();
        assert_eq!(names, [("esp-hal", "~1.1.0"), ("esp-println", "0.17.0")]);
        let raw = toml_string(C6_CARGO, "dependencies", "esp-hal").unwrap();
        assert_eq!(inline_list(&raw, "features"), ["esp32c6", "log-04"]);
        assert_eq!(
            inline_string("{ version = '2' }", "version").as_deref(),
            Some("2")
        );
        assert!(inline_list("\"1.0\"", "features").is_empty());
    }

    #[test]
    fn the_examples_link_names_the_exact_release_tag() {
        assert_eq!(
            examples_url("1.0.0-rc.1").as_deref(),
            Some("https://github.com/esp-rs/esp-hal/tree/esp-hal-v1.0.0-rc.1/examples")
        );
        assert_eq!(examples_url(""), None);
        assert_eq!(examples_url("1.0/../x"), None);
    }

    #[test]
    fn the_board_line_round_trips_through_the_markdown() {
        assert_eq!(
            parse_board("x\n- Board: `xiao-esp32c6` (Seeed)\n").as_deref(),
            Some("xiao-esp32c6")
        );
        assert_eq!(parse_board("Board: none"), None);

        let dir = std::env::temp_dir().join(format!("espx-context-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".cargo")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), C6_CARGO).unwrap();
        std::fs::write(dir.join("rust-toolchain.toml"), C6_TOOLCHAIN).unwrap();
        std::fs::write(dir.join(".cargo/config.toml"), C6_CONFIG).unwrap();

        let context = gather(&dir, Some("xiao-esp32c6")).unwrap();
        assert!(!context.locked);
        assert_eq!(context.chip.map(|chip| chip.id), Some("esp32c6"));
        assert_eq!(
            context.hal().map(|hal| hal.version.as_str()),
            Some("~1.1.0")
        );
        let text = markdown(&context);
        assert!(text.starts_with("# c6demo\n"));
        assert!(text.contains("LED on GPIO15 (active-low)"));
        assert!(text.contains("esp-hal ~1.1.0"));
        assert!(text.contains("`monitor_read`"));
        assert!(text.contains("Bound board: none"));
        assert!(!text.contains("## Attached"));
        assert_eq!(context.examples, None);
        assert!(text.contains("so build first"));

        std::fs::write(dir.join("AGENTS.md"), &text).unwrap();
        std::fs::write(
            dir.join("espx.toml"),
            "[board]\nid = \"58:8C:81:53:AD:2C\"\n",
        )
        .unwrap();
        let again = gather(&dir, None).unwrap();
        assert_eq!(again.board.map(|board| board.id), Some("xiao-esp32c6"));
        assert_eq!(again.bound.as_deref(), Some("58:8C:81:53:AD:2C"));
        assert!(markdown(&again).contains("Bound board: `58:8C:81:53:AD:2C`"));
        assert!(gather(&dir, Some("no-such-board")).is_err());

        std::fs::write(
            dir.join("Cargo.lock"),
            "[[package]]\nname = \"esp-hal\"\nversion = \"1.1.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        )
        .unwrap();
        let again = gather(&dir, None).unwrap();
        let url = "https://github.com/esp-rs/esp-hal/tree/esp-hal-v1.1.0/examples";
        assert_eq!(again.examples.as_deref(), Some(url));
        assert!(markdown(&again).contains(url));

        let live = Context {
            attached: Some(Vec::new()),
            ..again
        };
        assert!(markdown(&live).contains("No dev board is attached."));
        let value = serde_json::to_value(&live).unwrap();
        assert_eq!(value["board"]["id"], "xiao-esp32c6");
        assert_eq!(value["crates"][0]["name"], "esp-hal");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
