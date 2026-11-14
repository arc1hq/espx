use crate::console::{Console, Entry, Note};
use crate::stream;
use espx_core::board::BoardId;
use espx_core::event::now_ms;
use espx_core::hub::{Cursor, Hub, MonitorOptions, SessionId};
use espx_core::Error;
use gpui::{AppContext, Context, Entity, Task};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Watching {
    Starting,
    Live { since: u64, shared: bool },
    Stopping,
    Stopped,
    Failed(String),
}

impl Watching {
    pub fn active(&self) -> bool {
        match self {
            Watching::Starting | Watching::Live { .. } | Watching::Stopping => true,
            Watching::Stopped | Watching::Failed(_) => false,
        }
    }
}

enum Update {
    Live {
        shared: bool,
    },
    Entry(Entry),
    Ended {
        resume: Option<(SessionId, Cursor)>,
        error: Option<String>,
    },
}

pub struct BoardMonitor {
    pub state: Watching,
    pub console: Entity<Console>,
    board: BoardId,
    hub: Arc<Hub>,
    baud: u32,
    resume: Option<(SessionId, Cursor)>,
    restart: bool,
    cancel: Arc<AtomicBool>,
    pump: Option<Task<gpui::Result<()>>>,
    sending: HashMap<u64, Task<gpui::Result<()>>>,
    next_send: u64,
}

impl BoardMonitor {
    pub fn new(board: BoardId, hub: Arc<Hub>, cx: &mut Context<BoardMonitor>) -> BoardMonitor {
        BoardMonitor {
            state: Watching::Stopped,
            console: cx.new(|_| Console::new()),
            board,
            hub,
            baud: 0,
            resume: None,
            restart: false,
            cancel: Arc::new(AtomicBool::new(false)),
            pump: None,
            sending: HashMap::new(),
            next_send: 0,
        }
    }

    pub fn start(&mut self, baud: u32, cx: &mut Context<BoardMonitor>) {
        self.baud = baud;
        match self.state {
            Watching::Starting | Watching::Live { .. } => return,
            Watching::Stopping => {
                self.restart = true;
                return;
            }
            Watching::Stopped | Watching::Failed(_) => {}
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        self.state = Watching::Starting;
        cx.notify();
        let (sender, receiver) = mpsc::channel();
        let hub = Arc::clone(&self.hub);
        let board = self.board.clone();
        let resume = self.resume;
        let spawned = thread::Builder::new()
            .name(format!("espx-monitor-{board}"))
            .spawn(move || watch(&hub, &board, baud, resume, &cancel, &sender));
        if let Err(error) = spawned {
            self.state = Watching::Failed(format!("Could not start the monitor: {error}"));
            return;
        }
        self.pump = Some(stream::pump(receiver, cx, BoardMonitor::apply));
    }

    pub fn stop(&mut self, cx: &mut Context<BoardMonitor>) {
        self.restart = false;
        if matches!(self.state, Watching::Starting | Watching::Live { .. }) {
            self.cancel.store(true, Ordering::SeqCst);
            self.state = Watching::Stopping;
            cx.notify();
        }
    }

    pub fn send(&mut self, line: &str, cx: &mut Context<BoardMonitor>) {
        let hub = Arc::clone(&self.hub);
        let board = self.board.clone();
        let text = line.to_string();
        let data = format!("{line}\n").into_bytes();
        let written = cx
            .background_executor()
            .spawn(async move { hub.write(&board, &data) });
        self.next_send += 1;
        let id = self.next_send;
        let task = cx.spawn(async move |this, cx| {
            let entry = match written.await {
                Ok(()) => Entry::note(Note::Sent, text, None),
                Err(error) => Entry::note(
                    Note::Failure,
                    format!("Not sent: {}", crate::wording::error(&error)),
                    Some(text),
                ),
            };
            this.update(cx, |monitor, cx| {
                monitor.sending.remove(&id);
                monitor
                    .console
                    .update(cx, |console, cx| console.push(entry, cx));
            })
        });
        self.sending.insert(id, task);
    }

    fn apply(&mut self, updates: Vec<Update>, cx: &mut Context<BoardMonitor>) {
        let mut entries = Vec::new();
        let mut changed = false;
        for update in updates {
            match update {
                Update::Live { shared } => {
                    self.state = Watching::Live {
                        since: now_ms(),
                        shared,
                    };
                    changed = true;
                }
                Update::Entry(entry) => entries.push(entry),
                Update::Ended { resume, error } => {
                    self.resume = resume.or(self.resume);
                    self.state = error.map_or(Watching::Stopped, Watching::Failed);
                    changed = true;
                }
            }
        }
        self.console
            .update(cx, |console, cx| console.extend(entries, cx));
        if self.restart && !self.state.active() {
            self.restart = false;
            self.start(self.baud, cx);
        }
        if changed {
            cx.notify();
        }
    }
}

impl Drop for BoardMonitor {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn watch(
    hub: &Arc<Hub>,
    board: &BoardId,
    baud: u32,
    resume: Option<(SessionId, Cursor)>,
    cancel: &AtomicBool,
    updates: &Sender<Update>,
) {
    let options = MonitorOptions {
        baud: Some(baud),
        reset: false,
        ..MonitorOptions::default()
    };
    let attachment = match hub.share(board, options) {
        Ok(attachment) => attachment,
        Err(error) => {
            updates
                .send(Update::Ended {
                    resume: None,
                    error: Some(crate::wording::error(&error)),
                })
                .ok();
            return;
        }
    };
    let session = attachment.session();
    let start = match resume.filter(|(last, _)| *last == session) {
        Some((_, cursor)) => Ok(cursor),
        None if attachment.joined() => stream::since_boot(hub, session),
        None => hub.end(session),
    };
    updates
        .send(Update::Live {
            shared: attachment.joined(),
        })
        .ok();
    let (resume, error) = match start {
        Ok(mut cursor) => {
            let followed = stream::follow(hub, session, &mut cursor, cancel, |item| {
                if let Some(entry) = Entry::of(item) {
                    updates.send(Update::Entry(entry)).ok();
                }
            });
            let error = match followed {
                Ok(()) | Err(Error::Interrupted) => None,
                Err(error) => Some(crate::wording::error(&error)),
            };
            (Some((session, cursor)), error)
        }
        Err(error) => (None, Some(crate::wording::error(&error))),
    };
    drop(attachment);
    updates.send(Update::Ended { resume, error }).ok();
}
