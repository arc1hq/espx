use super::wire::{self, Request, Response};
use super::{Attachment, Hub, SessionId};
use crate::board::BoardId;
use crate::cargo::Project;
use crate::error::Error;
use crate::espflash::FlashOutput;
use crate::event::{hex, unhex};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const PRIVATE: u32 = 0o600;
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

pub struct Server {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    peers: Arc<Peers>,
    _lock: File,
}

#[derive(Default)]
struct Peers {
    next: AtomicU64,
    open: Mutex<HashMap<u64, UnixStream>>,
}

impl Peers {
    fn lock(&self) -> MutexGuard<'_, HashMap<u64, UnixStream>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Server {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.path);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        for stream in self.peers.lock().values() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        let _ = fs::remove_file(&self.path);
    }
}

fn lock_file(path: &Path) -> PathBuf {
    path.with_extension("lock")
}

fn staging(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!("{name}.{}", std::process::id()))
}

fn written(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::WriteFailed {
        path: path.display().to_string(),
        source,
    }
}

pub fn serve(hub: Arc<Hub>, path: &Path, name: &str) -> Result<Server, Error> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(written(dir))?;
    }
    let lock_path = lock_file(path);
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .mode(PRIVATE)
        .open(&lock_path)
        .map_err(written(&lock_path))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(Error::HubServed(path.display().to_string())),
        Err(TryLockError::Error(source)) => return Err(written(&lock_path)(source)),
    }
    let staged = staging(path);
    let _ = fs::remove_file(&staged);
    let listener = UnixListener::bind(&staged).map_err(written(&staged))?;
    let bound = fs::set_permissions(&staged, fs::Permissions::from_mode(PRIVATE))
        .and_then(|()| fs::rename(&staged, path));
    if let Err(source) = bound {
        let _ = fs::remove_file(&staged);
        return Err(written(path)(source));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let peers = Arc::new(Peers::default());
    let name: Arc<str> = Arc::from(name);
    let accept = {
        let stop = Arc::clone(&stop);
        let peers = Arc::clone(&peers);
        thread::Builder::new()
            .name("espx hub server".to_string())
            .spawn(move || accept(&listener, &hub, &name, &stop, &peers))
            .map_err(Error::Io)?
    };
    Ok(Server {
        path: path.to_path_buf(),
        stop,
        accept: Some(accept),
        peers,
        _lock: lock,
    })
}

fn accept(
    listener: &UnixListener,
    hub: &Arc<Hub>,
    name: &Arc<str>,
    stop: &AtomicBool,
    peers: &Arc<Peers>,
) {
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else {
            thread::sleep(ACCEPT_RETRY);
            continue;
        };
        let Ok(watched) = stream.try_clone() else {
            continue;
        };
        let id = peers.next.fetch_add(1, Ordering::SeqCst);
        peers.lock().insert(id, watched);
        let hub = Arc::clone(hub);
        let name = Arc::clone(name);
        let peers = Arc::clone(peers);
        let spawned = thread::Builder::new()
            .name("espx hub client".to_string())
            .spawn(move || {
                Peer::default().run(&hub, &name, stream);
                peers.lock().remove(&id);
            });
        if spawned.is_err() {
            thread::sleep(ACCEPT_RETRY);
        }
    }
}

#[derive(Default)]
struct Peer {
    attachments: HashMap<SessionId, Attachment>,
    leases: Vec<(BoardId, String)>,
}

struct Wire {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Wire {
    fn next(&mut self) -> Option<Result<Request, Error>> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&line).map_err(|e| {
                Error::CommandFailed(format!(
                    "the board hub could not read a request ({e}); this espx speaks hub protocol {}, so update the other espx to the same version",
                    wire::VERSION
                ))
            })),
        }
    }

    fn send(&mut self, response: &Response) -> bool {
        let Ok(mut text) = serde_json::to_string(response) else {
            return false;
        };
        text.push('\n');
        self.writer.write_all(text.as_bytes()).is_ok()
    }
}

