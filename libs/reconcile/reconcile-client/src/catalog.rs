//! Catalog kinds parsing and resolution for the reconcile API.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{ResolveError, WireError};

/// Resource cardinality declared by a kind definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Cardinality {
    /// Multiple resources per kind.
    Many,
    /// At most one resource per kind.
    Single,
}

/// Resolved kind metadata returned by `GET /apis`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ResolvedKind {
    /// API version containing the kind.
    pub api_version: String,
    /// Kind name used in resource payloads.
    pub kind: String,
    /// Plural collection name used in paths.
    pub plural: String,
    /// Singular collection name.
    pub singular: String,
    /// Short aliases accepted by the API.
    pub short_names: Vec<String>,
    /// Whether the kind exposes a status subresource.
    pub status: bool,
    /// Whether the kind status carries conditions.
    pub conditions: bool,
    /// Resource cardinality declared by the catalog.
    pub cardinality: Cardinality,
    /// Display column names in definition order.
    pub print_columns: Vec<String>,
}

impl ResolvedKind {
    /// Parses one catalog kind object with clear field errors.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::Decode`] when a field is missing or has the wrong type.
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let object = as_object(value, "kind entry")?;

        Ok(Self {
            api_version: string_field(object, "api_version", "kind entry")?,
            kind: string_field(object, "kind", "kind entry")?,
            plural: string_field(object, "plural", "kind entry")?,
            singular: string_field(object, "singular", "kind entry")?,
            short_names: string_array_field(object, "short_names", "kind entry")?,
            status: bool_field(object, "status", "kind entry")?,
            conditions: bool_field(object, "conditions", "kind entry")?,
            cardinality: cardinality_field(object, "cardinality", "kind entry")?,
            print_columns: string_array_field(object, "print_columns", "kind entry")?,
        })
    }

    /// Returns the resource cardinality declared by the catalog.
    #[must_use = "returns the resource cardinality"]
    pub const fn cardinality(&self) -> Cardinality {
        self.cardinality
    }

    fn matches_collection(&self, collection: &str) -> bool {
        self.plural == collection
            || self.singular == collection
            || self.short_names.iter().any(|short| short == collection)
    }
}

/// Catalog of kinds returned by the API.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Catalog {
    kinds: Vec<ResolvedKind>,
}

#[derive(Deserialize)]
struct CatalogBody {
    kinds: Vec<Value>,
}

impl Catalog {
    /// Parses a `GET /apis` catalog payload.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::Decode`] when the payload is not a JSON object, and
    /// [`WireError::Resolve`] with [`ResolveError::MalformedCatalog`] when the catalog kind list
    /// or an entry is malformed.
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        if value.as_object().is_none() {
            return Err(WireError::decode("catalog must be a JSON object"));
        }
        let body = CatalogBody::deserialize(value)
            .map_err(|error| malformed(&format!("invalid catalog: {error}")))?;
        let mut kinds = Vec::with_capacity(body.kinds.len());
        for (index, entry) in body.kinds.iter().enumerate() {
            kinds.push(parse_entry(entry, index)?);
        }

        Ok(Self { kinds })
    }

    /// Resolves a kind by exact API version and kind name.
    ///
    /// # Errors
    ///
    /// Returns [`ResolveError::UnknownApiVersion`] when no entry matches the API version and
    /// [`ResolveError::UnknownKind`] when the version exists without the requested kind.
    pub fn resolve(&self, api_version: &str, kind: &str) -> Result<&ResolvedKind, WireError> {
        let version_exists = self
            .kinds
            .iter()
            .any(|entry| entry.api_version == api_version);
        if !version_exists {
            return Err(ResolveError::UnknownApiVersion(api_version.to_owned()).into());
        }

        self.kinds
            .iter()
            .find(|entry| entry.api_version == api_version && entry.kind == kind)
            .ok_or_else(|| unknown_kind(api_version, kind))
    }

    /// Resolves the first kind matching a plural, singular or short collection name across all
    /// API versions.
    #[must_use = "callers need to handle unknown collections"]
    pub fn resolve_alias(&self, collection: &str) -> Option<&ResolvedKind> {
        self.kinds
            .iter()
            .find(|entry| entry.matches_collection(collection))
    }

    /// Returns catalog entries in server order.
    #[must_use = "callers need the catalog entries"]
    pub fn kinds(&self) -> &[ResolvedKind] {
        &self.kinds
    }
}

