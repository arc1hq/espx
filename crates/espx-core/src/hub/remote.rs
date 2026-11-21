use super::wire::{self, Attached, Filtering, Request, Response};
use super::{
    Batch, BoardState, Cursor, Filter, FlashOptions, MonitorOptions, Sequenced, SessionId, Since,
};
use crate::board::BoardId;
use crate::cargo::Project;
use crate::error::{Error, ErrorCode, ErrorReport};
use crate::espflash::{FlashOutput, Port};
use crate::event::{hex, unhex};
use crate::probe::Span;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const IDLE: usize = 4;

struct Connection {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

pub struct Remote {
    path: PathBuf,
    client: String,
    server: String,
    control: Mutex<Connection>,
    idle: Mutex<Vec<Connection>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Remote {
    pub fn connect(path: &Path, client: &str) -> Result<Remote, Error> {
        let mut control = Remote::open(path)?;
        let hello = Request::Hello {
            client: client.to_string(),
            version: wire::VERSION,
        };
        let server = match control.call(path, &hello)? {
            Response::Hello { server, .. } => server,
            other => return Err(unexpected(path, &other)),
        };
        Ok(Remote {
            path: path.to_path_buf(),
            client: client.to_string(),
            server,
            control: Mutex::new(control),
            idle: Mutex::new(Vec::new()),
        })
    }

    fn open(path: &Path) -> Result<Connection, Error> {
        let writer = UnixStream::connect(path).map_err(|e| gone(path, &e.to_string()))?;
        let reader = writer.try_clone().map_err(|e| gone(path, &e.to_string()))?;
        Ok(Connection {
            reader: BufReader::new(reader),
            writer,
        })
    }

    pub fn alive(&self) -> bool {
        let hello = Request::Hello {
            client: self.client.clone(),
            version: wire::VERSION,
        };
        matches!(self.control(&hello), Ok(Response::Hello { .. }))
    }

    pub fn server(&self) -> &str {
        &self.server
    }

    pub fn client(&self) -> &str {
        &self.client
    }

    fn holder_or_client(&self, holder: Option<&str>) -> String {
        holder.unwrap_or(&self.client).to_string()
    }

    fn take(&self) -> Result<Connection, Error> {
        match lock(&self.idle).pop() {
            Some(connection) => Ok(connection),
            None => Remote::open(&self.path),
        }
    }

    fn put(&self, connection: Connection) {
        let mut idle = lock(&self.idle);
        if idle.len() < IDLE {
            idle.push(connection);
        }
    }

    fn with<T>(
        &self,
        work: impl FnOnce(&mut Connection, &Path) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut connection = self.take()?;
        let result = work(&mut connection, &self.path);
        if !matches!(result, Err(Error::HubUnreachable { .. })) {
            self.put(connection);
        }
        result
    }

    fn request(&self, request: &Request) -> Result<Response, Error> {
        self.with(|connection, path| connection.call(path, request))
    }

    fn control(&self, request: &Request) -> Result<Response, Error> {
        lock(&self.control).call(&self.path, request)
    }

    fn done(&self, response: Response) -> Result<(), Error> {
        match response {
            Response::Done => Ok(()),
            other => Err(unexpected(&self.path, &other)),
        }
    }

    pub fn boards(&self) -> Result<Vec<BoardState>, Error> {
        match self.request(&Request::Boards)? {
            Response::Boards { boards } => Ok(boards),
            other => Err(unexpected(&self.path, &other)),
        }
    }

    pub fn attach(&self, board: &BoardId, options: MonitorOptions) -> Result<Attached, Error> {
        let request = Request::Attach {
            board: board.clone(),
            options,
        };
        match self.control(&request).map_err(|e| for_board(e, board))? {
            Response::Attached { attached } => Ok(attached),
            other => Err(unexpected(&self.path, &other)),
        }
    }

    pub fn detach(&self, session: SessionId) -> Result<(), Error> {
        let response = self.control(&Request::Detach { session })?;
        self.done(response)
    }

    pub fn read(
        &self,
        session: SessionId,
        cursor: Cursor,
        max: usize,
        wait: Duration,
        filter: &Filter,
    ) -> Result<Batch, Error> {
        let deadline = Instant::now().checked_add(wait);
        let filter = Filtering::of(filter);
        self.with(|connection, path| {
            let mut cursor = cursor;
            loop {
                let left = deadline.map_or(wire::MAX_WAIT, |deadline| {
                    deadline.saturating_duration_since(Instant::now())
                });
                let request = Request::Read {
                    session,
                    cursor,
                    max,
                    wait_ms: u64::try_from(left.min(wire::MAX_WAIT).as_millis())
                        .unwrap_or(u64::MAX),
                    filter: filter.clone(),
                };
                let batch = match connection
                    .call(path, &request)
                    .map_err(|e| for_session(e, session))?
                {
                    Response::Batch { batch } => batch,
                    other => return Err(unexpected(path, &other)),
                };
                let over = deadline.is_some_and(|deadline| Instant::now() >= deadline);
                if !batch.events.is_empty() || batch.dropped > 0 || max == 0 || over {
                    return Ok(batch);
                }
                cursor = batch.next;
            }
        })
    }

    pub fn end(&self, session: SessionId) -> Result<Cursor, Error> {
        match self
            .request(&Request::End { session })
            .map_err(|e| for_session(e, session))?
        {
            Response::Cursor { cursor } => Ok(cursor),
            other => Err(unexpected(&self.path, &other)),
        }
    }

    pub fn write(&self, board: &BoardId, data: &[u8]) -> Result<(), Error> {
        let request = Request::Write {
            board: board.clone(),
            hex: hex(data),
        };
        let response = self.request(&request).map_err(|e| for_board(e, board))?;
        self.done(response)
    }

    pub fn record(&self, board: &BoardId, path: Option<&Path>) -> Result<(), Error> {
        self.record_since(board, path, Since::Now)
    }

    pub fn record_since(
        &self,
        board: &BoardId,
        path: Option<&Path>,
        since: Since,
    ) -> Result<(), Error> {
        let request = Request::Record {
            board: board.clone(),
            path: path.map(Path::to_path_buf),
            since,
        };
        let response = self.request(&request).map_err(|e| for_board(e, board))?;
        self.done(response)
    }

    pub fn reset(&self, board: &BoardId, holder: Option<&str>) -> Result<(), Error> {
        let request = Request::Reset {
            board: board.clone(),
            holder: self.holder_or_client(holder),
        };
        let response = self.request(&request).map_err(|e| for_board(e, board))?;
        self.done(response)
    }

    pub fn flash(
        &self,
        board: &BoardId,
        project: &Project,
        mut options: FlashOptions,
        sink: &mut dyn FnMut(FlashOutput),
    ) -> Result<(), Error> {
        options.holder = Some(self.holder_or_client(options.holder.as_deref()));
        let request = Request::Flash {
            board: board.clone(),
            project: project.dir.clone(),
            options,
        };
        self.with(|connection, path| {
            connection.send(path, &request)?;
            loop {
                match connection.receive(path)? {
                    Response::Line { text } => sink(FlashOutput::Line(&text)),
                    Response::Written { written } => sink(FlashOutput::Written(written)),
                    Response::Done => return Ok(()),
                    Response::Error { error } => return Err(failure(error)),
                    other => return Err(unexpected(path, &other)),
                }
            }
        })
        .map_err(|e| for_board(e, board))
    }

    pub fn borrow<T>(
        &self,
        board: &BoardId,
        holder: Option<&str>,
        work: impl FnOnce(&Port) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let request = Request::Borrow {
            board: board.clone(),
            holder: self.holder_or_client(holder),
        };
        self.with(|connection, path| {
            let port = match connection.call(path, &request)? {
                Response::Borrowed { port } => port,
                other => return Err(unexpected(path, &other)),
            };
            let result = work(&port);
            let back = match connection.call(path, &Request::Return)? {
                Response::Done => Ok(()),
                other => Err(unexpected(path, &other)),
            };
            result.and_then(|value| back.map(|()| value))
        })
        .map_err(|e| for_board(e, board))
    }

    pub fn lease(&self, board: &BoardId, holder: &str) -> Result<(), Error> {
        let request = Request::Lease {
            board: board.clone(),
            holder: holder.to_string(),
        };
        let response = self.control(&request).map_err(|e| for_board(e, board))?;
        self.done(response)
    }

    pub fn release(&self, board: &BoardId, holder: &str) -> Result<(), Error> {
        let request = Request::Release {
            board: board.clone(),
            holder: holder.to_string(),
        };
        let response = self.control(&request)?;
        self.done(response)
    }

    pub fn probe(
        &self,
        board: &BoardId,
        chip: &str,
        spans: &[Span],
        holder: Option<&str>,
    ) -> Result<Vec<Vec<u8>>, Error> {
        let request = Request::Probe {
            board: board.clone(),
            chip: chip.to_string(),
            spans: spans.to_vec(),
            holder: self.holder_or_client(holder),
        };
        match self.request(&request).map_err(|e| for_board(e, board))? {
            Response::Memory { hex } => hex
                .iter()
                .map(|text| {
                    unhex(text).ok_or_else(|| gone(&self.path, "it sent memory that is not hex"))
                })
                .collect(),
            other => Err(unexpected(&self.path, &other)),
        }
    }

    pub fn holder(&self, board: &BoardId) -> Result<Option<String>, Error> {
        match self.request(&Request::Holder {
            board: board.clone(),
        })? {
            Response::Holder { holder } => Ok(holder),
            other => Err(unexpected(&self.path, &other)),
        }
    }

    pub fn last_boot(&self, board: &BoardId) -> Result<Option<Sequenced>, Error> {
        match self.request(&Request::LastBoot {
            board: board.clone(),
        })? {
            Response::Boot { boot } => Ok(boot),
            other => Err(unexpected(&self.path, &other)),
        }
    }
}

impl Connection {
    fn send(&mut self, path: &Path, request: &Request) -> Result<(), Error> {
        let mut text =
            serde_json::to_string(request).map_err(|e| Error::CommandFailed(e.to_string()))?;
        text.push('\n');
        self.writer
            .write_all(text.as_bytes())
            .map_err(|e| gone(path, &e.to_string()))
    }

