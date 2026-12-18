//! HTTP/2 Unix socket client wrapper with generic reconcile API helpers.

mod paging;
mod path;
mod read;
mod response;
mod write;

use alloc::collections::BTreeMap;
use std::path::Path;

use reconcile_api_unix::client::{Client, LineStream};
use serde_json::Value;

use crate::discovery::{Catalog, ResolvedKind};
use crate::failure::RuntimeError;
use crate::wire::identity::{Precondition, ResourceKey};
use crate::wire::object::Resource;

/// One parsed list page.
#[derive(Clone, Debug, PartialEq)]
pub struct ListPage {
    /// Resources returned on this page.
    pub items: Vec<Resource>,
    /// Snapshot global resource version returned by the server.
    pub resource_version: u64,
    /// Token used to request the next page when more items remain.
    pub continue_token: Option<String>,
}

/// Complete list snapshot collected across all pages.
#[derive(Clone, Debug, PartialEq)]
pub struct ListSnapshot {
    /// All listed resources keyed by full identity.
    pub items: BTreeMap<ResourceKey, Resource>,
    /// Snapshot cursor from the earliest page version so paging-time events replay.
    pub resource_version: u64,
}

/// Connected reconcile API client requiring literal URI-safe ASCII resource names and tokens.
pub struct ApiClient {
    client: Client,
}

impl ApiClient {
    /// Connects to the reconcile API socket.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::Io`] when the socket cannot be connected or the handshake fails.
    pub async fn connect<P: AsRef<Path>>(path: P) -> Result<Self, RuntimeError> {
        let client = Client::connect(path).await?;

        Ok(Self { client })
    }

    /// Wraps an already connected raw client.
    #[must_use = "creates a client wrapper"]
    pub const fn from_client(client: Client) -> Self {
        Self { client }
    }

    /// Fetches and parses the API catalog from `GET /apis`.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the request, response status, JSON, or catalog shape is
    /// invalid.
    pub async fn catalog(&mut self) -> Result<Catalog, RuntimeError> {
        read::catalog(self).await
    }

    /// Resolves exact `(api_version, kind)` through a fresh catalog fetch.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the catalog fetch fails or the kind is unknown.
    pub async fn resolve_kind(
        &mut self,
        api_version: &str,
        kind: &str,
    ) -> Result<ResolvedKind, RuntimeError> {
        let catalog = self.catalog().await?;

        catalog.resolve(api_version, kind).cloned()
    }

    /// Fetches and parses one resource by name.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the name is unsafe, the request fails, the server returns an
    /// error envelope, or the resource payload is malformed.
    pub async fn get_resource(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
    ) -> Result<Resource, RuntimeError> {
        read::get_resource(self, kind, name).await
    }

    /// Requests one list page with an explicit limit and optional continue token.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the continue token is unsafe, the request fails, the server
    /// returns an error, or the list payload is malformed.
    pub async fn list_page(
        &mut self,
        kind: &ResolvedKind,
        limit: usize,
        continue_token: Option<&str>,
    ) -> Result<ListPage, RuntimeError> {
        paging::list_page(self, kind, limit, continue_token).await
    }

    /// Pages through every list page and returns one keyed snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when any page request fails, a page is malformed, or pagination
    /// repeats the same continue token.
    pub async fn list_all(&mut self, kind: &ResolvedKind) -> Result<ListSnapshot, RuntimeError> {
        paging::list_all(self, kind).await
    }

    /// Replaces full resource status with pinned UID and resource version preconditions.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the name is unsafe, the request or response fails, including
    /// conflict envelopes.
    pub async fn update_status(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
        precondition: Precondition,
        observed_generation: u64,
        status: Value,
    ) -> Result<u64, RuntimeError> {
        write::update_status(self, kind, name, precondition, observed_generation, status).await
    }

    /// Replaces resource finalizers with pinned UID and resource version preconditions.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the name is unsafe, the request or response fails, including
    /// conflict envelopes.
    pub async fn update_finalizers(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
        precondition: Precondition,
        finalizers: &[String],
    ) -> Result<u64, RuntimeError> {
        write::update_finalizers(self, kind, name, precondition, finalizers).await
    }

    /// Deletes a resource with pinned UID and resource version preconditions.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the name is unsafe, the request or response fails, including
    /// conflict envelopes.
    pub async fn delete_resource(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
        precondition: Precondition,
    ) -> Result<(), RuntimeError> {
        write::delete_resource(self, kind, name, precondition).await
    }

    /// Opens a watch NDJSON stream for `kind` from `from`.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::Io`] for transport failures and [`RuntimeError::Api`] when the
    /// server returns a non-success status such as `410 Gone`.
    pub async fn watch(
        &mut self,
        kind: &ResolvedKind,
        from: u64,
    ) -> Result<LineStream, RuntimeError> {
        let response = self.client.stream(&path::watch(kind, from)).await?;
        let status = response.status;
        let mut lines = response.lines;
        if (200..300).contains(&status) {
            return Ok(lines);
        }
        let body = response::read_stream_body(&mut lines).await?;

        Err(RuntimeError::Api(response::api_error(
            status,
            body.as_bytes(),
        )))
    }
}

pub(super) const fn raw(client: &mut ApiClient) -> &mut Client {
    &mut client.client
}