fn parse_entry(entry: &Value, index: usize) -> Result<ResolvedKind, WireError> {
    ResolvedKind::parse(entry).map_err(|error| malformed(&format!("kinds[{index}]: {error}")))
}

fn malformed(message: &str) -> WireError {
    WireError::from(ResolveError::MalformedCatalog(message.to_owned()))
}

fn unknown_kind(api_version: &str, kind: &str) -> WireError {
    ResolveError::UnknownKind {
        api_version: api_version.to_owned(),
        kind: kind.to_owned(),
    }
    .into()
}

fn as_object<'a>(value: &'a Value, context: &str) -> Result<&'a Map<String, Value>, WireError> {
    value
        .as_object()
        .ok_or_else(|| WireError::decode(format!("{context} must be a JSON object")))
}

fn string_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<String, WireError> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| WireError::decode(format!("{context} missing string field `{field}`")))
}

fn bool_field(object: &Map<String, Value>, field: &str, context: &str) -> Result<bool, WireError> {
    object
        .get(field)
        .and_then(Value::as_bool)
        .ok_or_else(|| WireError::decode(format!("{context} missing bool field `{field}`")))
}

fn string_array_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<Vec<String>, WireError> {
    let array = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| WireError::decode(format!("{context} missing array field `{field}`")))?;
    let mut values = Vec::with_capacity(array.len());
    for (index, value) in array.iter().enumerate() {
        let text = value.as_str().ok_or_else(|| {
            WireError::decode(format!("{context} `{field}[{index}]` must be a string"))
        })?;
        values.push(text.to_owned());
    }

    Ok(values)
}

