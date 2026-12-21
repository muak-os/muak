//! Path and query construction for the generic reconcile API.

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::error::WireError;
use reconcile_client::wire::identity::Precondition;

/// Default page size used when listing all resources across pages.
pub(crate) const LIST_LIMIT: usize = 100;

/// Builds the collection path for a kind.
pub(crate) fn collection(kind: &ResolvedKind) -> String {
    format!("/apis/{}/{}", kind.api_version, kind.plural)
}

/// Builds the resource path for a validated name.
pub(crate) fn resource(kind: &ResolvedKind, name: &str) -> Result<String, WireError> {
    validate_name(name)?;

    Ok(format!("{}/{name}", collection(kind)))
}

/// Builds the single resource GET path with optional computed columns.
pub(crate) fn get(kind: &ResolvedKind, name: &str, columns: bool) -> Result<String, WireError> {
    let target = resource(kind, name)?;

    Ok(if columns {
        format!("{target}?columns=1")
    } else {
        target
    })
}

/// Builds the status update path for a resource.
pub(crate) fn status(kind: &ResolvedKind, name: &str) -> Result<String, WireError> {
    Ok(format!("{}/status", resource(kind, name)?))
}

/// Builds the finalizers update path for a resource.
pub(crate) fn finalizers(kind: &ResolvedKind, name: &str) -> Result<String, WireError> {
    Ok(format!("{}/finalizers", resource(kind, name)?))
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
    kind: &ResolvedKind,
    limit: usize,
    continue_token: Option<&str>,
    columns: bool,
) -> Result<String, WireError> {
    let mut target = format!("{}?limit={limit}", collection(kind));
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
pub(crate) fn watch(kind: &ResolvedKind, from: u64) -> String {
    format!("{}?watch=1&from={from}", collection(kind))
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
    use reconcile_client::catalog::{Cardinality, ResolvedKind};
    use reconcile_client::wire::identity::Precondition;

    use super::{collection, finalizers, get, list, pins, resource, status, watch};

    fn kind() -> ResolvedKind {
        ResolvedKind {
            api_version: "example.test/v1".to_owned(),
            kind: "Widget".to_owned(),
            plural: "widgets".to_owned(),
            singular: "widget".to_owned(),
            short_names: vec!["wd".to_owned()],
            status: true,
            conditions: true,
            cardinality: Cardinality::Many,
            print_columns: Vec::new(),
        }
    }

    #[test]
    fn builds_collection_and_resource_paths_with_slash_version() {
        // ARRANGE
        let kind = kind();

        // ACT
        let collection = collection(&kind);
        let resource = resource(&kind, "one").unwrap();
        let status = status(&kind, "one").unwrap();
        let finalizers = finalizers(&kind, "one").unwrap();

        // ASSERT
        assert_eq!(collection, "/apis/example.test/v1/widgets");
        assert_eq!(resource, "/apis/example.test/v1/widgets/one");
        assert_eq!(status, "/apis/example.test/v1/widgets/one/status");
        assert_eq!(finalizers, "/apis/example.test/v1/widgets/one/finalizers");
    }

    #[test]
    fn builds_pins_list_and_watch_queries() {
        // ARRANGE
        let kind = kind();
        let precondition = Precondition {
            uid: 3,
            resource_version: 7,
        };

        // ACT
        let pinned = pins(&resource(&kind, "one").unwrap(), precondition);
        let first = list(&kind, 100, None, false).unwrap();
        let next = list(&kind, 100, Some("one"), false).unwrap();
        let with_columns = list(&kind, 100, Some("one"), true).unwrap();
        let watch = watch(&kind, 5);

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
        let kind = kind();

        // ACT
        let plain = get(&kind, "one", false).unwrap();
        let columns = get(&kind, "one", true).unwrap();

        // ASSERT
        assert_eq!(plain, "/apis/example.test/v1/widgets/one");
        assert_eq!(columns, "/apis/example.test/v1/widgets/one?columns=1");
    }

    #[test]
    fn accepts_normal_resource_names_and_continue_tokens() {
        // ARRANGE
        let kind = kind();
        let name = "a-b_c.d~e@f+g,h:i!j$k'l(m)n*o;p";

        // ACT
        let path = resource(&kind, name).unwrap();
        let query = list(&kind, 100, Some(name), false).unwrap();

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
        let kind = kind();
        let unsafe_names = [
            "", "a?b", "a&b", "a/b", "a#b", "a%b", "a=b", "a b", "a\u{e9}b",
        ];

        // ACT
        let errors = unsafe_names
            .iter()
            .map(|name| resource(&kind, name).unwrap_err())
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
        let kind = kind();
        let unsafe_tokens = ["", "a&limit=1", "a?b", "a b", "a\u{e9}b"];

        // ACT
        let errors = unsafe_tokens
            .iter()
            .map(|token| list(&kind, 100, Some(token), false).unwrap_err())
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            errors
                .iter()
                .all(|error| error.to_string().contains("invalid continue token"))
        );
    }
}
