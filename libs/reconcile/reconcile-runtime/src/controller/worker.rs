//! Controller worker state machine for queue, cache, callbacks, and conflict retries.

use std::path::{Path, PathBuf};

use reconcile_queue::limiter::TokenBucket;

use super::{Config, Context, Handler, Outcome, work};
use crate::clock::Timer;
use crate::discovery::ResolvedKind;
use crate::failure::RuntimeError;
use crate::feed::Event;
use crate::scheduler::WorkQueue;
use crate::transport::ApiClient;
use crate::wire::identity::ResourceKey;
use crate::wire::object::Resource;
use crate::wire::store::Cache;

pub(super) struct State<H: Handler> {
    socket: PathBuf,
    kinds: Vec<ResolvedKind>,
    handler: H,
    queue: WorkQueue,
    cache: Cache,
    client: Option<ApiClient>,
    conflicts: TokenBucket,
}

impl<H: Handler> State<H> {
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
        let Ok(client) = connected(&mut self.client, &self.socket).await else {
            self.queue.requeue_backoff(&key, timer.now_ms());
            return;
        };
        let context = Context::new(client, kind.clone());
        let result = self.handler.reconcile(resource, context).await;

        match result {
            Ok(Outcome::Done) => self.queue.done(&key, timer.now_ms()),
            Ok(Outcome::RequeueAfter(duration)) => {
                let now = timer.now_ms();
                self.queue
                    .reschedule(&key, now, work::duration_ms(duration));
            }
            Ok(Outcome::RequeueImmediate) => {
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

async fn connected<'a>(
    slot: &'a mut Option<ApiClient>,
    socket: &Path,
) -> Result<&'a mut ApiClient, RuntimeError> {
    if slot.is_none() {
        let client = ApiClient::connect(socket).await?;
        *slot = Some(client);
    }

    slot.as_mut()
        .ok_or_else(|| RuntimeError::Other(String::from("client connection unavailable")))
}
