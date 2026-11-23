use espx_core::audit::{Entry, Outcome, Tail};
use espx_core::board::{self, BoardId};
use espx_core::boards;
use espx_core::boot::BootReason;
use espx_core::cargo::Project;
use espx_core::chips;
use espx_core::config::{self, Action, AgentConfig, AgentPolicy, Names, ProjectConfig};
use espx_core::context;
use espx_core::doctor::{Check, Status};
use espx_core::espflash::{Port, PortProblem, Usb};
use espx_core::event::{self, Event};
use espx_core::hub::Hub;
use espx_core::paths;
use espx_core::recover::HumanAction;
use espx_core::setup::Progress;
use espx_core::Error;
use gpui::SharedString;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf, MAIN_SEPARATOR};
use std::time::{Duration, SystemTime};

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
    pub chip: Option<&'static str>,
    pub holder: Option<String>,
    pub boot: Option<Boot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bound {
    pub board: String,
    pub model: Option<&'static str>,
    pub chip: Option<&'static str>,
}

impl Bound {
    fn names(&self, id: &str, name: Option<&str>, path: Option<&str>) -> bool {
        self.board.eq_ignore_ascii_case(id)
            || Some(self.board.as_str()) == name
            || Some(self.board.as_str()) == path
    }
}

fn bound_to<'a>(
    bound: &'a [Bound],
    id: &str,
    name: Option<&str>,
    path: Option<&str>,
) -> Option<&'a Bound> {
    bound.iter().find(|known| known.names(id, name, path))
}

fn catalog(port: &Port) -> Option<&'static boards::Board> {
    port.board_id
        .as_deref()
        .and_then(|known| boards::find(known).ok())
        .or_else(|| port.usb.as_ref().and_then(boards::identify))
}

impl Board {
    fn of(port: Port, names: &Names, hub: &Hub, bound: &[Bound]) -> Board {
        let id = config::board_id(&port);
        let name = names.name_of(&id).map(str::to_string);
        let project = bound_to(bound, &id, name.as_deref(), Some(&port.path));
        let model = catalog(&port)
            .map(|known| known.name)
            .or_else(|| project.and_then(|project| project.model));
        let key = BoardId(id.clone());
        let boot = hub.last_boot(&key).and_then(|item| match item.event {
            Event::Boot { reason, .. } => Some(Boot {
                reason,
                at: item.ts,
            }),
            _ => None,
        });
        Board {
            name,
            chip: project.and_then(|project| project.chip),
            holder: hub.holder(&key),
            boot,
            id,
            port,
            model,
        }
    }

