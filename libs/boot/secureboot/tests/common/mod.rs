//! Fake firmware variable store shared by the Secure Boot integration tests.

use core::cell::RefCell;
use core::convert::Infallible;

use secureboot::variable::{Id, Store, Update};

// Payload chunk size used to exercise streaming reads.
const CHUNK_SIZE: usize = 3;

/// Fake firmware variable store backed by an in-memory list.
pub(crate) struct Fake {
    variables: RefCell<Vec<(Id, Vec<u8>)>>,
}

impl Fake {
    /// Builds an empty, available store.
    #[must_use = "dropping it discards the fake firmware state"]
    pub(crate) const fn ready() -> Self {
        Self {
            variables: RefCell::new(Vec::new()),
        }
    }

    /// Seeds a variable as if firmware had already committed it.
    #[must_use = "dropping it discards the seeded variable"]
    pub(crate) fn with(self, id: Id, payload: Vec<u8>) -> Self {
        self.variables.borrow_mut().push((id, payload));
        self
    }
}

impl Store for Fake {
    type Error = Infallible;

    fn exists(&self, id: &Id) -> bool {
        self.variables.borrow().iter().any(|entry| entry.0 == *id)
    }

    fn is_available(&self) -> bool {
        true
    }

    fn is_boot(&self) -> bool {
        true
    }

    fn prepare(&self) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn read(&self, id: &Id, visit: &mut dyn FnMut(&[u8]) -> bool) -> Result<bool, Infallible> {
        let payload = self
            .variables
            .borrow()
            .iter()
            .find(|entry| entry.0 == *id)
            .map(|entry| entry.1.clone());

        let Some(payload) = payload else {
            return Ok(false);
        };

        let _completed = payload.chunks(CHUNK_SIZE).all(visit);

        Ok(true)
    }

    fn write(&self, _update: Update<'_>) -> Result<(), Infallible> {
        Ok(())
    }
}
