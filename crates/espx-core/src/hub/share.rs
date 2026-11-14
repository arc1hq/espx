use super::{Attached, Cursor, Decoding, Hub, MonitorOptions, SessionId};
use crate::board::BoardId;
use crate::error::Error;
use std::sync::{Arc, PoisonError};

pub struct Attachment {
    hub: Arc<Hub>,
    attached: Attached,
}

impl Attachment {
    pub fn session(&self) -> SessionId {
        self.attached.session
    }

    pub fn joined(&self) -> bool {
        self.attached.joined
    }

    pub fn start(&self) -> Cursor {
        self.attached.start
    }

    pub fn decoding(&self) -> &Decoding {
        &self.attached.decoding
    }

    pub fn attached(&self) -> &Attached {
        &self.attached
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        let mut shares = self
            .hub
            .shares
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let session = self.attached.session;
        let left = shares.get_mut(&session).map_or(0, |count| {
            *count = count.saturating_sub(1);
            *count
        });
        if left == 0 {
            shares.remove(&session);
            self.hub.detach(session);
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
            attached,
        })
    }
}