impl Peer {
    fn run(mut self, hub: &Arc<Hub>, name: &str, stream: UnixStream) {
        let Ok(reader) = stream.try_clone() else {
            return;
        };
        let mut wire = Wire {
            reader: BufReader::new(reader),
            writer: stream,
        };
        while let Some(request) = wire.next() {
            let response = match request {
                Ok(request) => self
                    .answer(hub, name, request, &mut wire)
                    .unwrap_or_else(|e| Response::failed(&e)),
                Err(e) => Response::failed(&e),
            };
            if !wire.send(&response) {
                break;
            }
        }
        for (board, holder) in self.leases.drain(..) {
            let _ = hub.release(&board, &holder);
        }
    }

    fn answer(
        &mut self,
        hub: &Arc<Hub>,
        name: &str,
        request: Request,
        wire: &mut Wire,
    ) -> Result<Response, Error> {
        Ok(match request {
            Request::Hello { .. } => Response::Hello {
                server: name.to_string(),
                version: wire::VERSION,
            },
            Request::Boards => Response::Boards {
                boards: hub.boards(),
            },
            Request::Attach { board, options } => {
                let attachment = hub.share(&board, options)?;
                let attached = attachment.attached().clone();
                self.attachments
                    .entry(attached.session)
                    .or_insert(attachment);
                Response::Attached { attached }
            }
            Request::Detach { session } => {
                self.attachments.remove(&session);
                Response::Done
            }
            Request::Read {
                session,
                cursor,
                max,
                wait_ms,
                filter,
            } => {
                let wait = Duration::from_millis(wait_ms).min(wire::MAX_WAIT);
                let batch = hub.read(session, cursor, max, wait, &filter.filter()?)?;
                Response::Batch { batch }
            }
            Request::End { session } => Response::Cursor {
                cursor: hub.end(session)?,
            },
            Request::Write { board, hex } => done(hub.write(&board, &bytes(&hex)?))?,
            Request::Record { board, path, since } => {
                done(hub.record_since(&board, path.as_deref(), since))?
            }
            Request::Reset { board, holder } => done(hub.reset(&board, Some(&holder)))?,
            Request::Flash {
                board,
                project,
                options,
            } => {
                let project = Project::open(&project)?;
                hub.flash(&board, &project, options, &mut |output| {
                    wire.send(&match output {
                        FlashOutput::Line(text) => Response::Line {
                            text: text.to_string(),
                        },
                        FlashOutput::Written(written) => Response::Written { written },
                    });
                })?;
                Response::Done
            }
            Request::Borrow { board, holder } => {
                hub.borrow(&board, Some(&holder), |port| {
                    if wire.send(&Response::Borrowed { port: port.clone() }) {
                        let _ = wire.next();
                    }
                    Ok(())
                })?;
                Response::Done
            }
            Request::Return => {
                return Err(Error::CommandFailed(
                    "the board hub got a return without a borrow".to_string(),
                ))
            }
            Request::Lease { board, holder } => {
                let held = hub.holder(&board).as_deref() == Some(holder.as_str());
                hub.lease(&board, &holder)?;
                if !held {
                    self.leases.push((board, holder));
                }
                Response::Done
            }
            Request::Release { board, holder } => {
                hub.release(&board, &holder)?;
                self.leases
                    .retain(|(leased, by)| !(leased == &board && by == &holder));
                Response::Done
            }
            Request::Holder { board } => Response::Holder {
                holder: hub.holder(&board),
            },
            Request::Probe {
                board,
                chip,
                spans,
                holder,
            } => memory(hub, &board, &chip, &spans, &holder)?,
            Request::LastBoot { board } => Response::Boot {
                boot: hub.last_boot(&board),
            },
        })
    }
}

fn memory(
    hub: &Hub,
    board: &BoardId,
    chip: &str,
    spans: &[crate::probe::Span],
    holder: &str,
) -> Result<Response, Error> {
    let read = hub.probe(board, chip, spans, Some(holder))?;
    Ok(Response::Memory {
        hex: read.iter().map(|bytes| hex(bytes)).collect(),
    })
}

fn bytes(hex: &str) -> Result<Vec<u8>, Error> {
    unhex(hex)
        .ok_or_else(|| Error::CommandFailed("the board hub got bytes that are not hex".to_string()))
}

fn done(result: Result<(), Error>) -> Result<Response, Error> {
    result.map(|()| Response::Done)
}
