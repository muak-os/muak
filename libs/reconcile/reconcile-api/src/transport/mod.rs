//! HTTP/2 transport over a Unix socket.

mod request;
mod resource;
mod response;
mod streaming;

use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode};
use reconcile_core::definition::Definition;
use reconcile_core::key::{DEFAULT_NAMESPACE, Key};
use reconcile_core::meta::{ResourceVersion, Timestamp};
use reconcile_core::registry::Registry;
use reconcile_store::store::{Precondition, Selector, Store};
use request::{decode_segment, read_json, watch_from};
use response::Body;

use crate::api::{ResourceService as _, StoreService};
use crate::errors::ApiError;
use crate::specs::{SpecJson, StatusJson};
use crate::wire::{ApplyResultJson, DocumentJson, FinalizerJson, StatusUpdateJson, VersionJson};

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
}

impl<S: Store + Send + 'static> Api<S> {
    /// Builds the transport over a service, a registry and the static codec tables.
    #[must_use = "the API must be served"]
    pub fn new(
        service: StoreService<S>,
        registry: Registry,
        specs: &'static [&'static dyn SpecJson],
        statuses: &'static [&'static dyn StatusJson],
        finalizers: &'static [&'static str],
        now: Box<dyn Now>,
    ) -> Self {
        Self {
            service,
            registry,
            specs,
            statuses,
            finalizers,
            now,
        }
    }

    /// Answers one request, mapping failures to JSON error responses.
    pub async fn handle(&self, request: Request<Incoming>) -> Response<Body> {
        self.route(request).await.unwrap_or_else(response::error)
    }

    /// Answers one request.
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

        let plural = segments.next().ok_or(ApiError::NotFound)?;
        let plural = decode_segment(plural).ok_or(ApiError::NotFound)?;
        let definition = resource::definition(self.registry, &plural)?;
        let name = segments
            .next()
            .map(|name| decode_segment(name).ok_or(ApiError::NotFound))
            .transpose()?;
        let tail = segments.next();
        let extra = segments.next();
        let method = &parts.method;

        if segments.next().is_some() {
            return Err(ApiError::NotFound);
        }

        match (name.as_deref(), tail, extra) {
            (None, None, None) if *method == Method::GET => match watch_from(parts.uri.query()) {
                Some(from) => Ok(streaming::open(self, definition, from)),
                None => self.list(definition),
            },
            (None, None, None) if *method == Method::POST => {
                self.apply(definition, &read_json::<Vec<DocumentJson>>(body).await?)
            }
            (Some(name), None, None) if *method == Method::GET => self.get(definition, name),
            (Some(name), None, None) if *method == Method::DELETE => self.delete(definition, name),
            (Some(name), Some("status"), None) if *method == Method::PUT => {
                self.update_status(definition, name, &read_json(body).await?)
            }
            (Some(name), Some("finalizers"), None) if *method == Method::POST => {
                self.add_finalizer(definition, name, read_json(body).await?)
            }
            (Some(name), Some("finalizers"), Some(finalizer)) if *method == Method::DELETE => {
                let finalizer = decode_segment(finalizer).ok_or(ApiError::NotFound)?;

                self.remove_finalizer(definition, name, &finalizer)
            }
            _ => Err(ApiError::NotFound),
        }
    }

    fn apply(
        &self,
        definition: &Definition,
        documents: &[DocumentJson],
    ) -> Result<Response<Body>, ApiError> {
        let documents = documents
            .iter()
            .map(|document| resource::document(document, definition, self.specs))
            .collect::<Result<Vec<_>, _>>()?;
        let result = self.service.apply(&documents, self.now.timestamp())?;

        response::json(StatusCode::OK, &ApplyResultJson::from(result))
    }

    fn add_finalizer(
        &self,
        definition: &Definition,
        name: &str,
        request: FinalizerJson,
    ) -> Result<Response<Body>, ApiError> {
        let finalizer = resource::finalizer(&request.finalizer, self.finalizers)?;
        let written = self.service.add_finalizer(
            &key(definition, name)?,
            finalizer,
            Precondition::from(request.precondition),
            self.now.timestamp(),
        )?;

        response::json(StatusCode::OK, &version_json(written))
    }

    fn delete(&self, definition: &Definition, name: &str) -> Result<Response<Body>, ApiError> {
        self.service.delete(
            &key(definition, name)?,
            Precondition::default(),
            self.now.timestamp(),
        )?;

        Ok(response::empty(StatusCode::NO_CONTENT))
    }

    fn get(&self, definition: &Definition, name: &str) -> Result<Response<Body>, ApiError> {
        let view = self.service.get(&key(definition, name)?)?;
        let view = resource::view(definition, self.specs, self.statuses, &view)?;

        response::json(StatusCode::OK, &view)
    }

    fn list(&self, definition: &Definition) -> Result<Response<Body>, ApiError> {
        let views = self.service.list(definition.kind, &Selector::all())?;
        let resources = views
            .iter()
            .map(|view| resource::view(definition, self.specs, self.statuses, view))
            .collect::<Result<Vec<_>, _>>()?;

        response::json(StatusCode::OK, &resources)
    }

    fn remove_finalizer(
        &self,
        definition: &Definition,
        name: &str,
        finalizer: &str,
    ) -> Result<Response<Body>, ApiError> {
        let finalizer = resource::finalizer(finalizer, self.finalizers)?;
        let written = self.service.remove_finalizer(
            &key(definition, name)?,
            finalizer,
            Precondition::default(),
            self.now.timestamp(),
        )?;

        response::json(StatusCode::OK, &version_json(written))
    }

    fn update_status(
        &self,
        definition: &Definition,
        name: &str,
        update: &StatusUpdateJson,
    ) -> Result<Response<Body>, ApiError> {
        let status = resource::status(update, definition, self.statuses)?;
        let written = self.service.update_status(
            &key(definition, name)?,
            status,
            Precondition::default(),
            self.now.timestamp(),
        )?;

        response::json(StatusCode::OK, &version_json(written))
    }
}

const fn version_json(version: ResourceVersion) -> VersionJson {
    VersionJson {
        resource_version: version.get(),
    }
}

fn key(definition: &Definition, name: &str) -> Result<Key, ApiError> {
    Ok(Key::new(
        DEFAULT_NAMESPACE,
        definition.kind,
        resource::name(name)?,
    ))
}
