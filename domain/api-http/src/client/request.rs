//! Typed request construction and query encoding for client endpoint calls.

use core::fmt::{Display, Write as _};

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::route;
use hyper::Request;
use percent_encoding::NON_ALPHANUMERIC;
use serde::Serialize;

use super::build;
use crate::body::Body;

const PATH_SEGMENT: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
    .remove(b'.')
    .remove(b'_')
    .remove(b':')
    .remove(b'-');

pub(super) struct QueryString {
    raw: String,
}

impl QueryString {
    pub(super) const fn new() -> Self {
        Self { raw: String::new() }
    }

    pub(super) fn push(
        &mut self,
        endpoint: Endpoint,
        key: &str,
        value: &str,
    ) -> Result<(), ApiError> {
        ensure_allowed_key(endpoint, key)?;
        self.separator();
        self.raw.push_str(key);
        self.raw.push('=');
        let encoded = percent_encoding::utf8_percent_encode(value, NON_ALPHANUMERIC);
        let _result = write!(self.raw, "{encoded}");

        Ok(())
    }

    pub(super) fn push_display<T: Display>(
        &mut self,
        endpoint: Endpoint,
        key: &str,
        value: &T,
    ) -> Result<(), ApiError> {
        ensure_allowed_key(endpoint, key)?;
        self.separator();
        self.raw.push_str(key);
        self.raw.push('=');
        let _result = write!(self.raw, "{value}");

        Ok(())
    }

    fn separator(&mut self) {
        if !self.raw.is_empty() {
            self.raw.push('&');
        }
    }

    fn as_query(&self) -> Option<&str> {
        (!self.raw.is_empty()).then_some(self.raw.as_str())
    }
}

pub(super) fn empty(endpoint: Endpoint, params: &[&str]) -> Result<Request<Body>, ApiError> {
    build_endpoint(endpoint, params, &QueryString::new(), None, Body::Empty)
}

pub(super) fn empty_with_query(
    endpoint: Endpoint,
    params: &[&str],
    query: &QueryString,
) -> Result<Request<Body>, ApiError> {
    build_endpoint(endpoint, params, query, None, Body::Empty)
}

pub(super) fn json<T: Serialize>(
    endpoint: Endpoint,
    params: &[&str],
    body: &T,
) -> Result<Request<Body>, ApiError> {
    json_with_query(endpoint, params, &QueryString::new(), body)
}

pub(super) fn json_with_query<T: Serialize>(
    endpoint: Endpoint,
    params: &[&str],
    query: &QueryString,
    body: &T,
) -> Result<Request<Body>, ApiError> {
    let bytes = serde_json::to_vec(body).map_err(|error| {
        ApiError::internal(format!("failed to serialize request body: {error}"))
    })?;

    build_endpoint(
        endpoint,
        params,
        query,
        Some("application/json"),
        Body::Full(hyper::body::Bytes::from(bytes)),
    )
}

pub(super) fn raw(
    endpoint: Endpoint,
    params: &[&str],
    query: &QueryString,
    content_type: &'static str,
    body: Body,
) -> Result<Request<Body>, ApiError> {
    build_endpoint(endpoint, params, query, Some(content_type), body)
}

fn ensure_allowed_key(endpoint: Endpoint, key: &str) -> Result<(), ApiError> {
    if endpoint.allowed_query().contains(&key) {
        return Ok(());
    }

    Err(ApiError::internal(format!(
        "query key {key} is not allowed for {}",
        endpoint.pattern()
    )))
}

fn build_endpoint(
    endpoint: Endpoint,
    params: &[&str],
    query: &QueryString,
    content_type: Option<&'static str>,
    body: Body,
) -> Result<Request<Body>, ApiError> {
    let uri = uri(endpoint, params, query)?;

    build(endpoint.method(), &uri, content_type, body)
}

