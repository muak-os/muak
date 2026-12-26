//! Shared serde round-trip helper for the API integration tests.

#![cfg(test)]

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Serializes a value to JSON and deserializes it back, asserting equality.
pub(crate) fn roundtrip<T>(value: &T)
where
    T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
{
    let json = serde_json::to_string(value).expect("serializes value");
    let decoded: T = serde_json::from_str(&json).expect("deserializes value");
    assert_eq!(&decoded, value, "roundtrip must preserve value");
}
