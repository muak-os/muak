//! Deterministic fake backend for pure Link executor tests.

use alloc::collections::{BTreeMap, BTreeSet};

use crate::backend::port::{BackendError, LinkBackend, LinkObservation};

/// Operation faults that can be injected into [`FakeBackend`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    /// Fail observation.
    Observe,
    /// Fail dummy creation.
    EnsureDummy,
    /// Fail deletion.
    Delete,
    /// Fail administrative state changes.
    SetUp,
    /// Fail MTU changes.
    SetMtu,
}

/// Recorded backend operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    /// Link observation.
    Observe {
        /// Observed link name.
        name: String,
    },
    /// Dummy creation.
    EnsureDummy {
        /// Created link name.
        name: String,
    },
    /// Link deletion.
    Delete {
        /// Deleted link name.
        name: String,
    },
    /// Administrative state change.
    SetUp {
        /// Changed link name.
        name: String,
        /// Requested administrative state.
        up: bool,
    },
    /// MTU change.
    SetMtu {
        /// Changed link name.
        name: String,
        /// Requested maximum transmission unit.
        mtu: u32,
    },
}

/// In-memory backend with deterministic link state and fault injection.
#[derive(Clone, Debug, Default)]
pub struct FakeBackend {
    links: BTreeMap<String, LinkObservation>,
    faults: BTreeSet<Fault>,
    calls: Vec<Call>,
}

impl FakeBackend {
    /// Creates an empty fake backend.
    #[must_use = "the backend must be used for convergence"]
    pub const fn new() -> Self {
        Self {
            links: BTreeMap::new(),
            faults: BTreeSet::new(),
            calls: Vec::new(),
        }
    }

    /// Seeds a link observation directly into the fake state.
    pub fn insert_link(&mut self, name: &str, observation: LinkObservation) {
        self.links.insert(String::from(name), observation);
    }

    /// Injects a persistent fault for the selected operation.
    pub fn inject_fault(&mut self, fault: Fault) {
        self.faults.insert(fault);
    }

    /// Clears every injected fault.
    pub fn clear_faults(&mut self) {
        self.faults.clear();
    }

    /// Returns the current observation for a link.
    #[must_use = "callers need the current fake state"]
    pub fn link(&self, name: &str) -> Option<&LinkObservation> {
        self.links.get(name)
    }

    /// Returns the recorded operation sequence.
    #[must_use = "callers need the operation history"]
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    fn fail(&self, fault: Fault) -> Result<(), BackendError> {
        if self.faults.contains(&fault) {
            return Err(BackendError::new(format!("injected {fault:?} failure")));
        }

        Ok(())
    }

    fn record(&mut self, call: Call) {
        self.calls.push(call);
    }
}

impl LinkBackend for FakeBackend {
    fn observe(&mut self, name: &str) -> Result<LinkObservation, BackendError> {
        self.record(Call::Observe {
            name: String::from(name),
        });
        self.fail(Fault::Observe)?;

        Ok(self.links.get(name).copied().unwrap_or(LinkObservation {
            exists: false,
            admin: false,
            mtu: None,
        }))
    }

    fn ensure_dummy(&mut self, name: &str) -> Result<(), BackendError> {
        self.record(Call::EnsureDummy {
            name: String::from(name),
        });
        self.fail(Fault::EnsureDummy)?;
        self.links
            .entry(String::from(name))
            .or_insert(LinkObservation {
                exists: true,
                admin: false,
                mtu: Some(1500),
            });

        Ok(())
    }

    fn delete(&mut self, name: &str) -> Result<(), BackendError> {
        self.record(Call::Delete {
            name: String::from(name),
        });
        self.fail(Fault::Delete)?;
        self.links.remove(name);

        Ok(())
    }

    fn set_up(&mut self, name: &str, up: bool) -> Result<(), BackendError> {
        self.record(Call::SetUp {
            name: String::from(name),
            up,
        });
        self.fail(Fault::SetUp)?;
        let link = self
            .links
            .get_mut(name)
            .ok_or_else(|| BackendError::new(format!("link {name} does not exist")))?;
        link.admin = up;

        Ok(())
    }

    fn set_mtu(&mut self, name: &str, mtu: u32) -> Result<(), BackendError> {
        self.record(Call::SetMtu {
            name: String::from(name),
            mtu,
        });
        self.fail(Fault::SetMtu)?;
        let link = self
            .links
            .get_mut(name)
            .ok_or_else(|| BackendError::new(format!("link {name} does not exist")))?;
        link.mtu = Some(mtu);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Call, FakeBackend, Fault};
    use crate::backend::port::{LinkBackend as _, LinkObservation};

    #[test]
    fn fake_operations_update_state_and_record_calls() {
        // ARRANGE
        let mut backend = FakeBackend::new();

        // ACT
        backend.ensure_dummy("dummy0").unwrap();
        backend.set_mtu("dummy0", 1400).unwrap();
        backend.set_up("dummy0", true).unwrap();
        let observed = backend.observe("dummy0").unwrap();
        backend.delete("dummy0").unwrap();
        let missing = backend.observe("dummy0").unwrap();

        // ASSERT
        assert_eq!(
            observed,
            LinkObservation {
                exists: true,
                admin: true,
                mtu: Some(1400)
            }
        );
        assert!(!missing.exists);
        assert_eq!(backend.link("dummy0"), None);
        assert!(backend.calls().iter().any(|call| matches!(
            call,
            Call::SetMtu { name, mtu } if name == "dummy0" && *mtu == 1400
        )));
    }

    #[test]
    fn injected_fault_fails_matching_operation_until_cleared() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.inject_fault(Fault::SetUp);
        backend.ensure_dummy("dummy0").unwrap();

        // ACT
        let failed = backend.set_up("dummy0", true);
        backend.clear_faults();
        let recovered = backend.set_up("dummy0", true);

        // ASSERT
        assert!(failed.is_err());
        recovered.unwrap();
        assert!(backend.link("dummy0").unwrap().admin);
    }

    #[test]
    fn injected_faults_cover_every_backend_operation() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.ensure_dummy("dummy0").unwrap();
        for fault in [
            Fault::Observe,
            Fault::EnsureDummy,
            Fault::Delete,
            Fault::SetUp,
            Fault::SetMtu,
        ] {
            backend.inject_fault(fault);
        }

        // ACT
        let observe = backend.observe("dummy0");
        let ensure = backend.ensure_dummy("dummy0");
        let delete = backend.delete("dummy0");
        let set_up = backend.set_up("dummy0", true);
        let set_mtu = backend.set_mtu("dummy0", 1400);

        // ASSERT
        assert_eq!(observe.unwrap_err().detail(), "injected Observe failure");
        assert_eq!(ensure.unwrap_err().detail(), "injected EnsureDummy failure");
        assert_eq!(delete.unwrap_err().detail(), "injected Delete failure");
        assert_eq!(set_up.unwrap_err().detail(), "injected SetUp failure");
        assert_eq!(set_mtu.unwrap_err().detail(), "injected SetMtu failure");
        assert_eq!(
            backend.link("dummy0"),
            Some(&LinkObservation {
                exists: true,
                admin: false,
                mtu: Some(1500)
            })
        );
    }

    #[test]
    fn mutating_missing_link_reports_error() {
        // ARRANGE
        let mut backend = FakeBackend::new();

        // ACT
        let set_up = backend.set_up("missing0", true);
        let set_mtu = backend.set_mtu("missing0", 1400);

        // ASSERT
        assert!(set_up.is_err());
        assert!(set_mtu.is_err());
    }
}