fn uri(endpoint: Endpoint, params: &[&str], query: &QueryString) -> Result<String, ApiError> {
    let mut uri = endpoint_path(endpoint, params)?;
    if let Some(query) = query.as_query() {
        uri.push('?');
        uri.push_str(query);
    }

    Ok(uri)
}

fn endpoint_path(endpoint: Endpoint, params: &[&str]) -> Result<String, ApiError> {
    let pattern = endpoint.pattern();
    let mut values = params.iter();
    let mut path = String::with_capacity(pattern.len());
    for (index, segment) in pattern.split('/').enumerate() {
        if index > 0 {
            path.push('/');
        }
        if route::placeholder(segment).is_some() {
            let value = values
                .next()
                .ok_or_else(|| ApiError::internal("missing path parameter"))?;
            encode_segment(&mut path, value);
        } else {
            path.push_str(segment);
        }
    }
    if values.next().is_some() {
        return Err(ApiError::internal("unexpected path parameter"));
    }

    Ok(path)
}

fn encode_segment(out: &mut String, value: &str) {
    let encoded = percent_encoding::utf8_percent_encode(value, PATH_SEGMENT);
    let _result = write!(out, "{encoded}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_substitutes_ordered_params_and_encodes_outside_tokens() {
        // ARRANGE
        let params = ["vm-1"];
        let encoded_params = ["a b/c"];
        let token_params = ["abc:DEF_1.2-3"];

        // ACT
        let vm = endpoint_path(Endpoint::VmGet, &params).unwrap();
        let encoded = endpoint_path(Endpoint::VmGet, &encoded_params).unwrap();
        let token = endpoint_path(Endpoint::AuthCsrStatus, &token_params).unwrap();

        // ASSERT
        assert_eq!(vm, "/v1/vms/vm-1");
        assert_eq!(encoded, "/v1/vms/a%20b%2Fc");
        assert_eq!(token, "/v1/auth/csrs/abc:DEF_1.2-3");
    }

    #[test]
    fn path_rejects_missing_and_extra_params() {
        // ARRANGE
        let missing_params: [&str; 0] = [];
        let extra_params = ["extra"];

        // ACT
        let missing = endpoint_path(Endpoint::VmGet, &missing_params);
        let extra = endpoint_path(Endpoint::VmList, &extra_params);

        // ASSERT
        assert_eq!(
            missing.err().map(|error| error.code()),
            Some(api::error::Code::Internal)
        );
        assert_eq!(
            extra.err().map(|error| error.code()),
            Some(api::error::Code::Internal)
        );
    }

    #[test]
    fn query_encodes_values_and_numbers_with_ampersand_separator() {
        // ARRANGE
        let mut query = QueryString::new();
        query
            .push(Endpoint::Logs, "service", "api gateway")
            .unwrap();
        query.push_display(Endpoint::Logs, "tail", &5_u32).unwrap();

        // ACT
        let rendered = query.as_query();

        // ASSERT
        assert_eq!(rendered, Some("service=api%20gateway&tail=5"));
    }

    #[test]
    fn query_rejects_keys_outside_endpoint_allowlist() {
        // ARRANGE
        let mut query = QueryString::new();

        // ACT
        let result = query.push(Endpoint::Logs, "unexpected", "value");

        // ASSERT
        assert_eq!(
            result.err().map(|error| error.code()),
            Some(api::error::Code::Internal)
        );
        assert_eq!(query.as_query(), None);
    }

    #[test]
    fn query_preserves_upload_filename_encoding_contract() {
        // ARRANGE
        let mut query = QueryString::new();
        query
            .push(Endpoint::VmUpload, "filename", "my file.bin")
            .unwrap();

        // ACT
        let rendered = query.as_query();

        // ASSERT
        assert_eq!(rendered, Some("filename=my%20file%2Ebin"));
    }

    #[test]
    fn empty_query_has_no_question_mark() {
        // ARRANGE
        let query = QueryString::new();

        // ACT
        let uri = uri(Endpoint::Version, &[], &query).unwrap();

        // ASSERT
        assert_eq!(uri, "/v1/version");
    }
}
