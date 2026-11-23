use espx_core::clients::{self, Change, Client, Machine, Scope, State};
use espx_core::Error;
use gpui::{Context, EventEmitter, Task};
use std::collections::HashMap;
use std::path::{Path, PathBuf, MAIN_SEPARATOR};
use std::sync::Arc;
use std::time::Duration;

const POLL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Connecting,
    Disconnecting,
}

#[derive(PartialEq)]
pub struct Connection {
    pub state: State,
    pub plan: Option<Change>,
}

impl Connection {
    pub fn client(&self) -> Client {
        self.state.client
    }

    pub fn fallback(&self) -> String {
        match &self.plan {
            Some(Change::Command { program, args, .. }) => clients::shell_line(program, args),
            Some(Change::File { .. } | Change::Unchanged) | None => {
                format!("espx mcp install --client {}", self.client().flag())
            }
        }
    }
}

pub struct Applied {
    pub work: Work,
    pub change: Change,
}

pub struct Outcome {
    pub client: Client,
    pub work: Work,
    pub title: String,
    pub detail: Option<String>,
    pub failed: bool,
}

pub enum ConnectionsEvent {
    Started { client: Client, work: Work },
    Finished(Outcome),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EspxProblem {
    Missing,
    Failed(String),
}

struct Scan {
    espx: Result<PathBuf, EspxProblem>,
    connections: Vec<Connection>,
}

impl Scan {
    fn read(machine: &Machine) -> Scan {
        let espx = machine.espx();
        let connections = clients::states(machine, &Scope::User)
            .into_iter()
            .map(|state| {
                let plan = match &espx {
                    Ok(espx) if !state.connected() => {
                        clients::connect(machine, state.client, espx, &Scope::User).ok()
                    }
                    Ok(_) | Err(_) => None,
                };
                Connection { state, plan }
            })
            .collect();
        Scan {
            espx: espx.map_err(|error| match error {
                Error::EspxNotFound { .. } => EspxProblem::Missing,
                other => EspxProblem::Failed(crate::wording::error(&other)),
            }),
            connections,
        }
    }
}

pub struct Connections {
    pub espx: Option<Result<PathBuf, EspxProblem>>,
    pub clients: Vec<Connection>,
    pub working: HashMap<Client, Work>,
    pub applied: HashMap<Client, Applied>,
    pub failures: HashMap<Client, String>,
    machine: Arc<Machine>,
    _poll: Task<gpui::Result<()>>,
    rescan: Option<Task<gpui::Result<()>>>,
    work: HashMap<Client, Task<gpui::Result<()>>>,
}

impl EventEmitter<ConnectionsEvent> for Connections {}

impl Connections {
    pub fn new(cx: &mut Context<Connections>) -> Connections {
        let machine = Arc::new(Machine::current());
        let poll = cx.spawn({
            let machine = Arc::clone(&machine);
            async move |this, cx| loop {
                let machine = Arc::clone(&machine);
                let scan = cx
                    .background_executor()
                    .spawn(async move { Scan::read(&machine) })
                    .await;
                this.update(cx, |connections, cx| connections.take(scan, cx))?;
                cx.background_executor().timer(POLL).await;
            }
        });
        Connections {
            espx: None,
            clients: Vec::new(),
            working: HashMap::new(),
            applied: HashMap::new(),
            failures: HashMap::new(),
            machine,
            _poll: poll,
            rescan: None,
            work: HashMap::new(),
        }
    }

    pub fn home(&self) -> &Path {
        self.machine.home()
    }

    pub fn connected(&self) -> impl Iterator<Item = &Connection> {
        self.clients
            .iter()
            .filter(|connection| connection.state.connected())
    }

    pub fn work(&self, client: Client) -> Option<Work> {
        self.working.get(&client).copied()
    }

    pub fn can_connect(&self, connection: &Connection) -> bool {
        connection.state.installed
            && !connection.state.connected()
            && connection.plan.is_some()
            && self.work(connection.client()).is_none()
    }

    pub fn connectable(&self) -> impl Iterator<Item = &Connection> {
        self.clients
            .iter()
            .filter(|connection| self.can_connect(connection))
    }

    pub fn connect(&mut self, client: Client, cx: &mut Context<Connections>) {
        let espx = match &self.espx {
            Some(Ok(espx)) => espx.clone(),
            Some(Err(problem)) => {
                let reason = match problem {
                    EspxProblem::Missing => "Install the espx command-line tool first.".to_string(),
                    EspxProblem::Failed(error) => error.clone(),
                };
                self.failures.insert(client, reason.clone());
                cx.emit(ConnectionsEvent::Finished(Outcome {
                    client,
                    work: Work::Connecting,
                    title: format!("Could not connect {}", client.label()),
                    detail: Some(reason),
                    failed: true,
                }));
                cx.notify();
                return;
            }
            None => return,
        };
        self.start(client, Work::Connecting, cx, move |machine| {
            let change = clients::connect(machine, client, &espx, &Scope::User)?;
            clients::apply(machine, &change)?;
            Ok(change)
        });
    }

