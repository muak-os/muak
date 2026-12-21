//! Path and query construction for the generic reconcile API.

use reconcile_client::error::WireError;
use reconcile_client::wire::identity::Precondition;

/// Default page size used when listing all resources across pages.
pub(crate) const LIST_LIMIT: usize = 100;

/// Builds the collection path for an API version and collection name.
pub(crate) fn collection(api_version: &str, plural: &str) -> String {
    format!("/apis/{api_version}/{plural}")
}

/// Builds the resource path for a validated name.
pub(crate) fn resource(api_version: &str, plural: &str, name: &str) -> Result<String, WireError> {
    validate_name(name)?;

    Ok(format!("{}/{name}", collection(api_version, plural)))
}

/// Builds the single resource GET path with optional computed columns.
pub(crate) fn get(
    api_version: &str,
    plural: &str,
    name: &str,
    columns: bool,
) -> Result<String, WireError> {
    let target = resource(api_version, plural, name)?;

    Ok(if columns {
        format!("{target}?columns=1")
    } else {
        target
    })
}

/// Builds the status update path for a resource.
pub(crate) fn status(api_version: &str, plural: &str, name: &str) -> Result<String, WireError> {
    Ok(format!("{}/status", resource(api_version, plural, name)?))
}

/// Builds the finalizers update path for a resource.
pub(crate) fn finalizers(api_version: &str, plural: &str, name: &str) -> Result<String, WireError> {
    Ok(format!(
        "{}/finalizers",
        resource(api_version, plural, name)?
    ))
}

/// Appends UID and resource version precondition query parameters.
pub(crate) fn pins(target: &str, precondition: Precondition) -> String {
    format!(
        "{target}?uid={}&resource_version={}",
        precondition.uid, precondition.resource_version
    )
}

/// Builds the paged list path with optional columns and continue token.
pub(crate) fn list(
    api_version: &str,
    plural: &str,
    limit: usize,
    continue_token: Option<&str>,
    columns: bool,
) -> Result<String, WireError> {
    let mut target = format!("{}?limit={limit}", collection(api_version, plural));
    if columns {
        target.push_str("&columns=1");
    }
    if let Some(token) = continue_token {
        validate_continue_token(token)?;
        target.push_str("&continue=");
        target.push_str(token);
    }

    Ok(target)
}

/// Builds the watch stream path from a resource version cursor.
pub(crate) fn watch(api_version: &str, plural: &str, from: u64) -> String {
    format!("{}?watch=1&from={from}", collection(api_version, plural))
}

fn validate_name(name: &str) -> Result<(), WireError> {
    validate_literal("resource name", name)
}

fn validate_continue_token(token: &str) -> Result<(), WireError> {
    validate_literal("continue token", token)
}

fn validate_literal(target: &str, value: &str) -> Result<(), WireError> {
    if !value.is_empty() && value.bytes().all(is_safe_byte) {
        return Ok(());
    }

    Err(WireError::Other(format!(
        "invalid {target} '{value}': must be non-empty and use only literal URI-safe ASCII characters"
    )))
}

fn is_safe_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~@+,:!$'()*;".contains(&byte)
}

#[cfg(test)]
mod tests {
    use reconcile_client::wire::identity::Precondition;

    use super::{collection, finalizers, get, list, pins, resource, status, watch};

    const API_VERSION: &str = "example.test/v1";
    const PLURAL: &str = "widgets";

    #[test]
    fn builds_collection_and_resource_paths_with_slash_version() {
        // ARRANGE
        let api_version = API_VERSION;
        let plural = PLURAL;

        // ACT
        let collection = collection(api_version, plural);
        let resource = resource(api_version, plural, "one").unwrap();
        let status = status(api_version, plural, "one").unwrap();
        let finalizers = finalizers(api_version, plural, "one").unwrap();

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
        let target = resource(API_VERSION, PLURAL, "one").unwrap();

        // ACT
        let pinned = pins(&target, precondition);
        let first = list(API_VERSION, PLURAL, 100, None, false).unwrap();
        let next = list(API_VERSION, PLURAL, 100, Some("one"), false).unwrap();
        let with_columns = list(API_VERSION, PLURAL, 100, Some("one"), true).unwrap();
        let watch = watch(API_VERSION, PLURAL, 5);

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
        let plain_target = (API_VERSION, PLURAL, "one");

        // ACT
        let plain = get(plain_target.0, plain_target.1, plain_target.2, false).unwrap();
        let columns = get(plain_target.0, plain_target.1, plain_target.2, true).unwrap();

        // ASSERT
        assert_eq!(plain, "/apis/example.test/v1/widgets/one");
        assert_eq!(columns, "/apis/example.test/v1/widgets/one?columns=1");
    }

    #[test]
    fn accepts_normal_resource_names_and_continue_tokens() {
        // ARRANGE
        let name = "a-b_c.d~e@f+g,h:i!j$k'l(m)n*o;p";

        // ACT
        let path = resource(API_VERSION, PLURAL, name).unwrap();
        let query = list(API_VERSION, PLURAL, 100, Some(name), false).unwrap();

        // ASSERT
        assert_eq!(path, format!("/apis/example.test/v1/widgets/{name}"));
        assert_eq!(
            query,
            format!("/apis/example.test/v1/widgets?limit=100&continue={name}")
        );
    }

    #[test]
    fn rejects_unsafe_resource_names() {
        // ARRANGE
        let unsafe_names = [
            "", "a?b", "a&b", "a/b", "a#b", "a%b", "a=b", "a b", "a\u{e9}b",
        ];

        // ACT
        let errors = unsafe_names
            .iter()
            .map(|name| resource(API_VERSION, PLURAL, name).unwrap_err())
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            errors
                .iter()
                .all(|error| error.to_string().contains("invalid resource name"))
        );
    }

    #[test]
    fn rejects_unsafe_continue_tokens() {
        // ARRANGE
        let unsafe_tokens = ["", "a&limit=1", "a?b", "a b", "a\u{e9}b"];

        // ACT
        let errors = unsafe_tokens
            .iter()
            .map(|token| list(API_VERSION, PLURAL, 100, Some(token), false).unwrap_err())
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            errors
                .iter()
                .all(|error| error.to_string().contains("invalid continue token"))
        );
    }
}
