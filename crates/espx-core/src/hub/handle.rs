use super::remote::Remote;
use super::serve::{serve, Server};
use super::wire::Attached;
use super::{
    Attachment, Batch, BoardState, Cursor, Filter, FlashOptions, Hub, MonitorOptions, Sequenced,
    SessionId, Since,
};
use crate::board::BoardId;
use crate::cargo::Project;
use crate::error::Error;
use crate::espflash::{FlashOutput, Port};
use crate::paths;
use crate::probe::Span;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct Handle {
    kind: Kind,
}

enum Kind {
    Local {
        hub: Arc<Hub>,
        attachments: Mutex<HashMap<SessionId, Attachment>>,
    },
    Remote(Remote),
}

impl Handle {
    pub fn local(hub: Arc<Hub>) -> Handle {
        Handle {
            kind: Kind::Local {
                hub,
                attachments: Mutex::new(HashMap::new()),
            },
        }
    }

    pub fn remote(remote: Remote) -> Handle {
        Handle {
            kind: Kind::Remote(remote),
        }
    }

    pub fn connect(client: &str) -> Handle {
        Handle::connect_at(&paths::hub_socket(), client, || Arc::new(Hub::new()))
    }

    pub fn connect_at(path: &Path, client: &str, local: impl FnOnce() -> Arc<Hub>) -> Handle {
        match Remote::connect(path, client) {
            Ok(remote) => Handle::remote(remote),
            Err(_) => Handle::local(local()),
        }
    }

    pub fn hub(&self) -> Option<&Arc<Hub>> {
        match &self.kind {
            Kind::Local { hub, .. } => Some(hub),
            Kind::Remote(_) => None,
        }
    }

    pub fn server(&self) -> Option<&str> {
        match &self.kind {
            Kind::Local { .. } => None,
            Kind::Remote(remote) => Some(remote.server()),
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self.kind, Kind::Remote(_))
    }

    pub fn alive(&self) -> bool {
        match &self.kind {
            Kind::Local { .. } => true,
            Kind::Remote(remote) => remote.alive(),
        }
    }

    pub fn serve(&self, name: &str) -> Result<Server, Error> {
        self.serve_at(&paths::hub_socket(), name)
    }

    pub fn serve_at(&self, path: &Path, name: &str) -> Result<Server, Error> {
        match &self.kind {
            Kind::Local { hub, .. } => serve(Arc::clone(hub), path, name),
            Kind::Remote(_) => Err(Error::HubServed(path.display().to_string())),
        }
    }

    fn attachments(&self) -> Option<MutexGuard<'_, HashMap<SessionId, Attachment>>> {
        match &self.kind {
            Kind::Local { attachments, .. } => {
                Some(attachments.lock().unwrap_or_else(PoisonError::into_inner))
            }
            Kind::Remote(_) => None,
        }
    }

    pub fn boards(&self) -> Result<Vec<BoardState>, Error> {
        match &self.kind {
            Kind::Local { hub, .. } => Ok(hub.boards()),
            Kind::Remote(remote) => remote.boards(),
        }
    }

    pub fn attach(&self, board: &BoardId, options: MonitorOptions) -> Result<Attached, Error> {
        match &self.kind {
            Kind::Local { hub, .. } => {
                let attachment = hub.share(board, options)?;
                let attached = attachment.attached().clone();
                if let Some(mut attachments) = self.attachments() {
                    attachments.entry(attached.session).or_insert(attachment);
                }
                Ok(attached)
            }
            Kind::Remote(remote) => remote.attach(board, options),
        }
    }

    pub fn detach(&self, session: SessionId) {
        match &self.kind {
            Kind::Local { .. } => {
                let attachment = self
                    .attachments()
                    .and_then(|mut attachments| attachments.remove(&session));
                drop(attachment);
            }
            Kind::Remote(remote) => {
                let _ = remote.detach(session);
            }
        }
    }

    pub fn read(
        &self,
        session: SessionId,
        cursor: Cursor,
        max: usize,
        wait: std::time::Duration,
        filter: &Filter,
    ) -> Result<Batch, Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.read(session, cursor, max, wait, filter),
            Kind::Remote(remote) => remote.read(session, cursor, max, wait, filter),
        }
    }

    pub fn end(&self, session: SessionId) -> Result<Cursor, Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.end(session),
            Kind::Remote(remote) => remote.end(session),
        }
    }

    pub fn write(&self, board: &BoardId, data: &[u8]) -> Result<(), Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.write(board, data),
            Kind::Remote(remote) => remote.write(board, data),
        }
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
        match &self.kind {
            Kind::Local { hub, .. } => hub.record_since(board, path, since),
            Kind::Remote(remote) => remote.record_since(board, path, since),
        }
    }

    pub fn reset(&self, board: &BoardId, holder: Option<&str>) -> Result<(), Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.reset(board, holder),
            Kind::Remote(remote) => remote.reset(board, holder),
        }
    }

    pub fn flash(
        &self,
        board: &BoardId,
        project: &Project,
        options: FlashOptions,
        sink: &mut dyn FnMut(FlashOutput),
    ) -> Result<(), Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.flash(board, project, options, sink),
            Kind::Remote(remote) => remote.flash(board, project, options, sink),
        }
    }

    pub fn borrow<T>(
        &self,
        board: &BoardId,
        holder: Option<&str>,
        work: impl FnOnce(&Port) -> Result<T, Error>,
    ) -> Result<T, Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.borrow(board, holder, work),
            Kind::Remote(remote) => remote.borrow(board, holder, work),
        }
    }

    pub fn probe(
        &self,
        board: &BoardId,
        chip: &str,
        spans: &[Span],
        holder: Option<&str>,
    ) -> Result<Vec<Vec<u8>>, Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.probe(board, chip, spans, holder),
            Kind::Remote(remote) => remote.probe(board, chip, spans, holder),
        }
    }

    pub fn lease(&self, board: &BoardId, holder: &str) -> Result<(), Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.lease(board, holder),
            Kind::Remote(remote) => remote.lease(board, holder),
        }
    }

    pub fn release(&self, board: &BoardId, holder: &str) -> Result<(), Error> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.release(board, holder),
            Kind::Remote(remote) => remote.release(board, holder),
        }
    }

    pub fn holder(&self, board: &BoardId) -> Option<String> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.holder(board),
            Kind::Remote(remote) => remote.holder(board).ok().flatten(),
        }
    }

    pub fn last_boot(&self, board: &BoardId) -> Option<Sequenced> {
        match &self.kind {
            Kind::Local { hub, .. } => hub.last_boot(board),
            Kind::Remote(remote) => remote.last_boot(board).ok().flatten(),
        }
    }
}
