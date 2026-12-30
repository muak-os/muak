//! Typed reconcile API client methods delegating to shared transport-neutral operations.

use std::path::Path;

use reconcile_client::catalog::{Catalog, ResolvedKind};
use reconcile_client::ops;
use reconcile_client::path::Target;
use reconcile_client::wire::identity::{Precondition, ResourceKey};
use reconcile_client::wire::object::Resource;
use reconcile_client::wire::response::{ApplyResult, ListPage, ListSnapshot};
use serde_json::Value;

use super::ops::TransportAdapter;
use super::{ApiClient, watch};
use crate::error::ClientError;
use crate::events::WatchStream;
use crate::raw::{Client, LineStream};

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

    /// Fetches and parses the API catalog from `GET /apis`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the request, response status, JSON, or catalog shape is
    /// invalid.
    pub async fn catalog(&mut self) -> Result<Catalog, ClientError> {
        ops::catalog(&mut TransportAdapter::new(self))
            .await
            .map_err(ClientError::from)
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
        ops::resolve_kind(&mut TransportAdapter::new(self), api_version, kind)
            .await
            .map_err(ClientError::from)
    }

    /// Fetches and parses one resource by API version and collection name.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request fails, the server returns an
    /// error envelope, or the resource payload is malformed.
    pub async fn get_resource_in(
        &mut self,
        api_version: &str,
        collection: &str,
        name: &str,
        columns: bool,
    ) -> Result<Resource, ClientError> {
        ops::get_in(
            &mut TransportAdapter::new(self),
            api_version,
            collection,
            name,
            columns,
        )
        .await
        .map_err(ClientError::from)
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
        ops::get_resource(
            &mut TransportAdapter::new(self),
            Target::new(&kind.api_version, &kind.plural, name),
            false,
        )
        .await
        .map_err(ClientError::from)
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
        ops::list_page(
            &mut TransportAdapter::new(self),
            &kind.api_version,
            &kind.plural,
            limit,
            false,
            continue_token,
        )
        .await
        .map_err(ClientError::from)
    }

    /// Pages through every list page and returns one keyed snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when any page request fails, a page is malformed, or pagination
    /// repeats the same continue token.
    pub async fn list_all(&mut self, kind: &ResolvedKind) -> Result<ListSnapshot, ClientError> {
        ops::list_all(
            &mut TransportAdapter::new(self),
            &kind.api_version,
            &kind.plural,
            false,
        )
        .await
        .map_err(ClientError::from)
    }

    /// Pages through all pages with computed print columns for a version and collection.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when any page request fails, a page is malformed, or pagination
    /// repeats the same continue token.
    pub async fn list_all_columns_in(
        &mut self,
        api_version: &str,
        collection: &str,
    ) -> Result<ListSnapshot, ClientError> {
        ops::list_all(
            &mut TransportAdapter::new(self),
            api_version,
            collection,
            true,
        )
        .await
        .map_err(ClientError::from)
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
        ops::update_status(
            &mut TransportAdapter::new(self),
            Target::new(&kind.api_version, &kind.plural, name),
            precondition,
            observed_generation,
            &status,
        )
        .await
        .map_err(ClientError::from)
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
        ops::update_finalizers(
            &mut TransportAdapter::new(self),
            Target::new(&kind.api_version, &kind.plural, name),
            precondition,
            finalizers,
        )
        .await
        .map_err(ClientError::from)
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
        let _deleted = ops::delete(
            &mut TransportAdapter::new(self),
            Target::new(&kind.api_version, &kind.plural, name),
            Some(precondition),
        )
        .await
        .map_err(ClientError::from)?;

        Ok(())
    }

    /// Deletes a resource by API version and collection name without preconditions.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the name is unsafe, the request or response fails, or the
    /// delete payload is malformed.
    pub async fn delete_resource_unpinned_in(
        &mut self,
        api_version: &str,
        collection: &str,
        name: &str,
    ) -> Result<ResourceKey, ClientError> {
        ops::delete(
            &mut TransportAdapter::new(self),
            Target::new(api_version, collection, name),
            None,
        )
        .await
        .map_err(ClientError::from)
    }

    /// Posts a TOML apply body and returns the parsed change lists.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] when the request or response fails, the response is not JSON, or
    /// the apply response shape is invalid.
    pub async fn apply(&mut self, body: &[u8]) -> Result<ApplyResult, ClientError> {
        ops::apply(&mut TransportAdapter::new(self), body)
            .await
            .map_err(ClientError::from)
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
        self.watch_in(&kind.api_version, &kind.plural, from).await
    }

    /// Opens a watch NDJSON stream for an API version and collection name from `from`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Io`] for transport failures and [`ClientError::Api`] when the server
    /// returns a non-success status such as `410 Gone`.
    pub async fn watch_in(
        &mut self,
        api_version: &str,
        collection: &str,
        from: u64,
    ) -> Result<LineStream, ClientError> {
        watch::open(self, api_version, collection, from).await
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
        ops::watch(
            &mut TransportAdapter::new(self),
            Target::new(&kind.api_version, &kind.plural, ""),
            from,
        )
        .await
        .map_err(ClientError::from)
    }
}
