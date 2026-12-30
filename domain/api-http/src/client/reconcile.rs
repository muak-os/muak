//! Reconcile transport adapter over the HTTP/2 JSON client.

use core::time::Duration;

use api::error::{ApiError, Code};
use api::route::Method;
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use reconcile_client::error::{ApiCallError, ClientError, WireError};
use reconcile_client::path::{self, Target};
use reconcile_client::wire::identity::Precondition;
use reconcile_client::{ResourceClient, WatchLines};
use serde_json::{Value, json};

use super::Client;
use crate::body::Body;
use crate::client::{build, json_request};
use crate::ndjson::JsonLines;
use crate::{MAX_ERROR_BODY, MAX_JSON_BODY, ndjson, upload};

const TOML_MEDIA_TYPE: &str = "application/toml";

/// Connected HTTP/2 adapter routing reconcile operations with a per-call timeout.
pub struct Adapter<'a> {
    client: &'a mut Client,
    timeout: Duration,
}

impl<'a> Adapter<'a> {
    /// Wraps a connected HTTP/2 client with a per-call timeout.
    #[must_use = "the reconcile adapter must be used to issue requests"]
    pub const fn new(client: &'a mut Client, timeout: Duration) -> Self {
        Self { client, timeout }
    }
}

/// Raw NDJSON watch stream over an HTTP/2 response body.
pub struct WatchStream {
    lines: JsonLines,
}

impl WatchStream {
    const fn new(lines: JsonLines) -> Self {
        Self { lines }
    }
}

impl WatchLines for WatchStream {
    type Error = ApiError;

    async fn next_line(&mut self) -> Result<Option<String>, Self::Error> {
        self.lines.next_raw().await
    }
}

impl ResourceClient for Adapter<'_> {
    type Error = ApiError;
    type Watch = WatchStream;

    async fn apply(&mut self, body: &[u8]) -> Result<Value, Self::Error> {
        let request = build(
            Method::Post,
            "/apply",
            Some(TOML_MEDIA_TYPE),
            Body::Full(Bytes::copy_from_slice(body)),
        )?;

        self.call(request).await
    }

    async fn catalog(&mut self) -> Result<Value, Self::Error> {
        let request = build(Method::Get, "/apis", None, Body::Empty)?;

        self.call(request).await
    }

    async fn delete_resource(
        &mut self,
        target: Target<'_>,
        pins: Option<Precondition>,
    ) -> Result<Value, Self::Error> {
        let resource = path::resource(target).map_err(|error| path_error(&error))?;
        let path = match pins {
            Some(pins) => path::pins(&resource, pins),
            None => resource,
        };
        let request = build(Method::Delete, &path, None, Body::Empty)?;

        self.call(request).await
    }

    async fn get_resource(
        &mut self,
        target: Target<'_>,
        columns: bool,
    ) -> Result<Value, Self::Error> {
        let path = path::get(target, columns).map_err(|error| path_error(&error))?;
        let request = build(Method::Get, &path, None, Body::Empty)?;

        self.call(request).await
    }

    async fn list_page(
        &mut self,
        api_version: &str,
        collection: &str,
        limit: usize,
        columns: bool,
        continue_token: Option<&str>,
    ) -> Result<Value, Self::Error> {
        let path = path::list(api_version, collection, limit, continue_token, columns)
            .map_err(|error| path_error(&error))?;
        let request = build(Method::Get, &path, None, Body::Empty)?;

        self.call(request).await
    }

    async fn update_finalizers(
        &mut self,
        target: Target<'_>,
        pins: Precondition,
        finalizers: &[String],
    ) -> Result<Value, Self::Error> {
        let path = path::finalizers(target).map_err(|error| path_error(&error))?;
        let path = path::pins(&path, pins);
        let payload = json!({ "finalizers": finalizers });
        let request = json_request(Method::Put, &path, &payload)?;

        self.call(request).await
    }

    async fn update_status(
        &mut self,
        target: Target<'_>,
        pins: Precondition,
        observed_generation: u64,
        status: &Value,
    ) -> Result<Value, Self::Error> {
        let path = path::status(target).map_err(|error| path_error(&error))?;
        let path = path::pins(&path, pins);
        let payload = json!({
            "observed_generation": observed_generation,
            "status": status,
        });
        let request = json_request(Method::Put, &path, &payload)?;

        self.call(request).await
    }

    async fn watch(&mut self, target: Target<'_>, from: u64) -> Result<Self::Watch, Self::Error> {
        let path = path::watch(target.api_version, target.collection, from)
            .map_err(|error| path_error(&error))?;
        let request = build(Method::Get, &path, None, Body::Empty)?;
        let response = self.client.send(request).await?;
        if !response.status().is_success() {
            return Err(decode_error(response).await);
        }
        let lines = ndjson::expect(response).await?;

        Ok(WatchStream::new(lines))
    }
}

impl Adapter<'_> {
    async fn call(&mut self, request: Request<Body>) -> Result<Value, ApiError> {
        let timeout = self.timeout;

        match tokio::time::timeout(timeout, self.exchange(request)).await {
            Ok(result) => result,
            Err(_) => Err(ApiError::timeout("request timed out")),
        }
    }

    async fn exchange(&mut self, request: Request<Body>) -> Result<Value, ApiError> {
        let response = self.client.send(request).await?;
        if !response.status().is_success() {
            return Err(decode_error(response).await);
        }
        let limit = u64::try_from(MAX_JSON_BODY).unwrap_or(u64::MAX);
        let bytes = upload::read_body(response.into_body(), limit).await?;

        parse_json(&bytes)
    }
}

/// Flattens a transport-neutral operation error into an API error.
#[must_use = "the flattened error must be returned to the caller"]
pub fn flatten_error(error: ClientError<ApiError>) -> ApiError {
    match error {
        ClientError::Transport(error) => error,
        ClientError::Wire(error) => ApiError::invalid_request(error.to_string()),
        ClientError::Decode(message) => ApiError::invalid_request(message),
    }
}

async fn decode_error(response: Response<Incoming>) -> ApiError {
    let status = response.status().as_u16();
    let limit = u64::try_from(MAX_ERROR_BODY).unwrap_or(u64::MAX);
    let bytes = upload::read_body(response.into_body(), limit)
        .await
        .unwrap_or_default();
    let error = ApiCallError::from_response(status, &bytes);

    ApiError::new(code_for(status), error.format_message())
}

const fn code_for(status: u16) -> Code {
    match status {
        400 | 410 | 422 => Code::InvalidRequest,
        403 => Code::PermissionDenied,
        404 => Code::NotFound,
        409 => Code::Conflict,
        413 => Code::RequestTooLarge,
        500 => Code::Internal,
        other => Code::from_http_status(other),
    }
}

fn path_error(error: &WireError) -> ApiError {
    ApiError::invalid_request(error.to_string())
}

fn parse_json(bytes: &[u8]) -> Result<Value, ApiError> {
    serde_json::from_slice(bytes).map_err(|error| {
        ApiError::invalid_request(format!("invalid reconcile JSON response: {error}"))
    })
}
