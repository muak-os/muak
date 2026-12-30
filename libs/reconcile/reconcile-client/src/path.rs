//! Transport-neutral path and query builders for the reconcile API.

use crate::error::WireError;
use crate::wire::identity::Precondition;

/// Default page size used when listing all resources across pages.
pub const LIST_LIMIT: usize = 100;

/// Path components identifying one resource kind and resource name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target<'a> {
    /// API version in exact `group/version` form.
    pub api_version: &'a str,
    /// Plural collection name used in paths.
    pub collection: &'a str,
    /// Resource name; must be non-empty literal URI-safe ASCII when used in paths.
    pub name: &'a str,
}

impl<'a> Target<'a> {
    /// Builds path components for one resource.
    #[must_use = "creates path components"]
    pub const fn new(api_version: &'a str, collection: &'a str, name: &'a str) -> Self {
        Self {
            api_version,
            collection,
            name,
        }
    }
}

/// Builds the collection path for an API version and collection name.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the API version is not an exact safe `group/version` pair or
/// the collection is not a safe literal token.
pub fn collection(api_version: &str, collection: &str) -> Result<String, WireError> {
    validate_api_version(api_version)?;
    validate_literal("collection", collection)?;

    Ok(format!("/apis/{api_version}/{collection}"))
}

/// Builds the resource path for a validated target.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the API version, collection, or resource name is unsafe.
pub fn resource(target: Target<'_>) -> Result<String, WireError> {
    validate_literal("resource name", target.name)?;
    let base = collection(target.api_version, target.collection)?;

    Ok(format!("{base}/{}", target.name))
}

/// Builds the single resource GET path with optional computed columns.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the API version, collection, or resource name is unsafe.
pub fn get(target: Target<'_>, columns: bool) -> Result<String, WireError> {
    let target = resource(target)?;

    Ok(if columns {
        format!("{target}?columns=1")
    } else {
        target
    })
}

/// Builds the status update path for a resource.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the API version, collection, or resource name is unsafe.
pub fn status(target: Target<'_>) -> Result<String, WireError> {
    Ok(format!("{}/status", resource(target)?))
}

/// Builds the finalizers update path for a resource.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the API version, collection, or resource name is unsafe.
pub fn finalizers(target: Target<'_>) -> Result<String, WireError> {
    Ok(format!("{}/finalizers", resource(target)?))
}

/// Appends UID and resource version precondition query parameters.
#[must_use = "returns the pinned path"]
pub fn pins(target: &str, precondition: Precondition) -> String {
    format!(
        "{target}?uid={}&resource_version={}",
        precondition.uid, precondition.resource_version
    )
}

/// Builds the paged list path with optional columns and continue token.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the API version, collection, or continue token is unsafe.
pub fn list(
    api_version: &str,
    collection: &str,
    limit: usize,
    continue_token: Option<&str>,
    columns: bool,
) -> Result<String, WireError> {
    let mut target = format!(
        "{}?limit={limit}",
        self::collection(api_version, collection)?
    );
    if columns {
        target.push_str("&columns=1");
    }
    if let Some(token) = continue_token {
        validate_token(token)?;
        target.push_str("&continue=");
        target.push_str(token);
    }

    Ok(target)
}

/// Builds the collection watch stream path from a resource version cursor.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the API version or collection is unsafe.
pub fn watch(api_version: &str, collection: &str, from: u64) -> Result<String, WireError> {
    Ok(format!(
        "{}?watch=1&from={from}",
        self::collection(api_version, collection)?
    ))
}

/// Validates a continue token against the literal URI-safe ASCII set.
///
/// # Errors
///
/// Returns [`WireError::Other`] when the token is empty or contains unsafe characters.
pub fn validate_token(token: &str) -> Result<(), WireError> {
    validate_literal("continue token", token)
}

fn validate_api_version(api_version: &str) -> Result<(), WireError> {
    let mut segments = api_version.split('/');
    let group = segments.next().unwrap_or_default();
    let version = segments.next().unwrap_or_default();
    if group.is_empty() || version.is_empty() || segments.next().is_some() {
        return Err(WireError::Other(format!(
            "invalid api_version '{api_version}': must be exactly group/version"
        )));
    }
    if !is_literal(group) || !is_literal(version) {
        return Err(WireError::Other(format!(
            "invalid api_version '{api_version}': segments must use only literal URI-safe ASCII characters"
        )));
    }

    Ok(())
}

fn validate_literal(target: &str, value: &str) -> Result<(), WireError> {
    if is_literal(value) {
        return Ok(());
    }

    Err(WireError::Other(format!(
        "invalid {target} '{value}': must be non-empty and use only literal URI-safe ASCII characters"
    )))
}

fn is_literal(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(is_safe_byte)
}

fn is_safe_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~@+,:!$'()*;".contains(&byte)
}

#[cfg(test)]
mod tests {
    use super::{
        LIST_LIMIT, Target, collection, finalizers, get, list, pins, resource, status,
        validate_token, watch,
    };
    use crate::wire::identity::Precondition;

