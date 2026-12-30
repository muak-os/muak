//! Wire vocabulary, catalog, and transport-neutral resource operations for the reconcile API.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod catalog;
pub mod error;
pub mod ops;
pub mod path;
pub mod wire;

use core::future::Future;

use serde_json::Value;

use crate::path::Target;
use crate::wire::identity::Precondition;

/// Raw line stream used for NDJSON watch events.
pub trait WatchLines {
    /// Transport error returned by the line stream.
    type Error;

    /// Reads the next line, returning `None` at end of stream.
    fn next_line(&mut self) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
}

/// Transport-neutral raw JSON operations for the reconcile API.
pub trait ResourceClient {
    /// Transport error returned by client operations.
    type Error;
    /// Line stream returned by watch operations.
    type Watch: WatchLines<Error = Self::Error>;

    /// Posts an apply body and returns the raw apply response payload.
    fn apply(&mut self, body: &[u8]) -> impl Future<Output = Result<Value, Self::Error>> + Send;

    /// Fetches the raw catalog payload from `GET /apis`.
    fn catalog(&mut self) -> impl Future<Output = Result<Value, Self::Error>> + Send;

    /// Deletes a resource with optional preconditions and returns the raw delete payload.
    fn delete_resource(
        &mut self,
        target: Target<'_>,
        pins: Option<Precondition>,
    ) -> impl Future<Output = Result<Value, Self::Error>> + Send;

    /// Fetches the raw resource payload with optional computed columns.
    fn get_resource(
        &mut self,
        target: Target<'_>,
        columns: bool,
    ) -> impl Future<Output = Result<Value, Self::Error>> + Send;

    /// Fetches one raw list page with an explicit limit and optional continue token.
    fn list_page(
        &mut self,
        api_version: &str,
        collection: &str,
        limit: usize,
        columns: bool,
        continue_token: Option<&str>,
    ) -> impl Future<Output = Result<Value, Self::Error>> + Send;

    /// Replaces resource finalizers with pinned preconditions and returns the raw payload.
    fn update_finalizers(
        &mut self,
        target: Target<'_>,
        pins: Precondition,
        finalizers: &[String],
    ) -> impl Future<Output = Result<Value, Self::Error>> + Send;

    /// Replaces full resource status with pinned preconditions and returns the raw payload.
    fn update_status(
        &mut self,
        target: Target<'_>,
        pins: Precondition,
        observed_generation: u64,
        status: &Value,
    ) -> impl Future<Output = Result<Value, Self::Error>> + Send;

    /// Opens a raw NDJSON watch stream from a resource version cursor.
    ///
    /// The target name is ignored because watch streams are collection-scoped.
    fn watch(
        &mut self,
        target: Target<'_>,
        from: u64,
    ) -> impl Future<Output = Result<Self::Watch, Self::Error>> + Send;
}
