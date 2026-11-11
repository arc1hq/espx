mod methods;

use espx_core::error::Error;
use espx_core::event::Event;
use espx_core::lease::Leases;
use espx_core::paths;
use espx_core::rpc::{self, Notification};
use serde::Serialize;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

#[derive(Default)]
pub struct State {
    pub leases: Leases,
    next_client: AtomicUsize,
}

pub struct Client {
    pub id: usize,
    pub state: Arc<State>,
    pub closed: Arc<AtomicBool>,
    name: Mutex<String>,
    tx: Sender<String>,
}

impl Client {
    pub fn name(&self) -> String {
        self.name
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn rename(&self, name: String) {
        *self.name.lock().unwrap_or_else(PoisonError::into_inner) = name;
    }

    pub fn send(&self, message: &impl Serialize) -> Result<(), Error> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Error::Interrupted);
        }
        let text =
            serde_json::to_string(message).map_err(|e| Error::CommandFailed(e.to_string()))?;
        self.tx.send(text).map_err(|_| Error::Interrupted)
    }

    pub fn notify(&self, id: &Value, event: &Event) -> Result<(), Error> {
        self.send(&Notification::event(id, event.clone()))
    }
}

pub fn run(socket: Option<&str>, on_listening: impl FnOnce(&Path)) -> Result<(), Error> {
    let state = Arc::new(State::default());
    match socket {
        None => {
            connection(&state, std::io::stdin(), std::io::stdout());
            Ok(())
        }
        Some(path) => {
            let path = if path.is_empty() {
                paths::socket()
            } else {
                PathBuf::from(path)
            };
            listen(&state, &path, on_listening)
        }
    }
}

fn listen(state: &Arc<State>, path: &Path, on_listening: impl FnOnce(&Path)) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(Error::SocketBusy(path.display().to_string()));
        }
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    on_listening(path);
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let Ok(reader) = stream.try_clone() else {
            continue;
        };
        let state = Arc::clone(state);
        thread::spawn(move || connection(&state, reader, stream));
    }
    Ok(())
}

fn connection(state: &Arc<State>, reader: impl Read, writer: impl Write + Send + 'static) {
    let id = state.next_client.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = mpsc::channel::<String>();
    let writer = thread::spawn(move || write_lines(writer, &rx));
    let client = Arc::new(Client {
        id,
        state: Arc::clone(state),
        closed: Arc::new(AtomicBool::new(false)),
        name: Mutex::new(format!("client-{id}")),
        tx,
    });

    let mut handlers = Vec::new();
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match rpc::parse_request(line) {
            Ok(request) => {
                let client = Arc::clone(&client);
                handlers.push(thread::spawn(move || methods::handle(&client, &request)));
            }
            Err(response) => {
                let _ = client.send(&response);
            }
        }
    }

    client.closed.store(true, Ordering::SeqCst);
    state.leases.release_all(id);
    for handler in handlers {
        let _ = handler.join();
    }
    drop(client);
    let _ = writer.join();
}

fn write_lines(mut writer: impl Write, rx: &Receiver<String>) {
    for text in rx {
        let written = writer
            .write_all(text.as_bytes())
            .and_then(|()| writer.write_all(b"\n"))
            .and_then(|()| writer.flush());
        if written.is_err() {
            break;
        }
    }
}
