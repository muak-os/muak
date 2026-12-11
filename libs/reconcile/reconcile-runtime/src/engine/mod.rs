//! Controller runtime: registration, sync, ticking and ordered shutdown.

mod apply;
pub mod driver;
pub mod errors;
mod reconcile;
mod route;
mod sync;
mod tick;

use core::time::Duration;
use std::time::Instant;

use reconcile_core::key::Key;
use reconcile_core::meta::ResourceVersion;
use reconcile_core::registry::Registry;
use reconcile_queue::backoff::Exponential;
use reconcile_queue::jobs::{WorkQueue, WorkQueueConfig};
use reconcile_queue::throttle::ExponentialRateLimiter;
use reconcile_store::events::WatchStream;
use reconcile_store::store::Store;

use self::errors::DriverError;
use crate::audit::JournalSink;
use crate::clock::Clock;
use crate::effects::Executor;
use crate::handles::ControllerHandle;
use crate::observer::Observer;

/// Runtime that owns the controllers, queues, watches and executors.
pub struct ControllerRuntime {
    store: Box<dyn Store>,
    registry: Registry,
    controllers: Vec<Box<dyn ControllerHandle>>,
    queues: Vec<WorkQueue<Key>>,
    limiters: Vec<ExponentialRateLimiter<Key, Exponential>>,
    watches: Vec<Vec<WatchStream>>,
    executor: Box<dyn Executor>,
    observer: Box<dyn Observer>,
    journal: Box<dyn JournalSink>,
    next_reconcile_id: u64,
    synced: bool,
    shutdown: bool,
}

impl ControllerRuntime {
    /// Builds an empty runtime over the shared services.
    #[must_use = "the runtime must be driven"]
    pub const fn new(
        store: Box<dyn Store>,
        registry: Registry,
        executor: Box<dyn Executor>,
        observer: Box<dyn Observer>,
        journal: Box<dyn JournalSink>,
    ) -> Self {
        Self {
            store,
            registry,
            controllers: Vec::new(),
            queues: Vec::new(),
            limiters: Vec::new(),
            watches: Vec::new(),
            executor,
            observer,
            journal,
            next_reconcile_id: 0,
            synced: false,
            shutdown: false,
        }
    }

    /// Registers a controller and opens one watch per input kind.
    ///
    /// [`Concurrency::Parallel`](crate::definitions::Concurrency::Parallel) is
    /// treated as serial in the first slice.
    pub fn register(&mut self, controller: Box<dyn ControllerHandle>) {
        let definition = *controller.definition();
        let queue = WorkQueue::new(WorkQueueConfig {
            max_retries: definition.rate_limiter.max_retries,
            ..WorkQueueConfig::default()
        });
        let limiter = ExponentialRateLimiter::new(Exponential::new(
            definition.rate_limiter.base,
            definition.rate_limiter.cap,
        ));
        let watches = definition
            .inputs
            .iter()
            .map(|kind| self.store.watch(*kind, ResourceVersion::default()))
            .collect();

        self.controllers.push(controller);
        self.queues.push(queue);
        self.limiters.push(limiter);
        self.watches.push(watches);
        self.synced = false;
    }

    /// Returns the registry this runtime was built with.
    #[must_use = "the registry must be inspected or used"]
    pub const fn registry(&self) -> Registry {
        self.registry
    }

    /// Waits for every watch to replay its initial state.
    ///
    /// # Errors
    ///
    /// Returns [`DriverError::SyncFailed`] when a watch disconnects and
    /// [`DriverError::SyncTimeout`] when a watch misses its controller
    /// deadline.
    pub fn sync(&mut self, clock: &dyn Clock) -> Result<(), DriverError> {
        if self.synced {
            return Ok(());
        }
        sync::all(self, clock)?;
        self.synced = true;

        Ok(())
    }

    /// Drains watch events and reconciles at most one key per controller.
    ///
    /// Returns whether the tick did any work.
    ///
    /// # Errors
    ///
    /// Returns [`DriverError::Queue`] or [`DriverError::Store`] when routing or
    /// applying a result fails.
    pub fn tick(&mut self, clock: &dyn Clock) -> Result<bool, DriverError> {
        if !self.synced {
            return Ok(false);
        }
        tick::pass(self, clock)
    }

    /// Stops the inputs and drains every queue before `deadline`.
    ///
    /// Drains ready and delayed queue work; a pending delayed requeue that
    /// outlives the deadline yields `ShutdownTimeout`.
    ///
    /// # Errors
    ///
    /// Returns [`DriverError::ShutdownTimeout`] when the deadline passes before
    /// the queues drain and propagates any error a tick returns.
    pub fn shutdown(&mut self, clock: &dyn Clock, deadline: Instant) -> Result<(), DriverError> {
        self.shutdown = true;
        self.synced = true;
        for queue in &self.queues {
            queue.shutdown(true);
        }
        self.watches.clear();

        while !self.is_drained() {
            self.wait(clock, deadline)?;
        }

        Ok(())
    }

    /// Returns whether shutdown started.
    #[must_use = "the shutdown state must be inspected"]
    pub const fn is_shutdown(&self) -> bool {
        self.shutdown
    }

    /// Returns whether every queue finished draining.
    #[must_use = "the drained state must be inspected"]
    pub fn is_drained(&self) -> bool {
        self.queues.iter().all(WorkQueue::is_drained)
    }

    /// Returns the earliest queue deadline, if any.
    ///
    /// Only queue deadlines are scheduled in the first slice; controller and
    /// observer wake hints are reserved for later steps.
    #[must_use = "the wake deadline must be inspected"]
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let mut next = None;
        for queue in &self.queues {
            next = earliest(next, queue.next_wake(now));
        }

        next
    }

    fn wait(&mut self, clock: &dyn Clock, deadline: Instant) -> Result<(), DriverError> {
        if clock.now() >= deadline {
            return Err(DriverError::ShutdownTimeout);
        }
        if !self.tick(clock)? {
            clock.sleep(Duration::from_millis(1));
        }

        Ok(())
    }
}

fn earliest(current: Option<Instant>, candidate: Option<Instant>) -> Option<Instant> {
    match current {
        Some(left) => Some(match candidate {
            Some(right) => left.min(right),
            None => left,
        }),
        None => candidate,
    }
}