    const API_VERSION: &str = "example.test/v1";
    const COLLECTION: &str = "widgets";

    fn target(name: &str) -> Target<'_> {
        Target::new(API_VERSION, COLLECTION, name)
    }

    #[test]
    fn builds_collection_and_resource_paths_with_slash_version() {
        // ARRANGE
        let target = target("one");

        // ACT
        let collection = collection(API_VERSION, COLLECTION).unwrap();
        let resource = resource(target).unwrap();
        let status = status(target).unwrap();
        let finalizers = finalizers(target).unwrap();

        // ASSERT
        assert_eq!(collection, "/apis/example.test/v1/widgets");
        assert_eq!(resource, "/apis/example.test/v1/widgets/one");
        assert_eq!(status, "/apis/example.test/v1/widgets/one/status");
        assert_eq!(finalizers, "/apis/example.test/v1/widgets/one/finalizers");
    }

    #[test]
    fn builds_pins_list_and_watch_queries() {
        // ARRANGE
        let precondition = Precondition {
            uid: 3,
            resource_version: 7,
        };
        let target = resource(target("one")).unwrap();

        // ACT
        let pinned = pins(&target, precondition);
        let first = list(API_VERSION, COLLECTION, LIST_LIMIT, None, false).unwrap();
        let next = list(API_VERSION, COLLECTION, LIST_LIMIT, Some("one"), false).unwrap();
        let with_columns = list(API_VERSION, COLLECTION, LIST_LIMIT, Some("one"), true).unwrap();
        let watch = watch(API_VERSION, COLLECTION, 5).unwrap();

        // ASSERT
        assert_eq!(
            pinned,
            "/apis/example.test/v1/widgets/one?uid=3&resource_version=7"
        );
        assert_eq!(first, "/apis/example.test/v1/widgets?limit=100");
        assert_eq!(next, "/apis/example.test/v1/widgets?limit=100&continue=one");
        assert_eq!(
            with_columns,
            "/apis/example.test/v1/widgets?limit=100&columns=1&continue=one"
        );
        assert_eq!(watch, "/apis/example.test/v1/widgets?watch=1&from=5");
    }

    #[test]
    fn builds_get_paths_with_optional_columns() {
        // ARRANGE
        let target = target("one");

        // ACT
        let plain = get(target, false).unwrap();
        let columns = get(target, true).unwrap();

        // ASSERT
        assert_eq!(plain, "/apis/example.test/v1/widgets/one");
        assert_eq!(columns, "/apis/example.test/v1/widgets/one?columns=1");
    }

    #[test]
    fn accepts_normal_resource_names_and_continue_tokens() {
        // ARRANGE
        let name = "a-b_c.d~e@f+g,h:i!j$k'l(m)n*o;p";

        // ACT
        let path = resource(Target::new(API_VERSION, COLLECTION, name)).unwrap();
        let query = list(API_VERSION, COLLECTION, LIST_LIMIT, Some(name), false).unwrap();
        let validated = validate_token(name);

        // ASSERT
        assert_eq!(path, format!("/apis/example.test/v1/widgets/{name}"));
        assert_eq!(
            query,
            format!("/apis/example.test/v1/widgets?limit=100&continue={name}")
        );
        validated.unwrap();
    }

    #[test]
    fn rejects_unsafe_resource_names_and_tokens() {
        // ARRANGE
        let unsafe_values = [
            "", "a?b", "a&b", "a/b", "a#b", "a%b", "a=b", "a b", "a\u{e9}b",
        ];

        // ACT
        let name_errors = unsafe_values
            .iter()
            .map(|name| resource(Target::new(API_VERSION, COLLECTION, name)).unwrap_err())
            .collect::<Vec<_>>();
        let token_errors = unsafe_values
            .iter()
            .map(|token| list(API_VERSION, COLLECTION, LIST_LIMIT, Some(token), false).unwrap_err())
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            name_errors
                .iter()
                .all(|error| error.to_string().contains("invalid resource name"))
        );
        assert!(
            token_errors
                .iter()
                .all(|error| error.to_string().contains("invalid continue token"))
        );
    }

    #[test]
    fn rejects_non_exact_or_unsafe_api_versions() {
        // ARRANGE
        let versions = [
            "v1",
            "example.test/v1/extra",
            "/v1",
            "example.test/",
            "",
            "bad?/v1",
            "example.test/v 1",
        ];

        // ACT
        let errors = versions
            .iter()
            .map(|version| collection(version, COLLECTION).unwrap_err().to_string())
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            errors
                .iter()
                .all(|error| error.contains("invalid api_version")),
            "{errors:?}"
        );
    }

    #[test]
    fn rejects_unsafe_collections() {
        // ARRANGE
        let collections = ["", "a/b", "a?b", "a b", "a\u{e9}b"];

        // ACT
        let errors = collections
            .iter()
            .map(|collection| {
                self::collection(API_VERSION, collection)
                    .unwrap_err()
                    .to_string()
            })
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            errors
                .iter()
                .all(|error| error.contains("invalid collection")),
            "{errors:?}"
        );
    }
}
