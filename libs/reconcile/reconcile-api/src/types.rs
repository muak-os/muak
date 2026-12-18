//! Service configuration, list queries, and persistence hooks.

use core::time::Duration;

use reconcile_store::failure::PersistError;
use reconcile_store::types::MAX_LIST_LIMIT;
use serde_json::Value;

/// Optimistic concurrency pins checked before a mutation.
pub type Precondition = reconcile_store::types::Precondition;

/// Request and listing limits enforced by the service and transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Maximum request body size in bytes.
    pub max_body_bytes: usize,
    /// Maximum list `limit`; [`crate::api::Api::with_limits`] clamps it to `1..=1000` to match the store.
    pub max_list_limit: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body_bytes: 0x0010_0000,
            max_list_limit: MAX_LIST_LIMIT,
        }
    }
}

/// Heartbeat and lifetime bounds for watch streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchPolicy {
    /// Interval after which an idle watch emits a bookmark.
    pub heartbeat: Duration,
    /// Maximum duration of one watch stream before it closes.
    pub max_lifetime: Duration,
}

impl Default for WatchPolicy {
    fn default() -> Self {
        Self {
            heartbeat: Duration::from_secs(30),
            max_lifetime: Duration::from_mins(30),
        }
    }
}

/// Query parameters accepted by [`crate::api::Api::list`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListQuery {
    /// Maximum number of items to return.
    pub limit: Option<usize>,
    /// Name after which to resume paging.
    pub continue_token: Option<String>,
    /// Whether to include computed print columns.
    pub columns: bool,
}

/// Persistence sink invoked with the canonical snapshot before each commit.
pub trait Persistence: Send + Sync {
    /// Validates and stores one canonical snapshot; failure aborts the mutation.
    ///
    /// # Errors
    ///
    /// Returns [`PersistError`] when the snapshot cannot be persisted.
    fn save(&self, snapshot: &Value) -> Result<(), PersistError>;
}

/// Default persistence sink that accepts every snapshot without side effects.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPersistence;

impl Persistence for NoPersistence {
    fn save(&self, _snapshot: &Value) -> Result<(), PersistError> {
        Ok(())
    }
}
