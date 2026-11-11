use crate::error::Error;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Lease {
    pub port: String,
    pub client: String,
}

struct Held {
    owner: usize,
    lease: Lease,
}

#[derive(Default)]
pub struct Leases {
    held: Mutex<Vec<Held>>,
}

impl Leases {
    fn lock(&self) -> MutexGuard<'_, Vec<Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn acquire(&self, port: &str, owner: usize, client: &str) -> Result<bool, Error> {
        let mut held = self.lock();
        match held.iter().find(|h| h.lease.port == port) {
            Some(h) if h.owner == owner => Ok(false),
            Some(h) => Err(Error::PortLeased {
                port: port.to_string(),
                client: h.lease.client.clone(),
            }),
            None => {
                held.push(Held {
                    owner,
                    lease: Lease {
                        port: port.to_string(),
                        client: client.to_string(),
                    },
                });
                Ok(true)
            }
        }
    }

    pub fn release(&self, port: &str, owner: usize) -> Result<(), Error> {
        let mut held = self.lock();
        match held.iter().position(|h| h.lease.port == port) {
            Some(i) if held[i].owner == owner => {
                held.remove(i);
                Ok(())
            }
            Some(i) => Err(Error::PortLeased {
                port: port.to_string(),
                client: held[i].lease.client.clone(),
            }),
            None => Ok(()),
        }
    }

    pub fn release_all(&self, owner: usize) {
        self.lock().retain(|h| h.owner != owner);
    }

    pub fn owner(&self, port: &str) -> Option<usize> {
        self.lock()
            .iter()
            .find(|h| h.lease.port == port)
            .map(|h| h.owner)
    }

    pub fn holder(&self, port: &str) -> Option<Lease> {
        self.lock()
            .iter()
            .find(|h| h.lease.port == port)
            .map(|h| h.lease.clone())
    }

    pub fn list(&self) -> Vec<Lease> {
        self.lock().iter().map(|h| h.lease.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_has_one_holder_at_a_time() {
        let leases = Leases::default();
        assert!(matches!(leases.acquire("/dev/a", 1, "alice"), Ok(true)));
        assert!(matches!(leases.acquire("/dev/a", 1, "alice"), Ok(false)));
        assert!(matches!(
            leases.acquire("/dev/a", 2, "bob"),
            Err(Error::PortLeased { port, client }) if port == "/dev/a" && client == "alice"
        ));
        assert!(matches!(leases.acquire("/dev/b", 2, "bob"), Ok(true)));
        assert_eq!(
            leases.holder("/dev/a").map(|l| l.client),
            Some("alice".to_string())
        );
        assert_eq!(leases.owner("/dev/a"), Some(1));
        assert_eq!(leases.owner("/dev/c"), None);
        assert_eq!(leases.list().len(), 2);

        assert!(matches!(
            leases.release("/dev/a", 2),
            Err(Error::PortLeased { .. })
        ));
        assert!(leases.release("/dev/a", 1).is_ok());
        assert!(leases.release("/dev/a", 1).is_ok());
        assert_eq!(leases.holder("/dev/a"), None);

        leases.release_all(2);
        assert!(leases.list().is_empty());
    }

    #[test]
    fn leases_serialize_flat() {
        let lease = Lease {
            port: "/dev/a".to_string(),
            client: "alice".to_string(),
        };
        assert_eq!(
            serde_json::to_string(&lease).unwrap(),
            r#"{"port":"/dev/a","client":"alice"}"#
        );
    }
}
