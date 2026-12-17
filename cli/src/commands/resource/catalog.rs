use anyhow::{Result, anyhow};
use reconcile_api_unix::client::Client;
use serde_json::{Map, Value};

use super::error;

/// One kind entry of the daemon catalog.
#[derive(Debug)]
pub(crate) struct KindInfo {
    /// API version the kind is registered under.
    pub(crate) api_version: String,
    /// Canonical kind name.
    pub(crate) kind: String,
    /// Collection name used in API paths.
    pub(crate) plural: String,
    /// Singular resource name.
    pub(crate) singular: String,
    /// Short aliases accepted on the command line.
    pub(crate) short_names: Vec<String>,
    /// Print column names in definition order.
    pub(crate) print_columns: Vec<String>,
}

/// Parsed `GET /apis` catalog used to resolve resource arguments.
#[derive(Debug)]
pub(crate) struct Catalog {
    kinds: Vec<KindInfo>,
}

impl Catalog {
    /// Fetches and parses the catalog from the daemon.
    ///
    /// # Errors
    ///
    /// Returns transport, API envelope or catalog parsing errors.
    pub(crate) async fn fetch(client: &mut Client) -> Result<Self> {
        let response = client.request("GET", "/apis", None).await?;
        let value = error::success_json(&response)?;

        Self::from_json(&value)
    }

    /// Parses a catalog JSON value.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog lacks `kinds` or a kind entry is malformed.
    pub(crate) fn from_json(value: &Value) -> Result<Self> {
        let kinds = value
            .get("kinds")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("invalid catalog: missing kinds"))?;
        let mut parsed = Vec::with_capacity(kinds.len());
        for entry in kinds {
            parsed.push(KindInfo::from_json(entry)?);
        }

        Ok(Self { kinds: parsed })
    }

    /// Resolves a resource argument by plural, singular or short name.
    ///
    /// # Errors
    ///
    /// Returns an error naming the unknown resource argument.
    pub(crate) fn resolve(&self, resource: &str) -> Result<&KindInfo> {
        let kind = self.kinds.iter().find(|kind| kind.matches(resource));

        kind.ok_or_else(|| anyhow!("unknown resource '{resource}'"))
    }
}

impl KindInfo {
    fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| anyhow!("invalid catalog: kind entry must be an object"))?;

        Ok(Self {
            api_version: required_string(object, "api_version")?,
            kind: required_string(object, "kind")?,
            plural: required_string(object, "plural")?,
            singular: required_string(object, "singular")?,
            short_names: string_array(object, "short_names")?,
            print_columns: string_array(object, "print_columns")?,
        })
    }

    fn matches(&self, resource: &str) -> bool {
        self.plural.as_str() == resource
            || self.singular.as_str() == resource
            || self.short_names.iter().any(|short| short == resource)
    }
}

/// Rejects resource names that cannot be interpolated into a literal URI path.
///
/// # Errors
///
/// Returns an error naming the invalid resource name when it is empty or contains
/// characters outside the literal URI-safe ASCII set.
pub(crate) fn validate_name(name: &str) -> Result<()> {
    validate_literal("resource name", name)
}

/// Rejects `continue` tokens that cannot be interpolated into a literal URI query.
///
/// # Errors
///
/// Returns an error naming the invalid continue token when it is empty or contains
/// characters outside the literal URI-safe ASCII set.
pub(crate) fn validate_continue_token(token: &str) -> Result<()> {
    validate_literal("continue token", token)
}

fn required_string(object: &Map<String, Value>, field: &str) -> Result<String> {
    let value = object
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("invalid catalog: '{field}' must be a string"))?;

    Ok(value.to_owned())
}

fn string_array(object: &Map<String, Value>, field: &str) -> Result<Vec<String>> {
    let items = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("invalid catalog: '{field}' must be an array"))?;
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        let value = item
            .as_str()
            .ok_or_else(|| anyhow!("invalid catalog: '{field}' entries must be strings"))?;
        values.push(value.to_owned());
    }

    Ok(values)
}

fn validate_literal(target: &str, value: &str) -> Result<()> {
    if !value.is_empty() && value.bytes().all(is_safe_byte) {
        return Ok(());
    }

    Err(anyhow!(
        "invalid {target} '{value}': must be non-empty and use only literal URI-safe ASCII characters"
    ))
}

fn is_safe_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~@+,:!$'()*;".contains(&byte)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Catalog, validate_continue_token, validate_name};

    fn catalog() -> Catalog {
        Catalog::from_json(&json!({
            "kinds": [{
                "api_version": "muak.dev/v1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "short_names": ["ln"],
                "print_columns": ["Ready", "Admin"],
            }],
        }))
        .unwrap()
    }

    #[test]
    fn resolves_plural_singular_and_short_names() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let plural = catalog.resolve("links").unwrap();
        let singular = catalog.resolve("link").unwrap();
        let short = catalog.resolve("ln").unwrap();

        // ASSERT
        assert_eq!(plural.kind, "Link");
        assert_eq!(singular.kind, "Link");
        assert_eq!(short.kind, "Link");
        assert_eq!(plural.print_columns, ["Ready", "Admin"]);
    }

    #[test]
    fn unknown_resource_reports_the_argument() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let error = catalog.resolve("widgets").unwrap_err();

        // ASSERT
        assert_eq!(error.to_string(), "unknown resource 'widgets'");
    }

    #[test]
    fn missing_kinds_is_rejected() {
        // ARRANGE
        let value = json!({});

        // ACT
        let error = Catalog::from_json(&value).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("missing kinds"));
    }

    #[test]
    fn lookup_validation_accepts_literal_uri_safe_names() {
        // ARRANGE
        let accepted = ["muak-dummy0", "eth0.100", "a_b-c~d@e+f,g:h!i$j'k(l)m*n;o"];

        // ACT
        let results = accepted
            .iter()
            .map(|name| validate_name(name))
            .collect::<Vec<_>>();

        // ASSERT
        assert!(results.iter().all(Result::is_ok));
    }

    #[test]
    fn lookup_validation_rejects_uri_dangerous_names() {
        // ARRANGE
        let rejected = [
            "",
            "a?columns=1",
            "a&b",
            "a/b",
            "a b",
            "é",
            "a#b",
            "a%b",
            "a=b",
        ];

        // ACT
        let errors = rejected
            .iter()
            .map(|name| validate_name(name).unwrap_err().to_string())
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            errors
                .iter()
                .all(|error| error.contains("invalid resource name"))
        );
    }

    #[test]
    fn continue_token_validation_rejects_uri_dangerous_tokens() {
        // ARRANGE
        let token = "link&limit=1";

        // ACT
        let error = validate_continue_token(token).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("invalid continue token"));
    }
}