    pub fn disconnect(&mut self, client: Client, cx: &mut Context<Connections>) {
        self.start(client, Work::Disconnecting, cx, move |machine| {
            let change = clients::disconnect(machine, client, &Scope::User)?;
            clients::apply(machine, &change)?;
            Ok(change)
        });
    }

    fn start(
        &mut self,
        client: Client,
        work: Work,
        cx: &mut Context<Connections>,
        job: impl FnOnce(&Machine) -> Result<Change, Error> + Send + 'static,
    ) {
        if self.working.contains_key(&client) {
            return;
        }
        self.working.insert(client, work);
        cx.emit(ConnectionsEvent::Started { client, work });
        cx.notify();
        let machine = Arc::clone(&self.machine);
        let done = cx.background_executor().spawn(async move { job(&machine) });
        let finished = cx.spawn(async move |this, cx| {
            let result = done.await;
            this.update(cx, |connections, cx| {
                connections.working.remove(&client);
                let outcome = connections.outcome(client, work, &result);
                match result {
                    Ok(change) => {
                        connections.failures.remove(&client);
                        connections.applied.insert(client, Applied { work, change });
                    }
                    Err(error) => {
                        connections
                            .failures
                            .insert(client, crate::wording::error(&error));
                    }
                }
                cx.emit(ConnectionsEvent::Finished(outcome));
                connections.refresh(cx);
            })
        });
        self.work.insert(client, finished);
    }

    pub fn refresh(&mut self, cx: &mut Context<Connections>) {
        let machine = Arc::clone(&self.machine);
        self.rescan = Some(cx.spawn(async move |this, cx| {
            let scan = cx
                .background_executor()
                .spawn(async move { Scan::read(&machine) })
                .await;
            this.update(cx, |connections, cx| connections.take(scan, cx))
        }));
    }

    fn take(&mut self, scan: Scan, cx: &mut Context<Connections>) {
        let espx = Some(scan.espx);
        if self.espx == espx && self.clients == scan.connections {
            return;
        }
        self.espx = espx;
        self.clients = scan.connections;
        cx.notify();
    }

    pub fn describe(&self, change: &Change) -> String {
        match change {
            Change::Command { program, args, .. } => clients::shell_line(program, args),
            Change::File { path, .. } => self.tilde(path),
            Change::Unchanged => "nothing".to_string(),
        }
    }

    pub fn tilde(&self, path: &Path) -> String {
        match path.strip_prefix(self.home()) {
            Ok(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
    }

    fn outcome(&self, client: Client, work: Work, result: &Result<Change, Error>) -> Outcome {
        let label = client.label();
        let restart = if client.needs_restart() {
            format!(" Restart {label} to load the change.")
        } else {
            String::new()
        };
        let (title, detail) = match (work, result) {
            (Work::Connecting, Ok(Change::Command { program, args, .. })) => (
                format!("Connected {label}"),
                Some(format!("Ran {}", clients::shell_line(program, args))),
            ),
            (Work::Connecting, Ok(Change::File { path, .. })) => (
                format!("Connected {label}"),
                Some(format!("Wrote {}.{restart}", self.tilde(path))),
            ),
            (Work::Connecting, Ok(Change::Unchanged)) => {
                (format!("{label} was already connected"), None)
            }
            (Work::Disconnecting, Ok(Change::Command { program, args, .. })) => (
                format!("Disconnected {label}"),
                Some(format!("Ran {}", clients::shell_line(program, args))),
            ),
            (Work::Disconnecting, Ok(Change::File { path, .. })) => (
                format!("Disconnected {label}"),
                Some(format!("Removed espx from {}.{restart}", self.tilde(path))),
            ),
            (Work::Disconnecting, Ok(Change::Unchanged)) => {
                (format!("{label} was not connected"), None)
            }
            (Work::Connecting, Err(error)) => (
                format!("Could not connect {label}"),
                Some(crate::wording::error(error)),
            ),
            (Work::Disconnecting, Err(error)) => (
                format!("Could not disconnect {label}"),
                Some(crate::wording::error(error)),
            ),
        };
        Outcome {
            client,
            work,
            title,
            detail,
            failed: result.is_err(),
        }
    }
}
