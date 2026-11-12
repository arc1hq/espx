use crate::live::{self, Live, Opened, ProjectId, Setup, Toolchain};
use crate::session::{RunSession, HOLDER};
use espx_core::board::BoardId;
use espx_core::doctor;
use espx_core::espflash;
use espx_core::event::now_ms;
use espx_core::exec::Sink;
use espx_core::hub::Hub;
use espx_core::setup;
use espx_core::tools::{self, Tool};
use espx_core::Error;
use gpui::{AppContext, Context, Entity, EventEmitter, PathPromptOptions, Subscription, Task};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

const POLL: Duration = Duration::from_secs(1);
const PROGRESS: Duration = Duration::from_millis(120);

pub enum StoreEvent {
    ProjectOpened(ProjectId),
    ProjectClosed(ProjectId),
    BoardAttached(String),
    BoardDetached(String),
    Notify(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardTask {
    Reset,
    Erase,
}

struct Running {
    session: Entity<RunSession>,
    _changes: Subscription,
}

pub struct Store {
    pub live: Live,
    pub toolchain: Option<Toolchain>,
    pub setup: Setup,
    pub projects: Vec<Opened>,
    pub notice: Option<String>,
    pub guide_hidden: bool,
    pub now: u64,
    pub board_tasks: HashMap<String, BoardTask>,
    hub: Arc<Hub>,
    sessions: HashMap<ProjectId, Running>,
    polled: bool,
    next_project: u64,
    _poll: Task<gpui::Result<()>>,
    checking: Option<Task<gpui::Result<()>>>,
    installing: Option<Task<gpui::Result<()>>>,
    progress: Option<Task<gpui::Result<()>>>,
    opening: Option<Task<gpui::Result<()>>>,
    board_work: HashMap<String, Task<gpui::Result<()>>>,
}

impl EventEmitter<StoreEvent> for Store {}

impl Store {
    pub fn new(cx: &mut Context<Store>) -> Store {
        let poll = cx.spawn(async move |this, cx| loop {
            let live = cx.background_executor().spawn(async { Live::read() }).await;
            this.update(cx, |store, cx| store.refresh(live, cx))?;
            cx.background_executor().timer(POLL).await;
        });
        let mut store = Store {
            live: Live::default(),
            toolchain: None,
            setup: Setup::Idle,
            projects: Vec::new(),
            notice: None,
            guide_hidden: false,
            now: now_ms(),
            board_tasks: HashMap::new(),
            hub: Arc::new(Hub::new()),
            sessions: HashMap::new(),
            polled: false,
            next_project: 0,
            _poll: poll,
            checking: None,
            installing: None,
            progress: None,
            opening: None,
            board_work: HashMap::new(),
        };
        store.check_toolchain(cx);
        store
    }

    pub fn project(&self, id: ProjectId) -> Option<&Opened> {
        self.projects.iter().find(|opened| opened.id == id)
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
        if matches!(self.setup, Setup::Running(_)) {
            return;
        }
        self.setup = Setup::Running("Starting".to_string());
        cx.notify();
        let (steps, received) = mpsc::channel::<String>();
        let work = cx.background_executor().spawn(async move {
            setup::run(None, false, &mut |progress| {
                steps.send(live::step(&progress)).ok();
            })
            .map_err(|error| error.to_string())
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
        self.opening = Some(cx.spawn(async move |this, cx| {
            let Some(dir) = picked.await??.and_then(|paths| paths.into_iter().next()) else {
                return Ok(());
            };
            let id = this.update(cx, |store, _| store.allocate())?;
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

    pub fn run(&mut self, id: ProjectId, cx: &mut Context<Store>) {
        let Some(project) = self.project(id).map(|opened| opened.project.clone()) else {
            return;
        };
        for (other, running) in &self.sessions {
            if *other != id {
                running.session.update(cx, RunSession::stop);
            }
        }
        let hub = Arc::clone(&self.hub);
        let session = self.session_for(id, cx);
        session.update(cx, |session, cx| session.start(project, hub, cx));
    }

    pub fn stop(&mut self, id: ProjectId, cx: &mut Context<Store>) {
        if let Some(session) = self.session(id) {
            session.update(cx, RunSession::stop);
        }
    }

    pub fn reset_board(&mut self, id: String, cx: &mut Context<Store>) {
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        self.board_task(id, BoardTask::Reset, cx, move || {
            hub.reset(&board, Some(HOLDER))
        });
    }

    pub fn erase_board(&mut self, id: String, cx: &mut Context<Store>) {
        for running in self.sessions.values() {
            running.session.update(cx, RunSession::stop);
        }
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        self.board_task(id, BoardTask::Erase, cx, move || {
            tools::ensure(&[Tool::Espflash])?;
            hub.borrow(&board, Some(HOLDER), |port| {
                espflash::erase_flash(Some(&port.path), Sink::Lines(&mut |_| {}))
            })
        });
    }

    fn board_task(
        &mut self,
        id: String,
        task: BoardTask,
        cx: &mut Context<Store>,
        work: impl FnOnce() -> Result<(), Error> + Send + 'static,
    ) {
        if self.board_tasks.contains_key(&id) {
            return;
        }
        self.board_tasks.insert(id.clone(), task);
        cx.notify();
        let label = self
            .live
            .board(&id)
            .map_or_else(|| id.clone(), live::Board::label);
        let done = cx.background_executor().spawn(async move { work() });
        let key = id.clone();
        let finished = cx.spawn(async move |this, cx| {
            let result = done.await;
            this.update(cx, |store, cx| {
                store.board_tasks.remove(&id);
                let message = match (task, result) {
                    (BoardTask::Reset, Ok(())) => format!("{label} was reset"),
                    (BoardTask::Erase, Ok(())) => format!("Flash erased on {label}"),
                    (BoardTask::Reset, Err(error)) => format!("Could not reset {label}: {error}"),
                    (BoardTask::Erase, Err(error)) => format!("Could not erase {label}: {error}"),
                };
                cx.emit(StoreEvent::Notify(message));
                cx.notify();
            })
        });
        self.board_work.insert(key, finished);
    }

    fn session_for(&mut self, id: ProjectId, cx: &mut Context<Store>) -> Entity<RunSession> {
        if let Some(running) = self.sessions.get(&id) {
            return running.session.clone();
        }
        let session = cx.new(|_| RunSession::new());
        let changes = cx.observe(&session, |_, _, cx| cx.notify());
        self.sessions.insert(
            id,
            Running {
                session: session.clone(),
                _changes: changes,
            },
        );
        session
    }

    fn refresh(&mut self, live: Live, cx: &mut Context<Store>) {
        if self.polled {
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
                cx.emit(StoreEvent::BoardAttached(board.label()));
            }
            for board in self
                .live
                .boards
                .iter()
                .filter(|board| !after.contains(board.id.as_str()))
            {
                cx.emit(StoreEvent::BoardDetached(board.label()));
            }
        }
        self.polled = true;
        self.live = live;
        self.now = now_ms();
        cx.notify();
    }

    pub fn close_project(&mut self, id: ProjectId, cx: &mut Context<Store>) {
        self.stop(id, cx);
        self.sessions.remove(&id);
        self.projects.retain(|opened| opened.id != id);
        cx.emit(StoreEvent::ProjectClosed(id));
        cx.notify();
    }

    pub fn dismiss_notice(&mut self, cx: &mut Context<Store>) {
        self.notice = None;
        cx.notify();
    }

    pub fn hide_guide(&mut self, cx: &mut Context<Store>) {
        self.guide_hidden = true;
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
                self.notice = Some(format!("Could not open {}: {error}", dir.display()));
            }
        }
        cx.notify();
    }
}
