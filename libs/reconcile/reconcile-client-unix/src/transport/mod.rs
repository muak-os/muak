//! HTTP/2 Unix socket client wrapper with generic reconcile API helpers.

mod paging;
mod read;
mod response;
mod write;

use alloc::collections::BTreeMap;
use std::path::Path;

use reconcile_api_unix::client::{Client, LineStream};
use reconcile_client::catalog::{Catalog, ResolvedKind};
use reconcile_client::error::ResolveError;
use reconcile_client::wire::identity::{Precondition, ResourceKey};
use reconcile_client::wire::object::Resource;
use serde_json::Value;

use crate::error::ClientError;
use crate::events::WatchStream;
use crate::path;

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

impl ListSnapshot {
    /// Consumes the snapshot and returns its resources in key order.
    #[must_use = "returns the snapshot resources"]
    pub fn into_resources(self) -> Vec<Resource> {
        self.items.into_values().collect()
    }
}

/// Parsed response of one apply call.
#[derive(Clone, Debug, PartialEq)]
pub struct ApplyResult {
    /// Resources created by the apply.
    pub created: Vec<ResourceKey>,
    /// Resources updated by the apply.
    pub updated: Vec<ResourceKey>,
    /// Resources deleted by the apply.
    pub deleted: Vec<ResourceKey>,
    /// Resource version produced by the apply.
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
        let kind = catalog.resolve(api_version, kind)?;

        Ok(kind.clone())
    }

    /// Resolves the first catalog entry matching a plural, singular, or short collection alias
    /// across all API versions through a fresh catalog fetch.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the catalog fetch fails or the alias is unknown.
    pub async fn resolve_alias(&mut self, alias: &str) -> Result<ResolvedKind, ClientError> {
        let catalog = self.catalog().await?;
        let kind = catalog
            .resolve_alias(alias)
            .ok_or_else(|| ClientError::from(ResolveError::UnknownAlias(alias.to_owned())))?;

        Ok(kind.clone())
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

    /// Posts a raw apply body with an explicit content type and returns the parsed change lists.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the request or response fails, the response is not JSON, or
    /// the apply response shape is invalid.
    pub async fn apply(
        &mut self,
        content_type: &str,
        body: &[u8],
    ) -> Result<ApplyResult, ClientError> {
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
        self.watch_lines(kind, from).await
    }

    /// Opens a typed watch event stream for `kind` from `from`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Io`] for transport failures and [`ClientError::Api`] when the server
    /// returns a non-success status such as `410 Gone`.
    pub async fn watch_events(
        &mut self,
        kind: &ResolvedKind,
        from: u64,
    ) -> Result<WatchStream, ClientError> {
        let lines = self.watch_lines(kind, from).await?;

        Ok(WatchStream::new(lines))
    }

    async fn watch_lines(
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

pub(super) const fn raw(client: &mut ApiClient) -> &mut Client {
    &mut client.client
}

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeMap;

    use reconcile_client::wire::identity::ResourceKey;
    use reconcile_client::wire::object::Resource;
    use serde_json::json;

    use super::ListSnapshot;

    fn resource(name: &str) -> Resource {
        Resource::parse(json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": name,
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {}
        }))
        .unwrap()
    }

    fn key(name: &str) -> ResourceKey {
        ResourceKey {
            api_version: String::from("example.test/v1"),
            kind: String::from("Widget"),
            name: name.to_owned(),
        }
    }

    #[test]
    fn into_resources_returns_resources_in_key_order() {
        // ARRANGE
        let mut items = BTreeMap::new();
        items.insert(key("b"), resource("b"));
        items.insert(key("a"), resource("a"));
        let snapshot = ListSnapshot {
            items,
            resource_version: 2,
        };

        // ACT
        let resources = snapshot.into_resources();

        // ASSERT
        assert_eq!(
            resources.iter().map(Resource::name).collect::<Vec<_>>(),
            ["a", "b"]
        );
    }

    #[test]
    fn into_resources_returns_empty_for_empty_snapshot() {
        // ARRANGE
        let snapshot = ListSnapshot {
            items: BTreeMap::new(),
            resource_version: 0,
        };

        // ACT
        let resources = snapshot.into_resources();

        // ASSERT
        assert_eq!(resources, Vec::new());
    }
}