    pub fn driver_warning(&self) -> Option<&'static str> {
        self.port.warning.as_ref().map(|warning| match warning.problem {
            PortProblem::SystemDriver => "This board's USB serial chip is on the Mac's built-in driver, which corrupts large transfers, so flashing will most likely fail. Install WCH's driver for the chip and turn it on in System Settings, under General, Login Items & Extensions, Driver Extensions, or plug the cable into the board's other USB port, labelled USB.",
        })
    }

    pub fn driver_page(&self) -> Option<&str> {
        self.port
            .warning
            .as_ref()
            .map(|warning| warning.driver.as_str())
    }

    pub fn catalog(&self) -> Option<&'static boards::Board> {
        catalog(&self.port)
    }

    pub fn label(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.model.map(str::to_string))
            .or_else(|| self.chip.map(str::to_string))
            .unwrap_or_else(|| format!("Board on {}", self.short_path()))
    }

    pub fn path_in_label(&self) -> bool {
        self.name.is_none() && self.model.is_none() && self.chip.is_none()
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allow {
    pub project: PathBuf,
    pub action: Action,
    pub board: String,
}

#[derive(Clone, PartialEq)]
pub struct Activity {
    pub ts: u64,
    pub tool: SharedString,
    pub board: Option<SharedString>,
    pub args: Option<SharedString>,
    pub detail: Option<SharedString>,
    pub outcome: Outcome,
    pub when: SharedString,
    pub allow: Option<Allow>,
}

pub fn arguments(entry: &Entry) -> Option<String> {
    let parts: Vec<String> = entry
        .arguments()
        .into_iter()
        .map(|(key, value)| {
            let value = if Path::new(&value).is_absolute() {
                abbreviate(Path::new(&value))
            } else {
                value
            };
            if key.is_empty() {
                value
            } else {
                format!("{key} {value}")
            }
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub fn took(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", Duration::from_millis(ms).as_secs_f32())
    }
}

impl Activity {
    fn of(entry: &Entry, now: &Now, label: &dyn Fn(&str) -> String) -> Activity {
        let detail = match &entry.outcome {
            Outcome::Ok => None,
            Outcome::Denied(report) | Outcome::Failed(report) => Some(crate::wording::said(report)),
        };
        let allow = match (&entry.outcome, entry.denied, &entry.project, &entry.board) {
            (Outcome::Denied(_), Some(action), Some(project), Some(board)) => Some(Allow {
                project: PathBuf::from(project),
                action,
                board: board.clone(),
            }),
            _ => None,
        };
        Activity {
            ts: entry.ts,
            tool: entry.tool.clone().into(),
            board: entry.board.as_deref().map(|board| label(board).into()),
            args: arguments(entry).map(SharedString::from),
            detail: detail.map(SharedString::from),
            outcome: entry.outcome.clone(),
            when: format!(
                "{} · {} · {}",
                now.time_of(entry.ts),
                ago(entry.ts, now.ms),
                took(entry.ms)
            )
            .into(),
            allow,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ClientActivity {
    pub client: SharedString,
    pub calls: Vec<Activity>,
    pub last: SharedString,
}

pub fn by_client(
    entries: &[Entry],
    now: &Now,
    label: &dyn Fn(&str) -> String,
) -> Vec<ClientActivity> {
    let mut clients: Vec<ClientActivity> = Vec::new();
    for entry in entries.iter().rev() {
        let call = Activity::of(entry, now, label);
        match clients
            .iter_mut()
            .find(|known| known.client == entry.client.as_str())
        {
            Some(known) => known.calls.push(call),
            None => clients.push(ClientActivity {
                client: entry.client.clone().into(),
                last: ago(entry.ts, now.ms).into(),
                calls: vec![call],
            }),
        }
    }
    clients
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asker {
    Run(ProjectId),
    Agent(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub board: Option<String>,
    pub action: HumanAction,
    pub asker: Asker,
    pub since: u64,
}

impl Need {
    pub fn concerns(&self, board: &str) -> bool {
        self.board
            .as_deref()
            .is_none_or(|known| known.eq_ignore_ascii_case(board))
    }
}

const FLASHING: [&str; 2] = ["flash", "run"];

pub fn agent_needs(entries: &[Entry], after: u64) -> Vec<Need> {
    let mut needs: Vec<Need> = Vec::new();
    for entry in entries.iter().filter(|entry| entry.ts >= after) {
        let board = entry.board.as_deref();
        if let Some(human) = &entry.needs_human {
            needs.retain(|need| need.board.as_deref() != board);
            needs.push(Need {
                board: entry.board.clone(),
                action: human.action,
                asker: Asker::Agent(entry.client.clone()),
                since: entry.ts,
            });
        } else if let (Outcome::Ok, Some(board)) = (&entry.outcome, board) {
            let flashed = FLASHING.contains(&entry.tool.as_str());
            needs.retain(|need| {
                !(need.concerns(board) && (flashed || need.action == HumanAction::Replug))
            });
        }
    }
    needs
}

pub fn stamp(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir.join(config::PROJECT_FILE))
        .and_then(|metadata| metadata.modified())
        .ok()
}

pub fn newer(read: Option<SystemTime>, known: Option<SystemTime>) -> bool {
    match (read, known) {
        (Some(read), Some(known)) => read > known,
        (read, known) => read != known,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub stamp: Option<SystemTime>,
    pub config: Result<ProjectConfig, String>,
    pub policy: Result<AgentPolicy, String>,
}

#[derive(Default)]
pub struct Policies {
    configs: HashMap<PathBuf, (Option<SystemTime>, Result<ProjectConfig, String>)>,
}

impl Policies {
    pub fn read(
        &mut self,
        dirs: &HashSet<PathBuf>,
        names: &Result<Names, String>,
    ) -> HashMap<PathBuf, Reading> {
        self.configs.retain(|dir, _| dirs.contains(dir));
        dirs.iter()
            .map(|dir| {
                let stamp = stamp(dir);
                let (known, config) = self.configs.entry(dir.clone()).or_insert_with(|| {
                    (
                        stamp,
                        ProjectConfig::load(dir).map_err(|error| crate::wording::error(&error)),
                    )
                });
                if *known != stamp {
                    *known = stamp;
                    *config =
                        ProjectConfig::load(dir).map_err(|error| crate::wording::error(&error));
                }
                let policy = match (&*config, names) {
                    (Ok(config), Ok(names)) => Ok(AgentPolicy::new(config, names)),
                    (Err(error), _) | (_, Err(error)) => Err(error.clone()),
                };
                let reading = Reading {
                    stamp,
                    config: config.clone(),
                    policy,
                };
                (dir.clone(), reading)
            })
            .collect()
    }
}

pub struct Readers {
    pub log: Tail,
    pub policies: Policies,
    pub labels: HashMap<String, String>,
}

impl Readers {
    pub fn new(activity: usize) -> Readers {
        Readers {
            log: Tail::new(activity),
            policies: Policies::default(),
            labels: HashMap::new(),
        }
    }
}

#[derive(Default, PartialEq)]
pub struct Live {
    pub boards: Vec<Board>,
    pub activity: Vec<Entry>,
    pub clients: Vec<ClientActivity>,
    pub policies: HashMap<PathBuf, Reading>,
    pub labels: HashMap<String, String>,
    pub problems: Vec<String>,
}

impl Live {
    pub fn read(
        all: bool,
        hub: &Hub,
        readers: &mut Readers,
        projects: &[PathBuf],
        bound: &[Bound],
    ) -> Live {
        let mut problems = Vec::new();
        let loaded = Names::load().map_err(|error| crate::wording::error(&error));
        if let Err(error) = &loaded {
            problems.push(error.clone());
        }
        let names = loaded.clone().unwrap_or_default();
        let log = &mut readers.log;
        let boards: Vec<Board> = board::ports(all)
            .unwrap_or_else(|error| {
                problems.push(crate::wording::error(&error));
                Vec::new()
            })
            .into_iter()
            .map(|port| Board::of(port, &names, hub, bound))
            .collect();
        if let Err(error) = log.poll() {
            problems.push(crate::wording::error(&error));
        }
        let activity: Vec<Entry> = log.entries().iter().cloned().collect();
        let remembered = &mut readers.labels;
        for board in &boards {
            remembered.insert(board.id.to_ascii_lowercase(), board.label());
        }
        let mut ids: Vec<String> = remembered.keys().cloned().collect();
        ids.extend(activity.iter().filter_map(|entry| entry.board.clone()));
        ids.extend(bound.iter().map(|known| known.board.clone()));
        let labels: HashMap<String, String> = ids
            .iter()
            .map(|id| {
                let key = id.to_ascii_lowercase();
                let attached = boards
                    .iter()
                    .find(|board| board.id.eq_ignore_ascii_case(id));
                let label = attached
                    .map(Board::label)
                    .or_else(|| names.name_of(id).map(str::to_string))
                    .or_else(|| remembered.get(&key).cloned())
                    .or_else(|| {
                        bound_to(bound, id, None, None)
                            .and_then(|known| known.model.or(known.chip))
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| id.clone());
                (key, label)
            })
            .collect();
        let label = |id: &str| {
            labels
                .get(&id.to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| id.to_string())
        };
        let clients = by_client(&activity, &Now::system(), &label);
        let mut dirs: HashSet<PathBuf> = projects.iter().cloned().collect();
        dirs.extend(
            activity
                .iter()
                .filter(|entry| entry.denied.is_some())
                .filter_map(|entry| entry.project.as_deref().map(PathBuf::from)),
        );
        let policies = readers.policies.read(&dirs, &loaded);
        Live {
            boards,
            activity,
            clients,
            policies,
            labels,
            problems,
        }
    }

    pub fn board(&self, id: &str) -> Option<&Board> {
        self.boards
            .iter()
            .find(|board| board.id.eq_ignore_ascii_case(id))
    }

    pub fn label(&self, id: &str) -> String {
        self.board(id)
            .map(Board::label)
            .or_else(|| self.labels.get(&id.to_ascii_lowercase()).cloned())
            .unwrap_or_else(|| id.to_string())
    }
}

pub struct Toolchain {
    pub checks: Vec<Check>,
}

pub fn is_probe(check: &Check) -> bool {
    check.name == espx_core::tools::Tool::ProbeRs.name()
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

    pub fn xtensa_missing(&self) -> bool {
        self.checks
            .iter()
            .any(|check| check.optional && !is_probe(check) && check.status == Status::Missing)
    }

    pub fn probe_missing(&self) -> bool {
        self.checks
            .iter()
            .any(|check| is_probe(check) && check.status == Status::Missing)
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
    pub catalog: Option<&'static boards::Board>,
    pub config: Result<ProjectConfig, String>,
    pub policy: Result<AgentPolicy, String>,
    pub stamp: Option<SystemTime>,
}

impl Opened {
    pub fn open(id: ProjectId, dir: &Path) -> Result<Opened, Error> {
        let project = Project::open(dir)?;
        Ok(Opened {
            id,
            catalog: context::recorded_board(dir),
            stamp: stamp(dir),
            config: ProjectConfig::load(dir).map_err(|error| crate::wording::error(&error)),
            policy: AgentPolicy::load(Some(dir)).map_err(|error| crate::wording::error(&error)),
            project,
        })
    }

    pub fn reload(&mut self, read: &Reading) {
        self.config.clone_from(&read.config);
        self.policy.clone_from(&read.policy);
        self.stamp = read.stamp;
    }

    pub fn agent(&self) -> Option<AgentConfig> {
        self.config.as_ref().ok().map(ProjectConfig::agent_config)
    }

    pub fn bound(&self) -> Option<&str> {
        self.config.as_ref().ok().and_then(ProjectConfig::board_id)
    }

    pub fn binds(&self, board: &Board) -> bool {
        self.bound().is_some_and(|bound| {
            bound.eq_ignore_ascii_case(&board.id)
                || board.name.as_deref() == Some(bound)
                || bound == board.port.path
        })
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
        Some(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn zoned(ts: u64, zone: &TimeZone) -> Option<Zoned> {
    let ms = i64::try_from(ts).ok()?;
    Some(Timestamp::from_millisecond(ms).ok()?.to_zoned(zone.clone()))
}

pub fn clock(ts: u64, zone: &TimeZone) -> String {
    zoned(ts, zone).map_or_else(
        || "--:--:--.-".to_string(),
        |at| {
            format!(
                "{:02}:{:02}:{:02}.{}",
                at.hour(),
                at.minute(),
                at.second(),
                at.millisecond() / 100
            )
        },
    )
}

pub struct Now {
    pub ms: u64,
    zone: TimeZone,
    today: Option<Date>,
}

impl Now {
    pub fn system() -> Now {
        Now::at(event::now_ms(), TimeZone::system())
    }

    pub fn at(ms: u64, zone: TimeZone) -> Now {
        let today = zoned(ms, &zone).map(|at| at.date());
        Now { ms, zone, today }
    }

    pub fn time_of(&self, ts: u64) -> String {
        match zoned(ts, &self.zone) {
            Some(at) if Some(at.date()) == self.today => at.strftime("%H:%M:%S").to_string(),
            Some(at) => at.strftime("%b %-d %H:%M").to_string(),
            None => String::new(),
        }
    }

    fn days_ago(&self, at: &Zoned) -> Option<i32> {
        let today = self.today?;
        today.since(at.date()).ok().map(|span| span.get_days())
    }

    pub fn day(&self, ts: u64) -> String {
        let Some(at) = zoned(ts, &self.zone) else {
            return String::new();
        };
        let same_year = self.today.is_some_and(|today| today.year() == at.year());
        match self.days_ago(&at) {
            Some(0) => "Today".to_string(),
            Some(1) => "Yesterday".to_string(),
            Some(2..=6) => at.strftime("%A").to_string(),
            _ if same_year => at.strftime("%b %-d").to_string(),
            _ => at.strftime("%b %-d, %Y").to_string(),
        }
    }

    pub fn hour_of(&self, ts: u64) -> String {
        zoned(ts, &self.zone).map_or_else(String::new, |at| at.strftime("%H:%M").to_string())
    }

    pub fn day_and_time(&self, ts: u64) -> String {
        let Some(at) = zoned(ts, &self.zone) else {
            return String::new();
        };
        let hour = at.strftime("%H:%M");
        match self.days_ago(&at) {
            Some(0) => format!("today at {hour}"),
            Some(1) => format!("yesterday at {hour}"),
            _ => format!("{} at {hour}", self.day(ts)),
        }
    }
}

pub fn length(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0 => "under a second".to_string(),
        1..60 => format!("{seconds} s"),
        60..3600 => match seconds % 60 {
            0 => format!("{} min", seconds / 60),
            rest => format!("{} min {rest} s", seconds / 60),
        },
        _ => match (seconds % 3600) / 60 {
            0 => format!("{} h", seconds / 3600),
            rest => format!("{} h {rest} min", seconds / 3600),
        },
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
    use super::{agent_needs, clock, length, missing_summary, newer, Asker, Now, Policies};
    use espx_core::audit::{self, Entry};
    use espx_core::config::{Action, Names};
    use espx_core::recover::{HumanAction, NeedsHuman};
    use jiff::tz::TimeZone;
    use std::collections::HashSet;
    use std::time::{Duration, SystemTime};

    const BOARD: &str = "58:8C:81:53:AD:2C";

    fn call(ts: u64, tool: &str, ok: bool, needs: Option<HumanAction>) -> Entry {
        let outcome = if ok {
            r#""outcome":"ok""#.to_string()
        } else {
            r#""outcome":"failed","detail":{"code":"command_failed","message":"failed"}"#
                .to_string()
        };
        let needs = needs.map_or_else(String::new, |action| {
            format!(r#","needs_human":{}"#, needs_json(&NeedsHuman::new(action)))
        });
        let line = format!(
            r#"{{"ts":{ts},"client":"claude-code","tool":"{tool}","args":{{}},"board":"{BOARD}",{outcome}{needs},"ms":1}}"#
        );
        audit::parse(&line, None).remove(0)
    }

    fn needs_json(needs: &NeedsHuman) -> String {
        let action = match needs.action {
            HumanAction::DownloadMode => "download_mode",
            HumanAction::Replug => "replug",
        };
        format!(r#"{{"action":"{action}","message":"{}"}}"#, needs.message)
    }

    #[test]
    fn an_agents_flash_needs_a_person_until_a_flash_on_that_board_succeeds() {
        let needed = call(10, "flash", false, Some(HumanAction::DownloadMode));
        let needs = agent_needs(std::slice::from_ref(&needed), 0);
        assert_eq!(needs.len(), 1);
        assert_eq!(needs[0].action, HumanAction::DownloadMode);
        assert_eq!(needs[0].asker, Asker::Agent("claude-code".to_string()));
        assert!(agent_needs(std::slice::from_ref(&needed), 11).is_empty());
        let read = call(11, "monitor_read", true, None);
        assert_eq!(agent_needs(&[needed.clone(), read], 0).len(), 1);
        let flashed = call(12, "run", true, None);
        assert!(agent_needs(&[needed, flashed], 0).is_empty());
    }

    #[test]
    fn a_missing_board_is_cleared_by_any_call_that_reached_it() {
        let replug = call(10, "flash", false, Some(HumanAction::Replug));
        let reset = call(11, "reset", true, None);
        assert!(agent_needs(&[replug.clone(), reset], 0).is_empty());
        let again = call(12, "flash", false, Some(HumanAction::DownloadMode));
        let needs = agent_needs(&[replug, again], 0);
        assert_eq!(needs.len(), 1);
        assert_eq!(needs[0].since, 12);
    }

    #[test]
    fn a_hand_edit_of_espx_toml_is_read_again() {
        let dir = std::env::temp_dir().join(format!("espx-policies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("espx.toml");
        let write = |text: &str, seconds: u64| {
            std::fs::write(&file, text).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
                .unwrap();
        };
        write(&format!("[board]\nid = \"{BOARD}\"\n"), 10);
        let dirs: HashSet<_> = [dir.clone()].into_iter().collect();
        let names = Ok(Names::default());
        let mut policies = Policies::default();
        let first = policies.read(&dirs, &names).remove(&dir).unwrap();
        assert!(first.policy.as_ref().unwrap().allows(Action::Flash, BOARD));
        write(
            &format!("[board]\nid = \"{BOARD}\"\n\n[agent]\nflash = false\n"),
            20,
        );
        let second = policies.read(&dirs, &names).remove(&dir).unwrap();
        assert!(!second.policy.as_ref().unwrap().allows(Action::Flash, BOARD));
        assert!(newer(second.stamp, first.stamp));
        assert!(!newer(first.stamp, second.stamp));
        assert!(newer(None, second.stamp));
        write("[board\n", 30);
        let broken = policies.read(&dirs, &names).remove(&dir).unwrap();
        assert!(broken.config.is_err() && broken.policy.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(policies.read(&HashSet::new(), &names).is_empty());
    }

    #[test]
    fn times_of_day_are_read_in_the_time_zone() {
        let zone = TimeZone::get("Asia/Dhaka").unwrap();
        let ts = 1_762_997_007_456;
        assert_eq!(clock(ts, &zone), "07:23:27.4");
        assert_eq!(clock(ts, &TimeZone::UTC), "01:23:27.4");
        let now = Now::at(ts + 60_000, zone.clone());
        assert_eq!(now.time_of(ts), "07:23:27");
        assert_eq!(now.time_of(ts - 86_400_000), "Nov 12 07:23");
        let day = 86_400_000;
        assert_eq!(now.day(ts), "Today");
        assert_eq!(now.day(ts - day), "Yesterday");
        assert_eq!(now.day(ts - 3 * day), "Monday");
        assert_eq!(now.day(ts - 30 * day), "Oct 14");
        assert_eq!(now.day(ts - 400 * day), "Oct 9, 2024");
        assert_eq!(now.day_and_time(ts), "today at 07:23");
        assert_eq!(now.day_and_time(ts - day), "yesterday at 07:23");
        assert_eq!(now.day_and_time(ts - 30 * day), "Oct 14 at 07:23");
        assert_eq!(now.hour_of(ts), "07:23");
    }

    #[test]
    fn lengths_read_in_the_largest_two_units() {
        assert_eq!(length(400), "under a second");
        assert_eq!(length(45_900), "45 s");
        assert_eq!(length(120_000), "2 min");
        assert_eq!(length(133_000), "2 min 13 s");
        assert_eq!(length(3_600_000), "1 h");
        assert_eq!(length(3_840_000), "1 h 4 min");
    }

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
