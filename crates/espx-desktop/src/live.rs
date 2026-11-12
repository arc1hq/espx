use espx_core::audit::{self, Entry};
use espx_core::board::{self, BoardId};
use espx_core::boards;
use espx_core::boot::BootReason;
use espx_core::cargo::Project;
use espx_core::config::{self, AgentPolicy, Names, ProjectConfig};
use espx_core::doctor::{Check, Status};
use espx_core::espflash::{Port, Usb};
use espx_core::event::Event;
use espx_core::hub::Hub;
use espx_core::setup::Progress;
use espx_core::Error;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boot {
    pub reason: BootReason,
    pub at: u64,
}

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

#[derive(Default)]
pub struct Live {
    pub boards: Vec<Board>,
    pub activity: Vec<Entry>,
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
        Live {
            boards,
            activity,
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
