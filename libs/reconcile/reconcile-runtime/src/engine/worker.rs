//! Shared worker state machine for queue, cache, callbacks, and conflict retries.

use std::path::PathBuf;

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::identity::ResourceKey;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::error::ClientError as RuntimeError;
use reconcile_client_unix::transport::ApiClient;
use reconcile_queue::limiter::TokenBucket;

use super::{Config, Step, Worker, work};
use crate::cache::Cache;
use crate::clock::Timer;
use crate::feed::{Event, connected};
use crate::scheduler::WorkQueue;

pub(super) struct State<H: Worker> {
    socket: PathBuf,
    kinds: Vec<ResolvedKind>,
    handler: H,
    queue: WorkQueue,
    cache: Cache,
    client: Option<ApiClient>,
    conflicts: TokenBucket,
}

impl<H: Worker> State<H> {
    pub(super) const fn new(
        socket: PathBuf,
        kinds: Vec<ResolvedKind>,
        config: &Config,
        handler: H,
        now_ms: u64,
    ) -> Self {
        Self {
            socket,
            kinds,
            handler,
            queue: WorkQueue::new(
                config.queue_capacity,
                config.base_delay_ms,
                config.max_delay_ms,
                config.max_attempts,
            ),
            cache: Cache::new(),
            client: None,
            conflicts: TokenBucket::new(
                config.conflict_rate_per_sec,
                config.conflict_burst,
                now_ms,
            ),
        }
    }

    pub(super) fn apply_event(&mut self, event: &Event, now_ms: u64) {
        work::apply_event(event, &mut self.cache, &mut self.queue, now_ms);
    }

    pub(super) fn pop_ready(&mut self, now_ms: u64) -> Option<ResourceKey> {
        self.queue.pop_ready(now_ms)
    }

    pub(super) fn next_due_ms(&self, now_ms: u64) -> Option<u64> {
        self.queue.next_due_ms(now_ms)
    }

    pub(super) async fn process_key<T: Timer>(&mut self, key: ResourceKey, timer: &mut T) {
        let Some(kind) = work::find_kind(&self.kinds, &key) else {
            self.queue.done(&key, timer.now_ms());
            return;
        };
        let Some(resource) = self.resolve_resource(&key, &kind, timer).await else {
            return;
        };
        let result = self
            .handler
            .process(resource, &kind, &mut self.client, &self.socket)
            .await;

        match result {
            Ok(Step::Done) => self.queue.done(&key, timer.now_ms()),
            Ok(Step::RequeueAfter(duration)) => {
                let now = timer.now_ms();
                self.queue
                    .reschedule(&key, now, work::duration_ms(duration));
            }
            Ok(Step::RequeueImmediate) => {
                let now = timer.now_ms();
                self.queue.reschedule(&key, now, 0);
            }
            Err(error) if error.is_conflict() => {
                self.handle_conflict(key, kind, timer).await;
            }
            Err(error) if error.is_not_found() => {
                self.cache.remove(&key);
                self.queue.done(&key, timer.now_ms());
            }
            Err(error) => {
                self.on_error(&key, &error, timer.now_ms());
            }
        }
    }

    async fn resolve_resource<T: Timer>(
        &mut self,
        key: &ResourceKey,
        kind: &ResolvedKind,
        timer: &mut T,
    ) -> Option<Resource> {
        if let Some(resource) = self.cache.get(key) {
            return Some(resource.clone());
        }
        if !H::FETCH_MISSING {
            self.cache.remove(key);
            self.queue.done(key, timer.now_ms());
            return None;
        }

        match self.fetch_latest(kind, &key.name).await {
            Ok(Some(resource)) => {
                self.cache.insert(key.clone(), resource.clone());
                Some(resource)
            }
            Ok(None) => {
                self.cache.remove(key);
                self.queue.done(key, timer.now_ms());
                None
            }
            Err(error) => {
                self.on_error(key, &error, timer.now_ms());
                None
            }
        }
    }

    async fn handle_conflict<T: Timer>(
        &mut self,
        key: ResourceKey,
        kind: ResolvedKind,
        timer: &mut T,
    ) {
        match self.fetch_latest(&kind, &key.name).await {
            Ok(Some(resource)) => {
                self.cache.insert(key.clone(), resource);
                let now = timer.now_ms();
                self.queue.requeue_conflict(&key, now, &mut self.conflicts);
            }
            Ok(None) => {
                self.cache.remove(&key);
                self.queue.done(&key, timer.now_ms());
            }
            Err(error) => {
                self.on_error(&key, &error, timer.now_ms());
            }
        }
    }

    fn on_error(&mut self, key: &ResourceKey, error: &RuntimeError, now_ms: u64) {
        self.clear_io(error);
        self.queue.requeue_backoff(key, now_ms);
    }

    fn clear_io(&mut self, error: &RuntimeError) {
        if matches!(error, RuntimeError::Io(_)) {
            self.client = None;
        }
    }

    async fn fetch_latest(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
    ) -> Result<Option<Resource>, RuntimeError> {
        let client = connected(&mut self.client, &self.socket).await?;
        let result = client.get_resource(kind, name).await;

        match result {
            Ok(resource) => Ok(Some(resource)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => {
                self.clear_io(&error);
                Err(error)
            }
        }
    }
}
