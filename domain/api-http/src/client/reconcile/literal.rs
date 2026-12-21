//! Literal reconcile path and query construction without percent-encoding.

use api::error::ApiError;

use super::{Pins, Target};

/// Returns the literal collection path for an API version and collection alias.
pub(super) fn collection(api_version: &str, collection: &str) -> Result<String, ApiError> {
    let (group, version) = split_version(api_version)?;
    validate_token("collection", collection)?;

    Ok(format!("/apis/{group}/{version}/{collection}"))
}

/// Returns the literal single resource path.
pub(super) fn resource(target: Target<'_>) -> Result<String, ApiError> {
    let base = collection(target.api_version, target.collection)?;
    validate_token("resource name", target.name)?;

    Ok(format!("{base}/{}", target.name))
}

/// Returns the literal single resource path with an optional columns query.
pub(super) fn get(target: Target<'_>, columns: bool) -> Result<String, ApiError> {
    let path = resource(target)?;

    Ok(if columns {
        format!("{path}?columns=1")
    } else {
        path
    })
}

/// Returns the literal status update path.
pub(super) fn status(target: Target<'_>) -> Result<String, ApiError> {
    Ok(format!("{}/status", resource(target)?))
}

/// Returns the literal finalizers update path.
pub(super) fn finalizers(target: Target<'_>) -> Result<String, ApiError> {
    Ok(format!("{}/finalizers", resource(target)?))
}

/// Appends UID and resource version precondition query parameters.
pub(super) fn pins(target: &str, pins: Pins) -> String {
    let Pins {
        uid,
        resource_version,
    } = pins;

    format!("{target}?uid={uid}&resource_version={resource_version}")
}

/// Returns the literal paged list path.
pub(super) fn list(
    api_version: &str,
    collection: &str,
    limit: usize,
    columns: bool,
    continue_token: Option<&str>,
) -> Result<String, ApiError> {
    let mut target = format!(
        "{}?limit={limit}",
        self::collection(api_version, collection)?
    );
    if columns {
        target.push_str("&columns=1");
    }
    if let Some(token) = continue_token {
        validate_token("continue token", token)?;
        target.push_str("&continue=");
        target.push_str(token);
    }

    Ok(target)
}

/// Returns the literal watch stream path.
pub(super) fn watch(api_version: &str, collection: &str, from: u64) -> Result<String, ApiError> {
    let base = self::collection(api_version, collection)?;

    Ok(format!("{base}?watch=1&from={from}"))
}

fn split_version(api_version: &str) -> Result<(&str, &str), ApiError> {
    let mut parts = api_version.split('/');
    let group = parts.next().unwrap_or_default();
    let version = parts.next().unwrap_or_default();
    if parts.next().is_some() || group.is_empty() || version.is_empty() {
        return Err(ApiError::invalid_request(format!(
            "invalid api_version '{api_version}': must be group/version"
        )));
    }
    validate_token("group", group)?;
    validate_token("version", version)?;

    Ok((group, version))
}

fn validate_token(target: &str, value: &str) -> Result<(), ApiError> {
    if !value.is_empty() && value.bytes().all(is_safe_byte) {
        return Ok(());
    }

    Err(ApiError::invalid_request(format!(
        "invalid {target} '{value}': must be non-empty and use only literal URI-safe ASCII characters"
    )))
}

fn is_safe_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~@+,:!$'()*;".contains(&byte)
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::{collection, finalizers, get, list, pins, resource, status, watch};
    use crate::client::reconcile::{Pins, Target};

    const API_VERSION: &str = "example.test/v1";
    const COLLECTION: &str = "widgets";

    const fn target(name: &str) -> Target<'_> {
        Target {
            api_version: API_VERSION,
            collection: COLLECTION,
            name,
        }
    }

    #[test]
    fn builds_literal_paths_with_slash_version() {
        // ARRANGE

        // ACT
        let collection = collection(API_VERSION, COLLECTION).unwrap();
        let resource = resource(target("one")).unwrap();
        let get = get(target("one"), true).unwrap();
        let status = status(target("one")).unwrap();
        let finalizers = finalizers(target("one")).unwrap();
        let pinned = pins(
            &status,
            Pins {
                uid: 3,
                resource_version: 7,
            },
        );

        // ASSERT
        assert_eq!(collection, "/apis/example.test/v1/widgets");
        assert_eq!(resource, "/apis/example.test/v1/widgets/one");
        assert_eq!(get, "/apis/example.test/v1/widgets/one?columns=1");
        assert_eq!(status, "/apis/example.test/v1/widgets/one/status");
        assert_eq!(finalizers, "/apis/example.test/v1/widgets/one/finalizers");
        assert_eq!(
            pinned,
            "/apis/example.test/v1/widgets/one/status?uid=3&resource_version=7"
        );
    }

    #[test]
    fn builds_list_and_watch_queries_literally() {
        // ARRANGE

        // ACT
        let first = list(API_VERSION, COLLECTION, 100, false, None).unwrap();
        let next = list(API_VERSION, COLLECTION, 100, false, Some("tok")).unwrap();
        let columns = list(API_VERSION, COLLECTION, 100, true, Some("tok")).unwrap();
        let watch = watch(API_VERSION, COLLECTION, 5).unwrap();

        // ASSERT
        assert_eq!(first, "/apis/example.test/v1/widgets?limit=100");
        assert_eq!(next, "/apis/example.test/v1/widgets?limit=100&continue=tok");
        assert_eq!(
            columns,
            "/apis/example.test/v1/widgets?limit=100&columns=1&continue=tok"
        );
        assert_eq!(watch, "/apis/example.test/v1/widgets?watch=1&from=5");
    }

    #[test]
    fn rejects_unsafe_tokens_versions_and_names() {
        // ARRANGE
        let unsafe_tokens = ["", "a/b", "a?b", "a&b", "a=b", "a b", "a%20b", "a\u{e9}b"];
        let unsafe_versions = ["", "v1", "a/b/c", "/v1", "example.test/", "a b/v1"];

        // ACT
        let token_results = unsafe_tokens
            .iter()
            .map(|token| collection(API_VERSION, token))
            .collect::<Vec<_>>();
        let version_results = unsafe_versions
            .iter()
            .map(|version| collection(version, COLLECTION))
            .collect::<Vec<_>>();
        let bad_name = resource(target("a b"));

        // ASSERT
        assert!(
            token_results
                .iter()
                .all(|result| matches!(result, Err(error) if error.code() == Code::InvalidRequest))
        );
        assert!(
            version_results
                .iter()
                .all(|result| matches!(result, Err(error) if error.code() == Code::InvalidRequest))
        );
        assert_eq!(
            bad_name.err().map(|error| error.code()),
            Some(Code::InvalidRequest)
        );
    }
}
