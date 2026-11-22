mod memory;
mod recording;

pub use memory::{BoardRead, Built, Firmware};
pub use recording::Recording;
use recording::Summarized;

use crate::connections::Connections;
use crate::live::{
    self, Asker, Bound, Live, Need, Opened, ProjectId, Readers, Reading, Setup, Toolchain,
};
use crate::monitor::BoardMonitor;
use crate::replay::{Replay, ReplayId};
use crate::session::{Mode, Phase, RunOptions, RunSession, HOLDER};
use crate::state::{self, DesktopState};
use crate::wording;
use espx_core::board::BoardId;
use espx_core::chips::{self, Arch};
use espx_core::config::{self, Action, AgentConfig, AgentPolicy, Named, Names, ProjectConfig};
use espx_core::context::{self, Context as ProjectContext};
use espx_core::doctor;
use espx_core::espflash::{self, BoardInfo};
use espx_core::event::now_ms;
use espx_core::exec::Sink;
use espx_core::hub::{self, Hub, Server};
use espx_core::paths;
use espx_core::recording::Saved;
use espx_core::recover::HumanAction;
use espx_core::setup;
use espx_core::tools::{self, Tool};
use espx_core::Error;
use espx_desktop::settings::ActiveSettings;
use gpui::{AppContext, Context, Entity, EventEmitter, PathPromptOptions, Subscription, Task};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

const POLL: Duration = Duration::from_secs(1);
const ACTIVITY: usize = 200;
const NEEDS_LOOKBACK_MS: u64 = 60_000;
const CLOCK_MS: u64 = 10_000;
const PROGRESS: Duration = Duration::from_millis(120);

pub enum StoreEvent {
    ProjectOpened(ProjectId),
    ProjectClosed(ProjectId),
    BoardAttached {
        board: String,
        label: String,
    },
    BoardDetached {
        board: String,
        label: String,
    },
    BoardTaskStarted {
        board: String,
        title: String,
    },
    BoardTaskDone {
        board: String,
        task: BoardTask,
        report: Report,
    },
    PolicyChanged(Report),
    NeedsYou(Need),
    RecordingSaved {
        board: String,
        path: PathBuf,
        quiet: bool,
    },
    RecordingEmpty {
        board: String,
        quiet: bool,
    },
    RecordingFailed(Report),
    RecordingsPruned {
        count: usize,
    },
    RecordingDeleted {
        title: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub title: String,
    pub detail: Option<String>,
    pub failed: bool,
}

impl Report {
    pub fn done(title: impl Into<String>) -> Report {
        Report {
            title: title.into(),
            detail: None,
            failed: false,
        }
    }

