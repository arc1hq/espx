use crate::board::BoardId;
use crate::error::Error;
use crate::probe::Probe;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub const PROBE_WAIT: Duration = Duration::from_secs(1);
pub const EXCLUSIVE_WAIT: Duration = Duration::from_secs(3);
pub const IDLE: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(50);
const OTHER_PROCESS: &str = "another espx process";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Use {
    exclusive: Vec<String>,
    probing: Option<String>,
    file: Option<File>,
    locking: bool,
}

pub struct Open {
    pub chip: String,
    pub probe: Box<dyn Probe>,
    pub last: Instant,
    _file: Option<File>,
}

#[derive(Default)]
pub struct Session {
    pub open: Option<Open>,
}

impl Session {
    pub fn close(&mut self) {
        if let Some(mut open) = self.open.take() {
            open.probe.close();
        }
    }
}

pub struct Gate {
    locks: Option<PathBuf>,
    uses: Mutex<HashMap<BoardId, Use>>,
    changed: Condvar,
    sessions: Mutex<HashMap<BoardId, Arc<Mutex<Session>>>>,
}

pub struct Turn<'a> {
    gate: &'a Gate,
    board: BoardId,
    holder: String,
    exclusive: bool,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut uses = lock(&self.gate.uses);
        let entry = uses.entry(self.board.clone()).or_default();
        if self.exclusive {
            if let Some(index) = entry
                .exclusive
                .iter()
                .rposition(|holder| *holder == self.holder)
            {
                entry.exclusive.remove(index);
            }
            if entry.exclusive.is_empty() {
                entry.file = None;
            }
        } else {
            entry.probing = None;
        }
        drop(uses);
        self.gate.changed.notify_all();
    }
}

fn leased(board: &BoardId, holder: &str) -> Error {
    Error::BoardLeased {
        board: board.to_string(),
        holder: holder.to_string(),
    }
}

impl Gate {
    pub fn new(locks: Option<PathBuf>) -> Gate {
        Gate {
            locks,
            uses: Mutex::new(HashMap::new()),
            changed: Condvar::new(),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    fn lock_path(&self, board: &BoardId) -> Option<PathBuf> {
        self.locks
            .as_ref()
            .map(|dir| dir.join(format!("{}.lock", board.file_name())))
    }

    fn try_file(path: &Path) -> Result<Option<File>, Error> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|source| Error::WriteFailed {
                path: dir.display().to_string(),
                source,
            })?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(|source| Error::WriteFailed {
                path: path.display().to_string(),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(source)) => Err(Error::WriteFailed {
                path: path.display().to_string(),
                source,
            }),
        }
    }

    pub fn session_lock(&self, board: &BoardId) -> Result<Option<File>, Error> {
        let Some(path) = self.lock_path(board) else {
            return Ok(None);
        };
        match Gate::try_file(&path)? {
            Some(file) => Ok(Some(file)),
            None => Err(leased(board, OTHER_PROCESS)),
        }
    }

    pub fn probe(
        &self,
        board: &BoardId,
        holder: &str,
        lease: impl Fn() -> Option<String>,
    ) -> Result<Turn<'_>, Error> {
        let deadline = Instant::now() + PROBE_WAIT;
        let mut uses = lock(&self.uses);
        loop {
            let entry = uses.entry(board.clone()).or_default();
            let blocker = entry
                .exclusive
                .last()
                .cloned()
                .or_else(|| lease().filter(|leaser| leaser != holder));
            if blocker.is_none() && entry.probing.is_none() {
                entry.probing = Some(holder.to_string());
                return Ok(Turn {
                    gate: self,
                    board: board.clone(),
                    holder: holder.to_string(),
                    exclusive: false,
                });
            }
            let now = Instant::now();
            if now >= deadline {
                let by = blocker
                    .or_else(|| entry.probing.clone())
                    .unwrap_or_default();
                return Err(leased(board, &by));
            }
            let wait = deadline.saturating_duration_since(now).min(POLL);
            uses = self
                .changed
                .wait_timeout(uses, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub fn exclusive(&self, board: &BoardId, holder: &str) -> Result<Turn<'_>, Error> {
        let deadline = Instant::now() + EXCLUSIVE_WAIT;
        let mut uses = lock(&self.uses);
        uses.entry(board.clone())
            .or_default()
            .exclusive
            .push(holder.to_string());
        let turn = Turn {
            gate: self,
            board: board.clone(),
            holder: holder.to_string(),
            exclusive: true,
        };
        loop {
            let entry = uses.entry(board.clone()).or_default();
            let Some(prober) = entry.probing.clone() else {
                break;
            };
            let now = Instant::now();
            if now >= deadline {
                drop(uses);
                drop(turn);
                return Err(leased(board, &prober));
            }
            uses = self
                .changed
                .wait_timeout(uses, deadline.saturating_duration_since(now))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(uses);
        self.close(board);
        if let Some(path) = self.lock_path(board) {
            self.hold_file(board, &path, deadline)?;
        }
        Ok(turn)
    }

    fn hold_file(&self, board: &BoardId, path: &Path, deadline: Instant) -> Result<(), Error> {
        let mut uses = lock(&self.uses);
        loop {
            let entry = uses.entry(board.clone()).or_default();
            if entry.file.is_some() {
                return Ok(());
            }
            if !entry.locking {
                entry.locking = true;
                drop(uses);
                let file = Gate::wait_file(board, path, deadline);
                uses = lock(&self.uses);
                let entry = uses.entry(board.clone()).or_default();
                entry.locking = false;
                let held = file.map(|file| entry.file = Some(file));
                drop(uses);
                self.changed.notify_all();
                return held;
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(leased(board, OTHER_PROCESS));
            }
            uses = self
                .changed
                .wait_timeout(uses, deadline.saturating_duration_since(now).min(POLL))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn wait_file(board: &BoardId, path: &Path, deadline: Instant) -> Result<File, Error> {
        loop {
            if let Some(file) = Gate::try_file(path)? {
                return Ok(file);
            }
            if Instant::now() >= deadline {
                return Err(leased(board, OTHER_PROCESS));
            }
            std::thread::sleep(POLL);
        }
    }

    pub fn session(&self, board: &BoardId) -> Arc<Mutex<Session>> {
        Arc::clone(lock(&self.sessions).entry(board.clone()).or_default())
    }

    pub fn opened(open: Open, slot: &Arc<Mutex<Session>>, session: &mut Session) {
        session.open = Some(open);
        let slot = Arc::clone(slot);
        let _ = std::thread::Builder::new()
            .name("espx probe idle".to_string())
            .spawn(move || loop {
                std::thread::sleep(POLL * 5);
                let mut session = lock(&slot);
                match &session.open {
                    Some(open) if open.last.elapsed() < IDLE => {}
                    Some(_) => {
                        session.close();
                        return;
                    }
                    None => return,
                }
            });
    }

    pub fn open(chip: &str, probe: Box<dyn Probe>, file: Option<File>) -> Open {
        Open {
            chip: chip.to_string(),
            probe,
            last: Instant::now(),
            _file: file,
        }
    }

    pub fn close(&self, board: &BoardId) {
        let slot = lock(&self.sessions).get(board).cloned();
        if let Some(slot) = slot {
            lock(&slot).close();
        }
    }

    pub fn is_open(&self, board: &BoardId) -> bool {
        let slot = lock(&self.sessions).get(board).cloned();
        slot.is_some_and(|slot| lock(&slot).open.is_some())
    }

    pub fn close_all(&self) {
        let slots: Vec<_> = lock(&self.sessions).values().cloned().collect();
        for slot in slots {
            lock(&slot).close();
        }
    }
}
