//! Typed client calls for reconcile catalog and resource endpoints.

mod error;
mod literal;
mod paging;
mod write;

use core::time::Duration;

use api::error::ApiError;
use api::route::Method;
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use serde_json::Value;

use super::{Client, build};
use crate::body::Body;
use crate::{MAX_JSON_BODY, upload};

const TOML_MEDIA_TYPE: &str = "application/toml";

/// Identifies one reconcile resource by literal API version, collection, and name.
#[derive(Clone, Copy, Debug)]
pub struct Target<'a> {
    /// API version in `group/version` form.
    pub api_version: &'a str,
    /// Collection alias from the catalog.
    pub collection: &'a str,
    /// Resource name.
    pub name: &'a str,
}

/// Precondition pins for reconcile writes.
#[derive(Clone, Copy, Debug)]
pub struct Pins {
    /// Expected resource unique identifier.
    pub uid: u64,
    /// Expected resource version.
    pub resource_version: u64,
}

/// Fetches the reconcile resource catalog.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn catalog(client: &mut Client, timeout: Duration) -> Result<Value, ApiError> {
    call(client, catalog_request()?, timeout).await
}

/// Fetches one resource with optional computed columns.
///
/// # Errors
///
/// Returns `InvalidRequest` for unsafe tokens, and `Timeout`, transport, or
/// decoded HTTP errors.
pub async fn get(
    client: &mut Client,
    api_version: &str,
    collection: &str,
    name: &str,
    columns: bool,
    timeout: Duration,
) -> Result<Value, ApiError> {
    let request = get_request(api_version, collection, name, columns)?;

    call(client, request, timeout).await
}

/// Fetches one page of a resource collection.
///
/// # Errors
///
/// Returns `InvalidRequest` for unsafe tokens, and `Timeout`, transport, or
/// decoded HTTP errors.
pub async fn list_page(
    client: &mut Client,
    api_version: &str,
    collection: &str,
    limit: usize,
    columns: bool,
    continue_token: Option<&str>,
    timeout: Duration,
) -> Result<Value, ApiError> {
    let request = list_request(api_version, collection, limit, columns, continue_token)?;

    call(client, request, timeout).await
}

/// Fetches every page of a resource collection and returns items in server order.
///
/// # Errors
///
/// Returns `InvalidRequest` for unsafe tokens or malformed pages, and
/// `Timeout`, transport, or decoded HTTP errors.
pub async fn list_all(
    client: &mut Client,
    api_version: &str,
    collection: &str,
    columns: bool,
    timeout: Duration,
) -> Result<Vec<Value>, ApiError> {
    paging::list_all(client, api_version, collection, columns, timeout).await
}

/// Replaces resource status with pinned UID and resource version preconditions.
///
/// # Errors
///
/// Returns `InvalidRequest` for unsafe tokens, and `Timeout`, transport, or
/// decoded HTTP errors.
pub async fn update_status(
    client: &mut Client,
    target: Target<'_>,
    pins: Pins,
    observed_generation: u64,
    status: &Value,
    timeout: Duration,
) -> Result<Value, ApiError> {
    let request = write::status_request(target, pins, observed_generation, status)?;

    call(client, request, timeout).await
}

/// Replaces resource finalizers with pinned UID and resource version preconditions.
///
/// # Errors
///
/// Returns `InvalidRequest` for unsafe tokens, and `Timeout`, transport, or
/// decoded HTTP errors.
pub async fn update_finalizers(
    client: &mut Client,
    target: Target<'_>,
    pins: Pins,
    finalizers: &[String],
    timeout: Duration,
) -> Result<Value, ApiError> {
    let request = write::finalizers_request(target, pins, finalizers)?;

    call(client, request, timeout).await
}

/// Submits raw TOML resource bytes to the apply endpoint.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn apply(client: &mut Client, body: &[u8], timeout: Duration) -> Result<Value, ApiError> {
    call(client, apply_request(body)?, timeout).await
}

/// Deletes one resource without preconditions and returns the response key.
///
/// # Errors
///
/// Returns `InvalidRequest` for unsafe tokens, and `Timeout`, transport, or
/// decoded HTTP errors.
pub async fn delete(
    client: &mut Client,
    api_version: &str,
    collection: &str,
    name: &str,
    timeout: Duration,
) -> Result<Value, ApiError> {
    let request = delete_request(api_version, collection, name)?;

    call(client, request, timeout).await
}

/// Opens the resource watch NDJSON stream without a whole-stream timeout.
///
/// # Errors
///
/// Returns `InvalidRequest` for unsafe tokens, transport errors, or decoded
/// HTTP errors.
pub async fn watch(
    client: &mut Client,
    api_version: &str,
    collection: &str,
    from: u64,
) -> Result<Response<Incoming>, ApiError> {
    let request = watch_request(api_version, collection, from)?;
    let response = client.send(request).await?;
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(error::decode_response(response).await)
    }
}

