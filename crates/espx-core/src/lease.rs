use crate::board::BoardId;
use crate::error::Error;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Lease {
    pub board: BoardId,
    pub holder: String,
}

#[derive(Default)]
pub struct Leases {
    held: Mutex<Vec<Lease>>,
}

impl Leases {
    fn lock(&self) -> MutexGuard<'_, Vec<Lease>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn acquire(&self, board: &BoardId, holder: &str) -> Result<bool, Error> {
        let mut held = self.lock();
        match held.iter().find(|lease| &lease.board == board) {
            Some(lease) if lease.holder == holder => Ok(false),
            Some(lease) => Err(leased(lease)),
            None => {
                held.push(Lease {
                    board: board.clone(),
                    holder: holder.to_string(),
                });
                Ok(true)
            }
        }
    }

    pub fn release(&self, board: &BoardId, holder: &str) -> Result<(), Error> {
        let mut held = self.lock();
        match held.iter().position(|lease| &lease.board == board) {
            Some(i) if held[i].holder == holder => {
                held.remove(i);
                Ok(())
            }
            Some(i) => Err(leased(&held[i])),
            None => Ok(()),
        }
    }

    pub fn holder(&self, board: &BoardId) -> Option<String> {
        self.lock()
            .iter()
            .find(|lease| &lease.board == board)
            .map(|lease| lease.holder.clone())
    }

    pub fn list(&self) -> Vec<Lease> {
        self.lock().clone()
    }
}

fn leased(lease: &Lease) -> Error {
    Error::BoardLeased {
        board: lease.board.to_string(),
        holder: lease.holder.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_board_has_one_holder_at_a_time() {
        let leases = Leases::default();
        let a = BoardId::from("58:8C:81:53:AD:2C");
        let b = BoardId::from("/dev/cu.usbserial-1");
        assert!(matches!(leases.acquire(&a, "alice"), Ok(true)));
        assert!(matches!(leases.acquire(&a, "alice"), Ok(false)));
        assert!(matches!(
            leases.acquire(&a, "bob"),
            Err(Error::BoardLeased { board, holder }) if board == "58:8C:81:53:AD:2C" && holder == "alice"
        ));
        assert!(matches!(leases.acquire(&b, "bob"), Ok(true)));
        assert_eq!(leases.holder(&a).as_deref(), Some("alice"));
        assert_eq!(leases.list().len(), 2);

        assert!(matches!(
            leases.release(&a, "bob"),
            Err(Error::BoardLeased { .. })
        ));
        assert!(leases.release(&a, "alice").is_ok());
        assert!(leases.release(&a, "alice").is_ok());
        assert_eq!(leases.holder(&a), None);
        assert_eq!(
            serde_json::to_string(&leases.list()[0]).unwrap(),
            r#"{"board":"/dev/cu.usbserial-1","holder":"bob"}"#
        );
    }
}
