//! Daemon lifecycle: store, driver, shared handle and resource API.

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;
use std::path::Path;
use std::sync::Mutex;

use reconcile_api::api::StoreService;
use reconcile_api::server::ServeError;
use reconcile_api::transport::Api;
use reconcile_core::meta::Timestamp;
use reconcile_core::registry::Registry;
use reconcile_runtime::clock::Clock as _;
use reconcile_runtime::engine::driver::Driver;
use reconcile_store::in_memory::MemoryStore;
use reconcile_store::store::Store as _;
use tokio::task::JoinHandle;

use crate::load::documents;
use crate::runtime::build;
use crate::time::{SystemClock, SystemNow};

/// Socket the resource API listens on.
pub const SOCKET_PATH: &str = "/run/muak/reconciled.sock";

const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

static FINALIZERS: [&str; 1] = [net_controller::logic::FINALIZER];

/// Running daemon: shared store, resource API and reconciliation driver.
pub struct Reconciled {
    store: Arc<Mutex<MemoryStore>>,
    api: Arc<Api<Arc<Mutex<MemoryStore>>>>,
    driver: Driver,
    clock: SystemClock,
}

impl Reconciled {
    /// Starts the daemon: loads documents, builds the store, API and driver.
    ///
    /// # Errors
    ///
    /// Returns an error when the documents cannot be loaded or applied, or
    /// when the runtime cannot sync.
    pub fn start(path: &Path) -> anyhow::Result<Self> {
        let registry = Registry::new(net_resource::definition::DEFINITIONS);
        let documents = documents(path, registry)?;
        let mut store = MemoryStore::new(registry);
        store.apply(&documents, Timestamp::new(0))?;
        let shared = Arc::new(Mutex::new(store));
        let api = Arc::new(Api::new(
            StoreService::new(Arc::clone(&shared)),
            registry,
            &net_resource::wire::SPECS,
            &net_resource::wire::STATUSES,
            &FINALIZERS,
            Box::new(SystemNow::new()),
            Mutex::new(Vec::new()),
        ));
        let runtime = build(Box::new(Arc::clone(&shared)), registry);
        let mut driver = Driver::new(runtime);
        let clock = SystemClock::new();
        driver.sync(&clock)?;

        Ok(Self {
            store: shared,
            api,
            driver,
            clock,
        })
    }

    /// Returns a clone of the shared resource API.
    #[must_use = "the API must be served"]
    pub fn api(&self) -> Arc<Api<Arc<Mutex<MemoryStore>>>> {
        Arc::clone(&self.api)
    }

    /// Returns the shared store.
    ///
    /// Exposed for tests and diagnostics.
    #[must_use = "the store must be inspected"]
    pub fn store(&self) -> Arc<Mutex<MemoryStore>> {
        Arc::clone(&self.store)
    }

    /// Runs one runtime tick.
    ///
    /// # Errors
    ///
    /// Returns an error when the tick fails.
    pub fn tick(&mut self) -> anyhow::Result<()> {
        // The first-slice runtime has no controllers and never requests a
        // runtime-initiated shutdown, so the work flag is ignored.
        let _worked = self.driver.tick(&self.clock)?;

        Ok(())
    }

    /// Aborts the server, then drains the driver before the shutdown grace.
    ///
    /// # Errors
    ///
    /// Returns an error when the driver cannot drain in time.
    pub fn shutdown(&mut self, server: JoinHandle<Result<(), ServeError>>) -> anyhow::Result<()> {
        server.abort();
        drop(server);
        let deadline = self
            .clock
            .now()
            .checked_add(SHUTDOWN_GRACE)
            .unwrap_or_else(|| self.clock.now());
        self.driver.shutdown(&self.clock, deadline)?;

        Ok(())
    }
}
