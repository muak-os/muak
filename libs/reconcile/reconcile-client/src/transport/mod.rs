//! HTTP/2 Unix socket client wrapper with generic reconcile API helpers.

mod paging;
mod read;
mod response;
mod write;

use alloc::collections::BTreeMap;
use std::path::Path;

use reconcile_api_unix::client::{Client, LineStream};
use serde_json::Value;

use crate::catalog::{Catalog, ResolvedKind};
use crate::failure::ClientError;
use crate::path;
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
    /// Returns [`ClientError::Io`] when the socket cannot be connected or the handshake fails.
    pub async fn connect<P: AsRef<Path>>(path: P) -> Result<Self, ClientError> {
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
    /// Returns [`ClientError`] when the request, response status, JSON, or catalog shape is
    /// invalid.
    pub async fn catalog(&mut self) -> Result<Catalog, ClientError> {
        read::catalog(self).await
    }

    /// Resolves exact `(api_version, kind)` through a fresh catalog fetch.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the catalog fetch fails or the kind is unknown.
    pub async fn resolve_kind(
        &mut self,
        api_version: &str,
        kind: &str,
    ) -> Result<ResolvedKind, ClientError> {
        let catalog = self.catalog().await?;

        catalog.resolve(api_version, kind).cloned()
    }

    /// Fetches and parses one resource by name without computed columns.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request fails, the server returns an
    /// error envelope, or the resource payload is malformed.
    pub async fn get_resource(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
    ) -> Result<Resource, ClientError> {
        read::get_resource(self, kind, name, false).await
    }

    /// Fetches and parses one resource by name with computed print columns.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request fails, the server returns an
    /// error envelope, or the resource payload is malformed.
    pub async fn get_resource_with_columns(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
    ) -> Result<Resource, ClientError> {
        read::get_resource(self, kind, name, true).await
    }

    /// Requests one list page with an explicit limit and optional continue token.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the continue token is unsafe, the request fails, the server
    /// returns an error, or the list payload is malformed.
    pub async fn list_page(
        &mut self,
        kind: &ResolvedKind,
        limit: usize,
        continue_token: Option<&str>,
    ) -> Result<ListPage, ClientError> {
        paging::list_page(self, kind, limit, continue_token, false).await
    }

    /// Pages through every list page and returns one keyed snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when any page request fails, a page is malformed, or pagination
    /// repeats the same continue token.
    pub async fn list_all(&mut self, kind: &ResolvedKind) -> Result<ListSnapshot, ClientError> {
        paging::list_all(self, kind, false).await
    }

    /// Pages through every list page with computed print columns and returns one keyed snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when any page request fails, a page is malformed, or pagination
    /// repeats the same continue token.
    pub async fn list_all_columns(
        &mut self,
        kind: &ResolvedKind,
    ) -> Result<ListSnapshot, ClientError> {
        paging::list_all(self, kind, true).await
    }

    /// Replaces full resource status with pinned UID and resource version preconditions.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request or response fails, including
    /// conflict envelopes.
    pub async fn update_status(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
        precondition: Precondition,
        observed_generation: u64,
        status: Value,
    ) -> Result<u64, ClientError> {
        write::update_status(self, kind, name, precondition, observed_generation, status).await
    }

    /// Replaces resource finalizers with pinned UID and resource version preconditions.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request or response fails, including
    /// conflict envelopes.
    pub async fn update_finalizers(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
        precondition: Precondition,
        finalizers: &[String],
    ) -> Result<u64, ClientError> {
        write::update_finalizers(self, kind, name, precondition, finalizers).await
    }

    /// Deletes a resource with pinned UID and resource version preconditions.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request or response fails, including
    /// conflict envelopes.
    pub async fn delete_resource(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
        precondition: Precondition,
    ) -> Result<(), ClientError> {
        write::delete_resource(self, kind, name, precondition).await
    }

    /// Deletes a resource without preconditions and returns the deleted identity.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request or response fails, or the
    /// delete payload is malformed.
    pub async fn delete_resource_unpinned(
        &mut self,
        kind: &ResolvedKind,
        name: &str,
    ) -> Result<ResourceKey, ClientError> {
        write::delete_resource_unpinned(self, kind, name).await
    }

    /// Posts a raw apply body with an explicit content type and returns the parsed response.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the request or response fails or the response is not JSON.
    pub async fn apply(&mut self, content_type: &str, body: &[u8]) -> Result<Value, ClientError> {
        write::apply(self, content_type, body).await
    }

    /// Opens a watch NDJSON stream for `kind` from `from`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Io`] for transport failures and [`ClientError::Api`] when the server
    /// returns a non-success status such as `410 Gone`.
    pub async fn watch(
        &mut self,
        kind: &ResolvedKind,
        from: u64,
    ) -> Result<LineStream, ClientError> {
        let response = self.client.stream(&path::watch(kind, from)).await?;
        let status = response.status;
        let mut lines = response.lines;
        if (200..300).contains(&status) {
            return Ok(lines);
        }
        let body = response::read_stream_body(&mut lines).await?;

        Err(ClientError::Api(response::api_error(
            status,
            body.as_bytes(),
        )))
    }
}

/// Returns the underlying raw client for transport helpers.
pub(super) const fn raw(client: &mut ApiClient) -> &mut Client {
    &mut client.client
}
