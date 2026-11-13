use espx_core::audit::{self, Entry, Outcome};
use espx_core::board::{self, BoardId};
use espx_core::boards;
use espx_core::boot::BootReason;
use espx_core::cargo::Project;
use espx_core::chips;
use espx_core::config::{self, AgentPolicy, Names, ProjectConfig};
use espx_core::doctor::{Check, Status};
use espx_core::espflash::{Port, Usb};
use espx_core::event::{self, Event};
use espx_core::hub::Hub;
use espx_core::paths;
use espx_core::setup::Progress;
use espx_core::Error;
use gpui::SharedString;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boot {
    pub reason: BootReason,
    pub at: u64,
}

#[derive(PartialEq)]
pub struct Board {
    pub id: String,
    pub port: Port,
    pub name: Option<String>,
    pub model: Option<&'static str>,
    pub holder: Option<String>,
    pub boot: Option<Boot>,
}

fn catalog(port: &Port) -> Option<&'static boards::Board> {
    port.board_id
        .as_deref()
        .and_then(|known| boards::find(known).ok())
        .or_else(|| port.usb.as_ref().and_then(boards::identify))
}

impl Board {
    fn of(port: Port, names: &Names, hub: &Hub) -> Board {
        let id = config::board_id(&port);
        let model = catalog(&port).map(|known| known.name);
        let key = BoardId(id.clone());
        let boot = hub.last_boot(&key).and_then(|item| match item.event {
            Event::Boot { reason, .. } => Some(Boot {
                reason,
                at: item.ts,
            }),
            _ => None,
        });
        Board {
            name: names.name_of(&id).map(str::to_string),
            holder: hub.holder(&key),
            boot,
            id,
            port,
            model,
        }
    }

    pub fn catalog(&self) -> Option<&'static boards::Board> {
        catalog(&self.port)
    }

    pub fn label(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.model.map(str::to_string))
            .unwrap_or_else(|| format!("Board on {}", self.short_path()))
    }

    pub fn short_path(&self) -> &str {
        self.port
            .path
            .strip_prefix("/dev/cu.")
            .or_else(|| self.port.path.strip_prefix("/dev/"))
            .unwrap_or(&self.port.path)
    }

    pub fn interface(&self) -> String {
        self.port
            .usb
            .as_ref()
            .map_or_else(|| "serial port".to_string(), Usb::describe)
    }
}

#[derive(Clone, PartialEq)]
pub struct Activity {
    pub title: SharedString,
    pub detail: Option<SharedString>,
    pub outcome: Outcome,
    pub ago: SharedString,
}

impl Activity {
    fn of(entry: &Entry, now: u64) -> Activity {
        let detail = match &entry.outcome {
            Outcome::Ok => entry.board.as_ref().map(|board| format!("on {board}")),
            Outcome::Denied(report) | Outcome::Failed(report) => Some(report.message.clone()),
        };
        Activity {
            title: format!("{} · {}", entry.client, entry.tool).into(),
            detail: detail.map(SharedString::from),
            outcome: entry.outcome.clone(),
            ago: ago(entry.ts, now).into(),
        }
    }
}

#[derive(Default, PartialEq)]
pub struct Live {
    pub boards: Vec<Board>,
    pub activity: Vec<Entry>,
    pub recent: Vec<Activity>,
    pub problems: Vec<String>,
}

impl Live {
    pub fn read(all: bool, hub: &Hub) -> Live {
        let mut problems = Vec::new();
        let names = Names::load().unwrap_or_else(|error| {
            problems.push(error.to_string());
            Names::default()
        });
        let boards = board::ports(all)
            .unwrap_or_else(|error| {
                problems.push(error.to_string());
                Vec::new()
            })
            .into_iter()
            .map(|port| Board::of(port, &names, hub))
            .collect();
        let activity = audit::read(Some(50)).unwrap_or_else(|error| {
            problems.push(error.to_string());
            Vec::new()
        });
        let now = event::now_ms();
        let recent = activity
            .iter()
            .rev()
            .map(|entry| Activity::of(entry, now))
            .collect();
        Live {
            boards,
            activity,
            recent,
            problems,
        }
    }

    pub fn board(&self, id: &str) -> Option<&Board> {
        self.boards
            .iter()
            .find(|board| board.id.eq_ignore_ascii_case(id))
    }
}

pub struct Toolchain {
    pub checks: Vec<Check>,
}

impl Toolchain {
    pub fn missing(&self) -> Vec<&Check> {
        self.checks
            .iter()
            .filter(|check| !check.optional && check.status == Status::Missing)
            .collect()
    }

    pub fn outdated(&self) -> Vec<&Check> {
        self.checks
            .iter()
            .filter(|check| matches!(check.status, Status::Outdated { .. }))
            .collect()
    }

    pub fn ready(&self) -> bool {
        self.missing().is_empty()
    }

    pub fn has_xtensa(&self) -> bool {
        self.checks
            .iter()
            .any(|check| check.name == "esp toolchain" && check.status != Status::Missing)
    }

    pub fn has_rustup(&self) -> bool {
        self.checks
            .iter()
            .any(|check| check.name == "rustup" && check.status != Status::Missing)
    }

