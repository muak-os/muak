//! Wire vocabulary and catalog error types.

use thiserror::Error;

/// Error resolving a kind from the catalog.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ResolveError {
    /// The catalog has no resource definition for the API version.
    #[error("unknown api_version `{0}`")]
    UnknownApiVersion(String),
    /// The API version exists but has no definition for the kind.
    #[error("unknown kind `{kind}` for api_version `{api_version}`")]
    UnknownKind {
        /// Requested API version.
        api_version: String,
        /// Requested kind name.
        kind: String,
    },
    /// The catalog has no collection matching the alias.
    #[error("unknown resource '{0}'")]
    UnknownAlias(String),
    /// The catalog payload did not match the wire shape.
    #[error("malformed catalog: {0}")]
    MalformedCatalog(String),
}

/// Error returned while parsing or resolving wire and catalog values.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WireError {
    /// Catalog kind resolution failed.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// Wire payload did not match the expected shape.
    #[error("decode error: {0}")]
    Decode(String),
    /// Invalid input or another wire failure.
    #[error("{0}")]
    Other(String),
}

impl WireError {
    /// Builds a decode failure with a message.
    #[must_use = "the failure must be returned to the caller"]
    pub fn decode<S: Into<String>>(message: S) -> Self {
        Self::Decode(message.into())
    }
}

#[cfg(test)]
mod tests {
    use super::{ResolveError, WireError};

    #[test]
    fn resolve_error_display_matches_the_wire_contract() {
        // ARRANGE
        let errors = [
            ResolveError::UnknownApiVersion(String::from("v1")),
            ResolveError::UnknownKind {
                api_version: String::from("v1"),
                kind: String::from("Widget"),
            },
            ResolveError::UnknownAlias(String::from("widgets")),
            ResolveError::MalformedCatalog(String::from("kinds[0]: bad")),
        ];

        // ACT
        let texts = errors.map(|error| error.to_string());

        // ASSERT
        assert_eq!(
            texts,
            [
                "unknown api_version `v1`",
                "unknown kind `Widget` for api_version `v1`",
                "unknown resource 'widgets'",
                "malformed catalog: kinds[0]: bad",
            ]
        );
    }

    #[test]
    fn wire_error_wraps_resolve_and_display() {
        // ARRANGE
        let resolve = WireError::from(ResolveError::UnknownAlias(String::from("widgets")));
        let decode = WireError::decode("bad shape");
        let other = WireError::Other(String::from("bad input"));

        // ACT
        let texts = [resolve.to_string(), decode.to_string(), other.to_string()];

        // ASSERT
        assert_eq!(
            texts,
            [
                "unknown resource 'widgets'",
                "decode error: bad shape",
                "bad input"
            ]
        );
        assert!(matches!(
            resolve,
            WireError::Resolve(ResolveError::UnknownAlias(_))
        ));
        assert!(matches!(decode, WireError::Decode(ref message) if message == "bad shape"));
    }
}