async fn call(
    client: &mut Client,
    request: Request<Body>,
    timeout: Duration,
) -> Result<Value, ApiError> {
    let exchange = async {
        let response = client.send(request).await?;
        if !response.status().is_success() {
            return Err(error::decode_response(response).await);
        }
        let limit = u64::try_from(MAX_JSON_BODY).unwrap_or(u64::MAX);
        let bytes = upload::read_body(response.into_body(), limit).await?;

        serde_json::from_slice(&bytes).map_err(|error| {
            ApiError::invalid_request(format!("invalid reconcile JSON response: {error}"))
        })
    };

    match tokio::time::timeout(timeout, exchange).await {
        Ok(result) => result,
        Err(_) => Err(ApiError::timeout("request timed out")),
    }
}

fn catalog_request() -> Result<Request<Body>, ApiError> {
    build(Method::Get, "/apis", None, Body::Empty)
}

fn get_request(
    api_version: &str,
    collection: &str,
    name: &str,
    columns: bool,
) -> Result<Request<Body>, ApiError> {
    let path = literal::get(
        Target {
            api_version,
            collection,
            name,
        },
        columns,
    )?;

    build(Method::Get, &path, None, Body::Empty)
}

fn list_request(
    api_version: &str,
    collection: &str,
    limit: usize,
    columns: bool,
    continue_token: Option<&str>,
) -> Result<Request<Body>, ApiError> {
    let path = literal::list(api_version, collection, limit, columns, continue_token)?;

    build(Method::Get, &path, None, Body::Empty)
}

fn apply_request(body: &[u8]) -> Result<Request<Body>, ApiError> {
    let body = Body::Full(Bytes::copy_from_slice(body));

    build(Method::Post, "/apply", Some(TOML_MEDIA_TYPE), body)
}

fn delete_request(
    api_version: &str,
    collection: &str,
    name: &str,
) -> Result<Request<Body>, ApiError> {
    let path = literal::resource(Target {
        api_version,
        collection,
        name,
    })?;

    build(Method::Delete, &path, None, Body::Empty)
}

fn watch_request(
    api_version: &str,
    collection: &str,
    from: u64,
) -> Result<Request<Body>, ApiError> {
    let path = literal::watch(api_version, collection, from)?;

    build(Method::Get, &path, None, Body::Empty)
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use http_body_util::BodyExt as _;

    use super::*;

    const API_VERSION: &str = "network.muak.dev/v1alpha1";
    const COLLECTION: &str = "links";

    #[tokio::test]
    async fn apply_request_sends_raw_toml_content_type_and_body() {
        // ARRANGE
        let payload = b"api_version = \"network.muak.dev/v1alpha1\"\n";

        // ACT
        let request = apply_request(payload).unwrap();
        let method = request.method().clone();
        let path = request.uri().path().to_owned();
        let content_type = request
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = request.into_body().collect().await.unwrap().to_bytes();

        // ASSERT
        assert_eq!(method, hyper::Method::POST);
        assert_eq!(path, "/apply");
        assert_eq!(content_type.as_deref(), Some("application/toml"));
        assert_eq!(body.as_ref(), payload);
    }

    #[test]
    fn request_builders_emit_literal_reconcile_paths_and_queries() {
        // ARRANGE

        // ACT
        let catalog = catalog_request().unwrap();
        let get = get_request(API_VERSION, COLLECTION, "link0", true).unwrap();
        let list = list_request(API_VERSION, COLLECTION, 100, true, Some("tok")).unwrap();
        let delete = delete_request(API_VERSION, COLLECTION, "link0").unwrap();
        let watch = watch_request(API_VERSION, COLLECTION, 0).unwrap();

        // ASSERT
        assert_eq!(catalog.uri().to_string(), "/apis");
        assert_eq!(catalog.method(), hyper::Method::GET);
        assert_eq!(
            get.uri().to_string(),
            "/apis/network.muak.dev/v1alpha1/links/link0?columns=1"
        );
        assert_eq!(
            list.uri().to_string(),
            "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1&continue=tok"
        );
        assert_eq!(delete.method(), hyper::Method::DELETE);
        assert_eq!(
            delete.uri().to_string(),
            "/apis/network.muak.dev/v1alpha1/links/link0"
        );
        assert_eq!(
            watch.uri().to_string(),
            "/apis/network.muak.dev/v1alpha1/links?watch=1&from=0"
        );
    }

    #[test]
    fn request_builders_reject_unsafe_tokens_with_invalid_request() {
        // ARRANGE
        let cases = [
            get_request(API_VERSION, COLLECTION, "bad name", false),
            get_request(
                "network.muak.dev/v1alpha1/extra",
                COLLECTION,
                "link0",
                false,
            ),
            list_request(API_VERSION, COLLECTION, 100, false, Some("a&b")),
            delete_request(API_VERSION, "links?watch=1", "link0"),
        ];

        // ACT & ASSERT
        for result in cases {
            assert_eq!(
                result.err().map(|error| error.code()),
                Some(Code::InvalidRequest)
            );
        }
    }
}