fn cardinality_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<Cardinality, WireError> {
    let value = object
        .get(field)
        .ok_or_else(|| WireError::decode(format!("{context} missing string field `{field}`")))?;
    Cardinality::deserialize(value).map_err(|error| {
        WireError::decode(format!(
            "{context} `{field}` must be `many` or `single`: {error}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Cardinality, Catalog, ResolvedKind};
    use crate::error::{ResolveError, WireError};

    fn catalog() -> Catalog {
        Catalog::parse(&json!({
            "kinds": [
                {
                    "api_version": "example.test/v1",
                    "kind": "Widget",
                    "plural": "widgets",
                    "singular": "widget",
                    "short_names": ["wd"],
                    "status": true,
                    "conditions": true,
                    "cardinality": "many",
                    "print_columns": ["Ready"]
                },
                {
                    "api_version": "other.test/v1",
                    "kind": "Gadget",
                    "plural": "gadgets",
                    "singular": "gadget",
                    "short_names": [],
                    "status": false,
                    "conditions": false,
                    "cardinality": "single",
                    "print_columns": []
                }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn parses_entries_in_order() {
        // ARRANGE
        let value = json!({
            "kinds": [{
                "api_version": "example.test/v1",
                "kind": "Widget",
                "plural": "widgets",
                "singular": "widget",
                "short_names": ["wd", "w"],
                "status": true,
                "conditions": true,
                "cardinality": "many",
                "print_columns": ["Ready", "Admin"]
            }]
        });

        // ACT
        let catalog = Catalog::parse(&value).unwrap();

        // ASSERT
        assert_eq!(catalog.kinds().len(), 1);
        let kind = &catalog.kinds()[0];
        assert_eq!(kind.api_version, "example.test/v1");
        assert_eq!(kind.kind, "Widget");
        assert_eq!(kind.plural, "widgets");
        assert_eq!(kind.singular, "widget");
        assert_eq!(kind.short_names, vec!["wd".to_owned(), "w".to_owned()]);
        assert!(kind.status);
        assert!(kind.conditions);
        assert_eq!(kind.cardinality, Cardinality::Many);
        assert_eq!(kind.cardinality(), Cardinality::Many);
        assert_eq!(
            kind.print_columns,
            vec!["Ready".to_owned(), "Admin".to_owned()]
        );
    }

    #[test]
    fn parses_single_cardinality() {
        // ARRANGE
        let value = json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "plural": "widgets",
            "singular": "widget",
            "short_names": [],
            "status": false,
            "conditions": false,
            "cardinality": "single",
            "print_columns": []
        });

        // ACT
        let kind = ResolvedKind::parse(&value).unwrap();

        // ASSERT
        assert_eq!(kind.cardinality(), Cardinality::Single);
    }

    #[test]
    fn rejects_missing_and_invalid_cardinality_with_context() {
        // ARRANGE
        let missing = json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "plural": "widgets",
            "singular": "widget",
            "short_names": [],
            "status": false,
            "conditions": false,
            "print_columns": []
        });
        let invalid = json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "plural": "widgets",
            "singular": "widget",
            "short_names": [],
            "status": false,
            "conditions": false,
            "cardinality": "several",
            "print_columns": []
        });

        // ACT
        let missing_error = Catalog::parse(&json!({"kinds": [missing]})).unwrap_err();
        let invalid_error = Catalog::parse(&json!({"kinds": [invalid]})).unwrap_err();

        // ASSERT
        assert!(missing_error.to_string().contains("cardinality"));
        assert!(missing_error.to_string().contains("kinds[0]"));
        assert!(invalid_error.to_string().contains("several"));
        assert!(invalid_error.to_string().contains("kinds[0]"));
    }

    #[test]
    fn serializes_catalog_in_parser_shape() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let value = serde_json::to_value(&catalog).unwrap();
        let round_trip = Catalog::parse(&value).unwrap();

        // ASSERT
        assert_eq!(value["kinds"].as_array().map(Vec::len), Some(2));
        assert_eq!(value["kinds"][1]["cardinality"], json!("single"));
        assert_eq!(round_trip, catalog);
    }

    #[test]
    fn resolves_exact_version_and_kind() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let widget = catalog.resolve("example.test/v1", "Widget").unwrap();

        // ASSERT
        assert_eq!(widget.plural, "widgets");
        assert_eq!(widget.kind, "Widget");
    }

    #[test]
    fn resolves_collection_aliases() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let plural = catalog.resolve_alias("widgets").unwrap();
        let singular = catalog.resolve_alias("widget").unwrap();
        let short = catalog.resolve_alias("wd").unwrap();
        let missing = catalog.resolve_alias("widgets-other");

        // ASSERT
        assert_eq!(plural.kind, "Widget");
        assert_eq!(singular.kind, "Widget");
        assert_eq!(short.kind, "Widget");
        assert!(missing.is_none());
    }

    #[test]
    fn distinguishes_unknown_version_from_unknown_kind() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let version_error = catalog.resolve("missing.test/v1", "Widget").unwrap_err();
        let kind_error = catalog.resolve("example.test/v1", "Gadget").unwrap_err();

        // ASSERT
        assert!(matches!(
            version_error,
            WireError::Resolve(ResolveError::UnknownApiVersion(_))
        ));
        assert!(matches!(
            kind_error,
            WireError::Resolve(ResolveError::UnknownKind { .. })
        ));
    }

    #[test]
    fn rejects_malformed_catalog_shapes() {
        // ARRANGE
        let non_object = json!([]);
        let missing_kinds = json!({});
        let bad_entry = json!({"kinds": [{"api_version": "v1"}]});
        let bad_field = json!({
            "kinds": [{
                "api_version": "v1",
                "kind": "Widget",
                "plural": "widgets",
                "singular": "widget",
                "short_names": [],
                "status": "yes",
                "conditions": false,
                "cardinality": "many",
                "print_columns": []
            }]
        });

        // ACT
        let non_object = Catalog::parse(&non_object).unwrap_err();
        let missing = Catalog::parse(&missing_kinds).unwrap_err();
        let entry = Catalog::parse(&bad_entry).unwrap_err();
        let field = Catalog::parse(&bad_field).unwrap_err();

        // ASSERT
        assert!(matches!(
            non_object,
            WireError::Decode(ref message) if message == "catalog must be a JSON object"
        ));
        assert!(matches!(
            missing,
            WireError::Resolve(ResolveError::MalformedCatalog(_))
        ));
        assert!(matches!(
            entry,
            WireError::Resolve(ResolveError::MalformedCatalog(_))
        ));
        assert!(entry.to_string().contains("kinds[0]"));
        assert!(field.to_string().contains("status"));
    }
}
