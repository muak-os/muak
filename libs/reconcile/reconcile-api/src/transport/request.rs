//! Request body and path decoding.

use http_body_util::{BodyExt as _, Limited};
use hyper::body::Incoming;
use reconcile_core::meta::ResourceVersion;
use reconcile_core::text::{FieldPath, Reason};
use serde::de::DeserializeOwned;

use crate::errors::ApiError;

const MAX_BODY: usize = 4 * 1024 * 1024;

pub(super) async fn read_json<J: DeserializeOwned>(body: Incoming) -> Result<J, ApiError> {
    let bytes = Limited::new(body, MAX_BODY)
        .collect()
        .await
        .map_err(|_error| invalid_body())?
        .to_bytes();

    serde_json::from_slice(&bytes).map_err(|_error| invalid_body())
}

// An unparsable `from` is treated as 0.
pub(super) fn watch_from(query: Option<&str>) -> Option<ResourceVersion> {
    let mut watch = false;
    let mut from = None;

    for pair in query.unwrap_or_default().split('&') {
        match pair.split_once('=') {
            Some(("watch", "1")) => watch = true,
            Some(("from", value)) => from = value.parse::<u64>().ok(),
            _ => {}
        }
    }

    watch.then(|| ResourceVersion::new(from.unwrap_or_default()))
}

pub(super) fn decode_segment(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut source = value.bytes();

    while let Some(byte) = source.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }

        let pair = [source.next()?, source.next()?];
        bytes.push(u8::from_str_radix(core::str::from_utf8(&pair).ok()?, 16).ok()?);
    }

    String::from_utf8(bytes).ok()
}

const fn invalid_body() -> ApiError {
    ApiError::Invalid {
        field: FieldPath::new("body"),
        reason: Reason::new("InvalidJson"),
    }
}