    pub fn missing_summary(&self) -> String {
        missing_summary(
            &self
                .missing()
                .iter()
                .map(|check| check.name.as_str())
                .collect::<Vec<_>>(),
        )
    }
}

fn is_target(name: &str) -> bool {
    chips::CHIPS.iter().any(|chip| chip.rust_target == name)
}

fn short_target(target: &str) -> &str {
    target.split_once('-').map_or(target, |(arch, _)| arch)
}

fn sentence(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn missing_summary(names: &[&str]) -> String {
    let (targets, tools): (Vec<&str>, Vec<&str>) =
        names.iter().copied().partition(|name| is_target(name));
    let mut parts = match tools.as_slice() {
        [] => Vec::new(),
        [_, _, _, ..] => vec![format!("{} tools", tools.len())],
        few => few.iter().map(ToString::to_string).collect(),
    };
    match targets.as_slice() {
        [] => {}
        [target] => parts.push(format!("the {} target", short_target(target))),
        _ => parts.push(format!("{} RISC-V targets", targets.len())),
    }
    if parts.is_empty() {
        "Nothing missing".to_string()
    } else {
        format!("Missing {}", sentence(&parts))
    }
}

pub enum Setup {
    Idle,
    Running(String),
    Failed(String),
}

pub fn step(progress: &Progress) -> String {
    match progress {
        Progress::ReadingManifest => "Reading the tool list".to_string(),
        Progress::ToolCurrent { tool, .. } => format!("{} is up to date", tool.name()),
        Progress::ToolDownloading { tool, version, .. } => {
            format!("Downloading {} {version}", tool.name())
        }
        Progress::ToolInstalled { tool, version, .. } => {
            format!("Installed {} {version}", tool.name())
        }
        Progress::RustSrcPresent | Progress::RustSrcAdded => "rust-src is installed".to_string(),
        Progress::RustSrcAdding => "Adding rust-src".to_string(),
        Progress::TargetsPresent(_) | Progress::TargetsAdded(_) => {
            "RISC-V targets are installed".to_string()
        }
        Progress::TargetsAdding(targets) => format!("Adding {}", targets.join(", ")),
        Progress::XtensaPresent | Progress::XtensaInstalled { .. } => {
            "Xtensa toolchain is installed".to_string()
        }
        Progress::XtensaInstalling => "Installing the Xtensa toolchain".to_string(),
        Progress::ShellLineAdded { .. } | Progress::ShellLineFailed { .. } => {
            "Updating the shell".to_string()
        }
        Progress::Ready { .. } => "Ready".to_string(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectId(pub u64);

pub struct Opened {
    pub id: ProjectId,
    pub project: Project,
    pub config: Result<ProjectConfig, String>,
    pub policy: Result<AgentPolicy, String>,
}

impl Opened {
    pub fn open(id: ProjectId, dir: &Path) -> Result<Opened, Error> {
        let project = Project::open(dir)?;
        Ok(Opened {
            id,
            config: ProjectConfig::load(dir).map_err(|error| error.to_string()),
            policy: AgentPolicy::load(Some(dir)).map_err(|error| error.to_string()),
            project,
        })
    }

    pub fn bound(&self) -> Option<&str> {
        self.config.as_ref().ok().and_then(ProjectConfig::board_id)
    }

    pub fn chip(&self) -> String {
        self.project
            .chip
            .map_or_else(|| "unknown chip".to_string(), |chip| chip.id.to_string())
    }
}

pub fn abbreviate(path: &Path) -> String {
    match paths::user_home().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

pub fn uptime(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

pub fn ago(ts: u64, now: u64) -> String {
    let seconds = now.saturating_sub(ts) / 1000;
    match seconds {
        0..60 => "just now".to_string(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::missing_summary;

    #[test]
    fn targets_are_counted_and_shortened() {
        assert_eq!(
            missing_summary(&[
                "riscv32imac-unknown-none-elf",
                "riscv32imc-unknown-none-elf"
            ]),
            "Missing 2 RISC-V targets"
        );
        assert_eq!(
            missing_summary(&["riscv32imac-unknown-none-elf"]),
            "Missing the riscv32imac target"
        );
    }

    #[test]
    fn a_few_tools_are_named_and_many_are_counted() {
        assert_eq!(missing_summary(&["espflash"]), "Missing espflash");
        assert_eq!(
            missing_summary(&["espflash", "riscv32imc-unknown-none-elf"]),
            "Missing espflash and the riscv32imc target"
        );
        assert_eq!(
            missing_summary(&[
                "espflash",
                "cargo-espflash",
                "esp-generate",
                "rust-src",
                "riscv32imac-unknown-none-elf",
                "riscv32imc-unknown-none-elf",
            ]),
            "Missing 4 tools and 2 RISC-V targets"
        );
        assert_eq!(
            missing_summary(&["espflash", "rust-src"]),
            "Missing espflash and rust-src"
        );
    }

    #[test]
    fn nothing_missing_says_so() {
        assert_eq!(missing_summary(&[]), "Nothing missing");
    }
}