    fn receive(&mut self, path: &Path) -> Result<Response, Error> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => Err(gone(path, "the serving process closed the connection")),
            Ok(_) => serde_json::from_str(&line).map_err(|e| {
                gone(
                    path,
                    &format!("its answer was not hub protocol {} ({e})", wire::VERSION),
                )
            }),
            Err(e) => Err(gone(path, &e.to_string())),
        }
    }

    fn call(&mut self, path: &Path, request: &Request) -> Result<Response, Error> {
        self.send(path, request)?;
        match self.receive(path)? {
            Response::Error { error } => Err(failure(error)),
            response => Ok(response),
        }
    }
}

fn gone(path: &Path, detail: &str) -> Error {
    Error::HubUnreachable {
        path: path.display().to_string(),
        detail: detail.to_string(),
    }
}

fn unexpected(path: &Path, response: &Response) -> Error {
    let name = serde_json::to_value(response)
        .ok()
        .and_then(|value| value["response"].as_str().map(str::to_string))
        .unwrap_or_default();
    gone(path, &format!("it answered `{name}` out of turn"))
}

fn failure(report: ErrorReport) -> Error {
    Error::from_report(report)
}

fn for_session(error: Error, session: SessionId) -> Error {
    match error {
        Error::Remote(report) if report.code == ErrorCode::SessionClosed => {
            Error::SessionClosed(session.0)
        }
        other => other,
    }
}

fn for_board(error: Error, board: &BoardId) -> Error {
    match error {
        Error::Remote(report) if report.code == ErrorCode::BoardNotAttached => {
            Error::BoardNotAttached(board.to_string())
        }
        other => other,
    }
}
