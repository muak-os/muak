//! HTTP/2 transport over a Unix socket.

mod handlers;
mod journal;
mod request;
mod resource;
mod response;
mod streaming;

use std::sync::Mutex;

use hyper::body::Incoming;
use hyper::{Method, Request, Response};
use reconcile_core::meta::Timestamp;
use reconcile_core::registry::Registry;
use reconcile_store::store::Store;
use request::{decode_segment, read_json, watch_from};
use response::Body;

use crate::api::StoreService;
use crate::errors::ApiError;
use crate::specs::{SpecJson, StatusJson};
use crate::wire::{DocumentJson, JournalRecordJson};

/// Source of the timestamps written by the API.
pub trait Now: Send + Sync {
    /// Returns the timestamp a write is stamped with.
    fn timestamp(&self) -> Timestamp;
}

impl Now for Timestamp {
    fn timestamp(&self) -> Timestamp {
        *self
    }
}

/// Routes HTTP requests to a resource service.
pub struct Api<S: Store + Send + 'static> {
    service: StoreService<S>,
    registry: Registry,
    specs: &'static [&'static dyn SpecJson],
    statuses: &'static [&'static dyn StatusJson],
    finalizers: &'static [&'static str],
    now: Box<dyn Now>,
    journal: Mutex<Vec<JournalRecordJson>>,
}

impl<S: Store + Send + 'static> Api<S> {
    /// Builds the transport over a service, a registry, the static codec tables,
    /// the timestamp source and the journal.
    #[must_use = "the API must be served"]
    pub fn new(
        service: StoreService<S>,
        registry: Registry,
        specs: &'static [&'static dyn SpecJson],
        statuses: &'static [&'static dyn StatusJson],
        finalizers: &'static [&'static str],
        now: Box<dyn Now>,
        journal: Mutex<Vec<JournalRecordJson>>,
    ) -> Self {
        Self {
            service,
            registry,
            specs,
            statuses,
            finalizers,
            now,
            journal,
        }
    }

    /// Answers one request, mapping failures to JSON error responses.
    pub async fn handle(&self, request: Request<Incoming>) -> Response<Body> {
        self.route(request).await.unwrap_or_else(response::error)
    }

    /// Answers one request.
    ///
    /// The first path segment `journal` is reserved for the journal endpoints
    /// before the plural lookup, so a resource kind named `journal` is
    /// unreachable through this route.
    ///
    /// # Errors
    ///
    /// Returns the [`ApiError`] the matched route produced.
    pub async fn route(&self, request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (parts, body) = request.into_parts();
        let mut segments = parts
            .uri
            .path()
            .split('/')
            .filter(|segment| !segment.is_empty());

        if segments.next() != Some("v1") {
            return Err(ApiError::NotFound);
        }

        let method = &parts.method;
        let plural = segments.next().ok_or(ApiError::NotFound)?;
        if plural == "journal" {
            return journal::route(&self.journal, self.registry, method, segments, body).await;
        }
        let plural = decode_segment(plural).ok_or(ApiError::NotFound)?;
        let definition = resource::definition(self.registry, &plural)?;
        let name = segments
            .next()
            .map(|name| decode_segment(name).ok_or(ApiError::NotFound))
            .transpose()?;
        let tail = segments.next();
        let extra = segments.next();

        if segments.next().is_some() {
            return Err(ApiError::NotFound);
        }

        match (name.as_deref(), tail, extra) {
            (None, None, None) if *method == Method::GET => match watch_from(parts.uri.query()) {
                Some(from) => Ok(streaming::open(self, definition, from)),
                None => handlers::list(self, definition),
            },
            (None, None, None) if *method == Method::POST => handlers::apply(
                self,
                definition,
                &read_json::<Vec<DocumentJson>>(body).await?,
            ),
            (Some(name), None, None) if *method == Method::GET => {
                handlers::get(self, definition, name)
            }
            (Some(name), None, None) if *method == Method::DELETE => {
                handlers::delete(self, definition, name)
            }
            (Some(name), Some("status"), None) if *method == Method::PUT => {
                handlers::update_status(self, definition, name, &read_json(body).await?)
            }
            (Some(name), Some("finalizers"), None) if *method == Method::POST => {
                handlers::add_finalizer(self, definition, name, read_json(body).await?)
            }
            (Some(name), Some("finalizers"), Some(finalizer)) if *method == Method::DELETE => {
                let finalizer = decode_segment(finalizer).ok_or(ApiError::NotFound)?;

                handlers::remove_finalizer(self, definition, name, &finalizer)
            }
            _ => Err(ApiError::NotFound),
        }
    }
}
