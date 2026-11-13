use super::{Cursor, Hub, MonitorOptions, SessionId};
use crate::board::BoardId;
use crate::error::Error;
use std::sync::{Arc, PoisonError};

pub struct Attachment {
    hub: Arc<Hub>,
    session: SessionId,
    joined: bool,
    start: Cursor,
}

impl Attachment {
    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn joined(&self) -> bool {
        self.joined
    }

    pub fn start(&self) -> Cursor {
        self.start
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        let mut shares = self
            .hub
            .shares
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let left = shares.get_mut(&self.session).map_or(0, |count| {
            *count = count.saturating_sub(1);
            *count
        });
        if left == 0 {
            shares.remove(&self.session);
            self.hub.detach(self.session);
        }
    }
}

impl Hub {
    pub fn share(
        self: &Arc<Hub>,
        board: &BoardId,
        options: MonitorOptions,
    ) -> Result<Attachment, Error> {
        let mut shares = self.shares.lock().unwrap_or_else(PoisonError::into_inner);
        let attached = self.open(board, options)?;
        *shares.entry(attached.session).or_default() += 1;
        Ok(Attachment {
            hub: Arc::clone(self),
            session: attached.session,
            joined: attached.joined,
            start: attached.start,
        })
    }
}