    pub fn failed(title: impl Into<String>, detail: impl Into<String>) -> Report {
        Report {
            title: title.into(),
            detail: Some(detail.into()),
            failed: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyEdit {
    Saving,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardTask {
    Reset,
    Erase,
    Info,
    Flash,
}

impl BoardTask {
    fn using(self) -> &'static str {
        match self {
            BoardTask::Reset => "this app, resetting it",
            BoardTask::Erase => "this app, erasing it",
            BoardTask::Info => "this app, reading board info",
            BoardTask::Flash => "this app, reading its flash",
        }
    }

    fn running(self, label: &str) -> String {
        match self {
            BoardTask::Reset => format!("Resetting {label}…"),
            BoardTask::Erase => format!("Erasing {label}…"),
            BoardTask::Info => format!("Reading board info from {label}…"),
            BoardTask::Flash => format!("Reading the flash of {label}…"),
        }
    }
}

struct Running {
    session: Entity<RunSession>,
    announced: Option<HumanAction>,
    _changes: Subscription,
}

struct Monitoring {
    monitor: Entity<BoardMonitor>,
    _changes: Subscription,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupFor {
    Tools,
    Xtensa,
    Probe,
}

pub struct Store {
    pub live: Live,
    pub toolchain: Option<Toolchain>,
    pub setup: Setup,
    pub setup_for: SetupFor,
    pub projects: Vec<Opened>,
    pub notice: Option<String>,
    pub now: u64,
    pub board_tasks: HashMap<String, BoardTask>,
    pub board_info: HashMap<String, Result<BoardInfo, String>>,
    pub board_flash: HashMap<String, Result<BoardRead, String>>,
    pub connections: Entity<Connections>,
    pub policy_edits: HashMap<PathBuf, PolicyEdit>,
    agent_needs: Vec<Need>,
    resolved: HashSet<u64>,
    started: u64,
    policy_work: HashMap<PathBuf, Task<gpui::Result<()>>>,
    hub: Arc<Hub>,
    server: Option<Server>,
    sessions: HashMap<ProjectId, Running>,
    monitors: HashMap<String, Monitoring>,
    listed_all: Option<bool>,
    next_project: u64,
    _poll: Task<gpui::Result<()>>,
    checking: Option<Task<gpui::Result<()>>>,
    installing: Option<Task<gpui::Result<()>>>,
    progress: Option<Task<gpui::Result<()>>>,
    opening: Option<Task<gpui::Result<()>>>,
    board_work: HashMap<String, Task<gpui::Result<()>>>,
    _connections: Subscription,
    state: DesktopState,
    picking: Option<Task<gpui::Result<()>>>,
    restoring: Option<Task<gpui::Result<()>>>,
    recordings: HashMap<String, Recording>,
    recording_work: HashMap<String, Task<gpui::Result<()>>>,
    armed: HashSet<ProjectId>,
    recorded_runs: HashSet<(ProjectId, u64)>,
    replays: Vec<(ReplayId, Entity<Replay>)>,
    next_replay: u64,
    pub recording_files: Vec<Saved>,
    summaries: HashMap<PathBuf, Summarized>,
    summarizing: Option<Task<gpui::Result<()>>>,
    deleting: Option<Task<gpui::Result<()>>>,
    listing: Option<Task<gpui::Result<()>>>,
    inspected: HashMap<ProjectId, memory::Inspected>,
    firmware_work: HashMap<ProjectId, Task<gpui::Result<()>>>,
    watching: Option<ProjectId>,
    watchers: HashMap<String, Entity<crate::watcher::Watcher>>,
}

impl EventEmitter<StoreEvent> for Store {}

fn serve(hub: &Arc<Hub>) -> Option<Server> {
    hub::serve(Arc::clone(hub), &paths::hub_socket(), HOLDER).ok()
}

impl Store {
    pub fn new(cx: &mut Context<Store>) -> Store {
        let hub = Arc::new(Hub::new());
        let poll = cx.spawn({
            let hub = Arc::clone(&hub);
            async move |this, cx| {
                let mut readers = Readers::new(ACTIVITY);
                loop {
                    let (all, projects, bound) = this.read_with(cx, |store, cx| {
                        let projects: Vec<PathBuf> = store
                            .projects
                            .iter()
                            .map(|opened| opened.project.dir.clone())
                            .collect();
                        (cx.settings().boards.all_ports, projects, store.bound())
                    })?;
                    let hub = Arc::clone(&hub);
                    let (live, read) = cx
                        .background_executor()
                        .spawn(async move {
                            let live = Live::read(all, &hub, &mut readers, &projects, &bound);
                            (live, readers)
                        })
                        .await;
                    readers = read;
                    this.update(cx, |store, cx| store.refresh(live, all, cx))?;
                    cx.background_executor().timer(POLL).await;
                }
            }
        });
        let connections = cx.new(Connections::new);
        let observed = cx.observe(&connections, |_, _, cx| cx.notify());
        let mut store = Store {
            live: Live::default(),
            toolchain: None,
            setup: Setup::Idle,
            setup_for: SetupFor::Tools,
            projects: Vec::new(),
            notice: None,
            now: now_ms(),
            board_tasks: HashMap::new(),
            board_info: HashMap::new(),
            board_flash: HashMap::new(),
            connections,
            policy_edits: HashMap::new(),
            agent_needs: Vec::new(),
            resolved: HashSet::new(),
            started: now_ms(),
            policy_work: HashMap::new(),
            server: serve(&hub),
            hub,
            sessions: HashMap::new(),
            monitors: HashMap::new(),
            watchers: HashMap::new(),
            listed_all: None,
            next_project: 0,
            _poll: poll,
            checking: None,
            installing: None,
            progress: None,
            opening: None,
            board_work: HashMap::new(),
            recordings: HashMap::new(),
            recording_work: HashMap::new(),
            armed: HashSet::new(),
            recorded_runs: HashSet::new(),
            replays: Vec::new(),
            next_replay: 0,
            recording_files: Vec::new(),
            summaries: HashMap::new(),
            summarizing: None,
            deleting: None,
            listing: None,
            inspected: HashMap::new(),
            firmware_work: HashMap::new(),
            watching: None,
            _connections: observed,
            state: DesktopState::load(&state::file()),
            picking: None,
            restoring: None,
        };
        if cx.settings().toolchain.check_at_launch {
            store.check_toolchain(cx);
        }
        if cx.settings().layout.reopen_projects {
            store.restore(cx);
        }
        store.list_recordings(cx);
        store
    }

    pub fn default_location(&self) -> PathBuf {
        self.state.last_location().map_or_else(
            || {
                paths::user_home()
                    .unwrap_or_else(|| PathBuf::from("/"))
                    .join("code")
            },
            Path::to_path_buf,
        )
    }

    fn restore(&mut self, cx: &mut Context<Store>) {
        let recent: Vec<PathBuf> = self.state.recent.iter().rev().cloned().collect();
        let wanted: Vec<(ProjectId, PathBuf)> = recent
            .into_iter()
            .map(|dir| (self.allocate(), dir))
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.restoring = Some(cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move {
                    wanted
                        .into_iter()
                        .map(|(id, dir)| {
                            let opened = Opened::open(id, &dir);
                            (dir, opened)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |store, cx| store.restored(opened, cx))
        }));
    }

    fn restored(
        &mut self,
        opened: Vec<(PathBuf, Result<Opened, espx_core::Error>)>,
        cx: &mut Context<Store>,
    ) {
        let before = self.state.clone();
        for (dir, result) in opened {
            match result {
                Ok(opened) => {
                    if !self
                        .projects
                        .iter()
                        .any(|known| known.project.dir == opened.project.dir)
                    {
                        self.projects.push(opened);
                    }
                }
                Err(_) => self.state.forget(&dir),
            }
        }
        if self.state != before {
            self.save_state();
        }
        cx.notify();
    }

    fn save_state(&mut self) {
        let recent = self.state.recent.clone();
        if let Err(error) = DesktopState::change(&state::file(), |saved| saved.recent = recent) {
            self.notice = Some(format!(
                "Could not save the open projects to {}: {error}",
                state::file().display()
            ));
        }
    }

    pub fn project(&self, id: ProjectId) -> Option<&Opened> {
        self.projects.iter().find(|opened| opened.id == id)
    }

    pub fn checking_toolchain(&self) -> bool {
        self.toolchain.is_none() && self.checking.is_some()
    }

    pub fn check_toolchain(&mut self, cx: &mut Context<Store>) {
        self.toolchain = None;
        cx.notify();
        self.checking = Some(cx.spawn(async move |this, cx| {
            let checks = cx
                .background_executor()
                .spawn(async { doctor::checks() })
                .await;
            this.update(cx, |store, cx| {
                store.toolchain = Some(Toolchain { checks });
                cx.notify();
            })
        }));
    }

    pub fn install(&mut self, cx: &mut Context<Store>) {
        self.set_up(None, SetupFor::Tools, cx);
    }

    pub fn install_probe(&mut self, cx: &mut Context<Store>) {
        self.set_up(None, SetupFor::Probe, cx);
    }

    pub fn install_xtensa(&mut self, cx: &mut Context<Store>) {
        let xtensa: Vec<&str> = chips::CHIPS
            .iter()
            .filter(|chip| chip.arch == Arch::Xtensa)
            .map(|chip| chip.id)
            .collect();
        self.set_up(Some(xtensa.join(",")), SetupFor::Xtensa, cx);
    }

    fn set_up(&mut self, chips: Option<String>, setup_for: SetupFor, cx: &mut Context<Store>) {
        if matches!(self.setup, Setup::Running(_)) {
            return;
        }
        self.setup = Setup::Running("Starting".to_string());
        self.setup_for = setup_for;
        let probe = setup_for == SetupFor::Probe;
        cx.notify();
        let (steps, received) = mpsc::channel::<String>();
        let work = cx.background_executor().spawn(async move {
            setup::run(chips.as_deref(), false, probe, &mut |progress| {
                steps.send(live::step(&progress)).ok();
            })
            .map_err(|error| wording::error(&error))
        });
        self.progress = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(PROGRESS).await;
            let mut latest = None;
            let finished = loop {
                match received.try_recv() {
                    Ok(step) => latest = Some(step),
                    Err(mpsc::TryRecvError::Empty) => break false,
                    Err(mpsc::TryRecvError::Disconnected) => break true,
                }
            };
            if let Some(step) = latest {
                this.update(cx, |store, cx| {
                    if matches!(store.setup, Setup::Running(_)) {
                        store.setup = Setup::Running(step);
                        cx.notify();
                    }
                })?;
            }
            if finished {
                return Ok(());
            }
        }));
        self.installing = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |store, cx| {
                store.setup = match result {
                    Ok(()) => Setup::Idle,
                    Err(error) => Setup::Failed(error),
                };
                store.check_toolchain(cx);
            })
        }));
    }

    pub fn open_folder(&mut self, cx: &mut Context<Store>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        self.picking = Some(cx.spawn(async move |this, cx| {
            let Some(dir) = picked.await??.and_then(|paths| paths.into_iter().next()) else {
                return Ok(());
            };
            this.update(cx, |store, cx| store.open_dir(dir, cx))
        }));
    }

    pub fn open_dir(&mut self, dir: PathBuf, cx: &mut Context<Store>) {
        let id = self.allocate();
        self.opening = Some(cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn({
                    let dir = dir.clone();
                    async move { Opened::open(id, &dir) }
                })
                .await;
            this.update(cx, |store, cx| store.add(&dir, opened, cx))
        }));
    }

    pub fn session(&self, id: ProjectId) -> Option<&Entity<RunSession>> {
        self.sessions.get(&id).map(|running| &running.session)
    }

    pub fn running(&self, cx: &gpui::App) -> Option<ProjectId> {
        self.sessions
            .iter()
            .find(|(_, running)| running.session.read(cx).phase.busy())
            .map(|(id, _)| *id)
    }

    pub fn busy(&self, id: ProjectId, cx: &gpui::App) -> bool {
        self.session(id)
            .is_some_and(|session| session.read(cx).phase.busy())
    }

    pub fn start(&mut self, id: ProjectId, mode: Mode, cx: &mut Context<Store>) {
        let Some(project) = self.project(id).map(|opened| opened.project.clone()) else {
            return;
        };
        if mode == Mode::Clean && self.busy(id, cx) {
            return;
        }
        if matches!(mode, Mode::Run | Mode::Flash) {
            for (other, running) in &self.sessions {
                if *other != id {
                    running.session.update(cx, RunSession::stop);
                }
            }
        }
        let hub = Arc::clone(&self.hub);
        let settings = cx.settings();
        let options = RunOptions {
            clear_output: settings.output.clear_on_run,
            monitor_baud: settings.boards.monitor_baud,
            flash_sizes: self.flash_sizes(cx),
        };
        let session = self.session_for(id, cx);
        session.update(cx, |session, cx| {
            session.start(mode, project, hub, options, cx);
        });
    }

    pub fn stop(&mut self, id: ProjectId, cx: &mut Context<Store>) {
        if let Some(session) = self.session(id) {
            session.update(cx, RunSession::stop);
        }
    }

    pub fn reset_board(&mut self, id: String, cx: &mut Context<Store>) {
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        self.board_task(
            id,
            BoardTask::Reset,
            cx,
            move || hub.reset(&board, Some(HOLDER)),
            |_, label, result| match result {
                Ok(()) => Report::done(format!("{label} was reset")),
                Err(error) => {
                    Report::failed(format!("Could not reset {label}"), wording::error(&error))
                }
            },
        );
    }

    pub fn read_board_info(&mut self, id: String, cx: &mut Context<Store>) {
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        let key = id.to_ascii_lowercase();
        self.board_task(
            id,
            BoardTask::Info,
            cx,
            move || {
                tools::ensure(&[Tool::Espflash])?;
                hub.borrow(&board, Some(HOLDER), |port| {
                    espflash::board_info(Some(&port.path))
                })
            },
            move |store, label, result| {
                let report = match &result {
                    Ok(_) => Report::done(format!("Read board info from {label}")),
                    Err(error) => Report::failed(
                        format!("Could not read board info from {label}"),
                        wording::error(error),
                    ),
                };
                store.board_info.insert(key, wording::result(result));
                report
            },
        );
    }

    pub fn info(&self, id: &str) -> Option<&Result<BoardInfo, String>> {
        self.board_info.get(&id.to_ascii_lowercase())
    }

    pub fn erase_board(&mut self, id: String, cx: &mut Context<Store>) {
        for running in self.sessions.values() {
            running.session.update(cx, RunSession::stop);
        }
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        self.board_task(
            id,
            BoardTask::Erase,
            cx,
            move || {
                tools::ensure(&[Tool::Espflash])?;
                hub.borrow(&board, Some(HOLDER), |port| {
                    espflash::erase_flash(Some(&port.path), Sink::Lines(&mut |_| {}))
                })
            },
            |_, label, result| match result {
                Ok(()) => Report::done(format!("Flash erased on {label}")),
                Err(error) => {
                    Report::failed(format!("Could not erase {label}"), wording::error(&error))
                }
            },
        );
    }

    pub fn monitor(&self, id: &str) -> Option<&Entity<BoardMonitor>> {
        self.monitors
            .get(&id.to_ascii_lowercase())
            .map(|monitoring| &monitoring.monitor)
    }

    pub fn start_monitor(&mut self, id: &str, cx: &mut Context<Store>) {
        let baud = cx.settings().boards.monitor_baud;
        let hub = Arc::clone(&self.hub);
        let monitor = self
            .monitors
            .entry(id.to_ascii_lowercase())
            .or_insert_with(|| {
                let board = BoardId(id.to_string());
                let monitor = cx.new(|cx| BoardMonitor::new(board, hub, cx));
                let changes = cx.observe(&monitor, |_, _, cx| cx.notify());
                Monitoring {
                    monitor,
                    _changes: changes,
                }
            })
            .monitor
            .clone();
        monitor.update(cx, |monitor, cx| monitor.start(baud, cx));
    }

    pub fn stop_monitor(&mut self, id: &str, cx: &mut Context<Store>) {
        if let Some(monitor) = self.monitor(id).cloned() {
            monitor.update(cx, BoardMonitor::stop);
        }
    }

    pub fn name_board(
        id: String,
        name: String,
        cx: &mut Context<Store>,
    ) -> Task<gpui::Result<Named>> {
        let saved = cx
            .background_executor()
            .spawn(async move { config::name_board(&id, &name) });
        cx.spawn(async move |this, cx| {
            let named = saved.await?;
            this.update(cx, |store, cx| store.named(&named, cx))?;
            Ok(named)
        })
    }

    pub fn gather(dir: PathBuf, cx: &gpui::App) -> Task<Result<ProjectContext, Error>> {
        cx.background_executor()
            .spawn(async move { context::gather(&dir, None) })
    }

    pub fn agent_context(dir: PathBuf, cx: &gpui::App) -> Task<Result<String, Error>> {
        cx.background_executor().spawn(async move {
            let mut gathered = context::gather(&dir, None)?;
            gathered.attached = Some(context::attached());
            Ok(context::markdown(&gathered))
        })
    }

    fn named(&mut self, named: &Named, cx: &mut Context<Store>) {
        for board in &mut self.live.boards {
            if board.id.eq_ignore_ascii_case(&named.id) {
                board.name = Some(named.name.clone());
            }
        }
        cx.notify();
    }

    pub fn set_agent(&mut self, id: ProjectId, agent: AgentConfig, cx: &mut Context<Store>) {
        let Some(dir) = self.project(id).map(|opened| opened.project.dir.clone()) else {
            return;
        };
        let target = dir.clone();
        self.edit_policy(dir, None, cx, move || config::set_agent(&target, &agent));
    }

    pub fn allow_agent(
        &mut self,
        dir: PathBuf,
        action: Action,
        board: String,
        cx: &mut Context<Store>,
    ) {
        let label = self.board_label(Some(&board));
        let project = dir.file_name().map_or_else(
            || dir.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let done = format!("Agents may now {} {label} in {project}", action.as_str());
        let target = dir.clone();
        self.edit_policy(dir, Some(done), cx, move || {
            config::allow_agent(&target, action, &board)
        });
    }

    pub fn dismiss_policy_error(&mut self, dir: &Path, cx: &mut Context<Store>) {
        if matches!(self.policy_edits.get(dir), Some(PolicyEdit::Failed(_))) {
            self.policy_edits.remove(dir);
            cx.notify();
        }
    }

    fn edit_policy(
        &mut self,
        dir: PathBuf,
        done: Option<String>,
        cx: &mut Context<Store>,
        work: impl FnOnce() -> Result<ProjectConfig, Error> + Send + 'static,
    ) {
        if self.policy_edits.get(&dir) == Some(&PolicyEdit::Saving) {
            return;
        }
        self.policy_edits.insert(dir.clone(), PolicyEdit::Saving);
        cx.notify();
        let stamped = dir.clone();
        let written = cx.background_executor().spawn(async move {
            let config = work()?;
            let policy = Names::load()
                .map(|names| AgentPolicy::new(&config, &names))
                .map_err(|error| wording::error(&error));
            Ok::<_, Error>(Reading {
                stamp: live::stamp(&stamped),
                config: Ok(config),
                policy,
            })
        });
        let key = dir.clone();
        let finished = cx.spawn(async move |this, cx| {
            let result = written.await;
            this.update(cx, |store, cx| store.policy_written(&dir, result, done, cx))
        });
        self.policy_work.insert(key, finished);
    }

    fn policy_written(
        &mut self,
        dir: &Path,
        result: Result<Reading, Error>,
        done: Option<String>,
        cx: &mut Context<Store>,
    ) {
        self.policy_work.remove(dir);
        match result {
            Ok(written) => {
                self.policy_edits.remove(dir);
                for opened in self
                    .projects
                    .iter_mut()
                    .filter(|opened| opened.project.dir == dir)
                {
                    opened.reload(&written);
                }
                if let Some(message) = done {
                    cx.emit(StoreEvent::PolicyChanged(Report::done(message)));
                }
            }
            Err(error) => {
                let worded = wording::error(&error);
                let message = format!("espx.toml was not changed. {worded}");
                if done.is_some() {
                    cx.emit(StoreEvent::PolicyChanged(Report::failed(
                        "espx.toml was not changed",
                        worded,
                    )));
                }
                self.policy_edits
                    .insert(dir.to_path_buf(), PolicyEdit::Failed(message));
            }
        }
        cx.notify();
    }

    fn board_task<T: Send + 'static>(
        &mut self,
        id: String,
        task: BoardTask,
        cx: &mut Context<Store>,
        work: impl FnOnce() -> Result<T, Error> + Send + 'static,
        finish: impl FnOnce(&mut Store, &str, Result<T, Error>) -> Report + 'static,
    ) {
        if self.board_tasks.contains_key(&id) {
            return;
        }
        self.board_tasks.insert(id.clone(), task);
        cx.notify();
        let label = self.board_label(Some(&id));
        cx.emit(StoreEvent::BoardTaskStarted {
            board: id.clone(),
            title: task.running(&label),
        });
        let done = cx.background_executor().spawn(async move { work() });
        let key = id.clone();
        let finished = cx.spawn(async move |this, cx| {
            let result = done.await;
            this.update(cx, |store, cx| {
                store.board_tasks.remove(&id);
                let report = finish(store, &label, result);
                cx.emit(StoreEvent::BoardTaskDone {
                    board: id,
                    task,
                    report,
                });
                cx.notify();
            })
        });
        self.board_work.insert(key, finished);
    }

    fn session_for(&mut self, id: ProjectId, cx: &mut Context<Store>) -> Entity<RunSession> {
        if let Some(running) = self.sessions.get(&id) {
            return running.session.clone();
        }
        let session = cx.new(RunSession::new);
        let changes = cx.observe(&session, move |store, session, cx| {
            store.session_changed(id, &session, cx);
            cx.notify();
        });
        self.sessions.insert(
            id,
            Running {
                session: session.clone(),
                announced: None,
                _changes: changes,
            },
        );
        session
    }

    pub fn needs(&self, cx: &gpui::App) -> Vec<Need> {
        let mut needs: Vec<Need> = self
            .sessions
            .iter()
            .filter_map(|(id, running)| {
                let session = running.session.read(cx);
                session.needs().map(|needs| Need {
                    board: session.board.clone(),
                    action: needs.action,
                    asker: Asker::Run(*id),
                    since: 0,
                })
            })
            .collect();
        needs.extend(self.agent_needs.iter().cloned());
        needs
    }

    pub fn dismiss_need(&mut self, need: &Need, cx: &mut Context<Store>) {
        match &need.asker {
            Asker::Run(id) => {
                if let Some(session) = self.session(*id).cloned() {
                    session.update(cx, RunSession::resolve_need);
                }
            }
            Asker::Agent(_) => {
                self.resolved.insert(need.since);
                self.update_agent_needs(cx);
            }
        }
        cx.notify();
    }

    fn session_changed(
        &mut self,
        id: ProjectId,
        session: &Entity<RunSession>,
        cx: &mut Context<Store>,
    ) {
        let session = session.read(cx);
        let need = session.needs().map(|needs| Need {
            board: session.board.clone(),
            action: needs.action,
            asker: Asker::Run(id),
            since: 0,
        });
        let running = matches!(session.phase, Phase::Running { .. });
        let board = session.board.clone();
        if let (Phase::Flashing, Some(board)) = (&session.phase, &board) {
            self.board_flash.remove(&board.to_ascii_lowercase());
        }
        self.announce(id, need.as_ref(), cx);
        if let (true, Some(board)) = (running, board) {
            let before = self.resolved.len();
            self.resolved.extend(
                self.agent_needs
                    .iter()
                    .filter(|need| need.concerns(&board))
                    .map(|need| need.since),
            );
            if self.resolved.len() != before {
                self.update_agent_needs(cx);
            }
        }
    }

    fn announce(&mut self, id: ProjectId, need: Option<&Need>, cx: &mut Context<Store>) {
        let action = need.map(|need| need.action);
        let Some(running) = self.sessions.get_mut(&id) else {
            return;
        };
        if running.announced == action {
            return;
        }
        running.announced = action;
        if let Some(need) = need {
            cx.emit(StoreEvent::NeedsYou(need.clone()));
        }
    }

    fn board_back(&mut self, board: &str, cx: &mut Context<Store>) {
        self.resolved.extend(
            self.agent_needs
                .iter()
                .filter(|need| need.action == HumanAction::Replug && need.concerns(board))
                .map(|need| need.since),
        );
        let sessions: Vec<Entity<RunSession>> = self
            .sessions
            .values()
            .map(|running| running.session.clone())
            .collect();
        for session in sessions {
            let replug = {
                let session = session.read(cx);
                session
                    .needs()
                    .is_some_and(|needs| needs.action == HumanAction::Replug)
                    && session
                        .board
                        .as_deref()
                        .is_none_or(|known| known.eq_ignore_ascii_case(board))
            };
            if replug {
                session.update(cx, RunSession::board_back);
            }
        }
    }

    fn update_agent_needs(&mut self, cx: &mut Context<Store>) {
        let after = self.started.saturating_sub(NEEDS_LOOKBACK_MS);
        let needs: Vec<Need> = live::agent_needs(&self.live.activity, after)
            .into_iter()
            .filter(|need| !self.resolved.contains(&need.since))
            .collect();
        for need in needs.iter().filter(|need| {
            !self
                .agent_needs
                .iter()
                .any(|known| known.since == need.since)
        }) {
            cx.emit(StoreEvent::NeedsYou(need.clone()));
        }
        if needs != self.agent_needs {
            self.agent_needs = needs;
            cx.notify();
        }
    }

    pub fn board_label(&self, board: Option<&str>) -> String {
        match board {
            Some(id) => self.live.label(id),
            None => "the board".to_string(),
        }
    }

    fn bound(&self) -> Vec<Bound> {
        self.projects
            .iter()
            .filter_map(|opened| {
                opened.bound().map(|board| Bound {
                    board: board.to_string(),
                    model: opened.catalog.map(|known| known.name),
                    chip: opened.project.chip.map(|chip| chip.name),
                })
            })
            .collect()
    }

    pub fn users(&self, board: &str, cx: &gpui::App) -> Vec<String> {
        let mut users: Vec<String> = self
            .sessions
            .iter()
            .filter_map(|(id, running)| {
                let session = running.session.read(cx);
                let on_board = session
                    .board
                    .as_deref()
                    .is_some_and(|known| known.eq_ignore_ascii_case(board));
                let doing = match session.phase {
                    Phase::Flashing => "flashing it",
                    Phase::Running { .. } => "running on it",
                    Phase::Idle
                    | Phase::Building { .. }
                    | Phase::Cleaning
                    | Phase::Done { .. }
                    | Phase::Stopped
                    | Phase::BoardBack
                    | Phase::Failed { .. } => return None,
                };
                let name = &self.project(*id)?.project.name;
                on_board.then(|| format!("{name}, {doing}"))
            })
            .collect();
        if self
            .monitor(board)
            .is_some_and(|monitor| monitor.read(cx).state.active())
        {
            users.push("the board monitor".to_string());
        }
        if let Some(task) = self.board_tasks.get(board) {
            users.push(task.using().to_string());
        }
        if let Some(holder) = self
            .live
            .board(board)
            .and_then(|known| known.holder.as_deref())
            .and_then(wording::holder_name)
        {
            users.push(holder);
        }
        users
    }

    pub fn need_mode(&self, need: &Need, cx: &gpui::App) -> Mode {
        match &need.asker {
            Asker::Run(id) => self
                .session(*id)
                .map_or(Mode::Run, |session| session.read(cx).mode),
            Asker::Agent(_) => Mode::Run,
        }
    }

    pub fn need_title(&self, need: &Need, cx: &gpui::App) -> String {
        let board = self.board_label(need.board.as_deref());
        let doing = self.need_mode(need, cx).doing();
        let who = match &need.asker {
            Asker::Run(id) => self.project(*id).map_or_else(
                || doing.to_string(),
                |opened| format!("{doing} {}", opened.project.name),
            ),
            Asker::Agent(client) => format!("{client}'s flash"),
        };
        match need.action {
            HumanAction::DownloadMode => {
                format!("{who} needs you: put {board} in download mode")
            }
            HumanAction::Replug => format!("{who} needs you: plug {board} in again"),
        }
    }

    fn refresh(&mut self, live: Live, all: bool, cx: &mut Context<Store>) {
        if self.server.is_none() {
            self.server = serve(&self.hub);
        }
        let mut back = Vec::new();
        if self.listed_all == Some(all) {
            let before: HashSet<&str> = self
                .live
                .boards
                .iter()
                .map(|board| board.id.as_str())
                .collect();
            let after: HashSet<&str> = live.boards.iter().map(|board| board.id.as_str()).collect();
            for board in live
                .boards
                .iter()
                .filter(|board| !before.contains(board.id.as_str()))
            {
                back.push(board.id.clone());
                cx.emit(StoreEvent::BoardAttached {
                    board: board.id.clone(),
                    label: board.label(),
                });
            }
            for board in self
                .live
                .boards
                .iter()
                .filter(|board| !after.contains(board.id.as_str()))
            {
                self.board_flash.remove(&board.id.to_ascii_lowercase());
                cx.emit(StoreEvent::BoardDetached {
                    board: board.id.clone(),
                    label: board.label(),
                });
            }
        }
        let changed = self.live != live || self.listed_all != Some(all);
        let now = now_ms();
        let ticked = now / CLOCK_MS != self.now / CLOCK_MS;
        self.listed_all = Some(all);
        self.live = live;
        self.now = now;
        for board in &back {
            self.board_back(board, cx);
        }
        self.reload_policies();
        self.check_recordings(cx);
        self.check_firmware(cx);
        if changed {
            self.update_agent_needs(cx);
        }
        if changed || ticked || !self.recordings.is_empty() {
            cx.notify();
        }
    }

    fn reload_policies(&mut self) {
        for opened in &mut self.projects {
            let dir = &opened.project.dir;
            if self.policy_edits.get(dir) == Some(&PolicyEdit::Saving) {
                continue;
            }
            if let Some(read) = self.live.policies.get(dir) {
                if live::newer(read.stamp, opened.stamp) {
                    opened.reload(read);
                }
            }
        }
    }

    pub fn policy_of(&self, dir: &Path) -> Option<&AgentPolicy> {
        match self
            .projects
            .iter()
            .find(|opened| opened.project.dir == dir)
        {
            Some(opened) => opened.policy.as_ref().ok(),
            None => self
                .live
                .policies
                .get(dir)
                .and_then(|read| read.policy.as_ref().ok()),
        }
    }

    pub fn close_project(&mut self, id: ProjectId, cx: &mut Context<Store>) {
        self.stop(id, cx);
        self.sessions.remove(&id);
        if let Some(opened) = self.project(id) {
            let dir = opened.project.dir.clone();
            self.state.forget(&dir);
            self.save_state();
        }
        self.projects.retain(|opened| opened.id != id);
        self.forget_firmware(id);
        cx.emit(StoreEvent::ProjectClosed(id));
        cx.notify();
    }

    pub fn dismiss_notice(&mut self, cx: &mut Context<Store>) {
        self.notice = None;
        cx.notify();
    }

    fn allocate(&mut self) -> ProjectId {
        self.next_project += 1;
        ProjectId(self.next_project)
    }

    fn add(
        &mut self,
        dir: &Path,
        opened: Result<Opened, espx_core::Error>,
        cx: &mut Context<Store>,
    ) {
        match opened {
            Ok(opened) => {
                self.notice = None;
                self.state.opened(&opened.project.dir);
                self.save_state();
                let known = self
                    .projects
                    .iter()
                    .find(|known| known.project.dir == opened.project.dir)
                    .map(|known| known.id);
                let id = if let Some(id) = known {
                    id
                } else {
                    let id = opened.id;
                    self.projects.push(opened);
                    id
                };
                cx.emit(StoreEvent::ProjectOpened(id));
            }
            Err(error) => {
                self.notice = Some(format!(
                    "Could not open {}: {}",
                    dir.display(),
                    wording::error(&error)
                ));
            }
        }
        cx.notify();
    }
}
