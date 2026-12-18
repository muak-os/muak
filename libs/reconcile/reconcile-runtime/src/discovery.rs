//! Catalog kind resolution from the API catalog wire payload.

use serde_json::{Map, Value};

use crate::failure::{ResolveError, RuntimeError};

/// Resource cardinality declared by a kind definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cardinality {
    /// Multiple resources per kind.
    Many,
    /// At most one resource per kind.
    Single,
}

/// Resolved kind metadata returned by `GET /apis`.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Returns [`RuntimeError::Decode`] when a field is missing or has the wrong type.
    pub fn parse(value: &Value) -> Result<Self, RuntimeError> {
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
}

/// Catalog of kinds returned by the API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    kinds: Vec<ResolvedKind>,
}

impl Catalog {
    /// Parses a `GET /apis` catalog payload.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::Decode`] or [`ResolveError::MalformedCatalog`] when the payload
    /// does not match the catalog wire shape.
    pub fn parse(value: &Value) -> Result<Self, RuntimeError> {
        let object = as_object(value, "catalog")?;
        let entries = object
            .get("kinds")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed("missing array field `kinds`"))?;
        let mut kinds = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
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
    pub fn resolve(&self, api_version: &str, kind: &str) -> Result<&ResolvedKind, RuntimeError> {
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

    /// Returns catalog entries in server order.
    #[must_use = "callers need the catalog entries"]
    pub fn kinds(&self) -> &[ResolvedKind] {
        &self.kinds
    }
}

fn parse_entry(entry: &Value, index: usize) -> Result<ResolvedKind, RuntimeError> {
    ResolvedKind::parse(entry).map_err(|error| malformed(&format!("kinds[{index}]: {error}")))
}

fn malformed(message: &str) -> RuntimeError {
    RuntimeError::from(ResolveError::MalformedCatalog(message.to_owned()))
}

fn unknown_kind(api_version: &str, kind: &str) -> RuntimeError {
    ResolveError::UnknownKind {
        api_version: api_version.to_owned(),
        kind: kind.to_owned(),
    }
    .into()
}

fn as_object<'a>(value: &'a Value, context: &str) -> Result<&'a Map<String, Value>, RuntimeError> {
    value
        .as_object()
        .ok_or_else(|| RuntimeError::decode(format!("{context} must be a JSON object")))
}

fn string_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<String, RuntimeError> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| RuntimeError::decode(format!("{context} missing string field `{field}`")))
}

fn bool_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<bool, RuntimeError> {
    object
        .get(field)
        .and_then(Value::as_bool)
        .ok_or_else(|| RuntimeError::decode(format!("{context} missing bool field `{field}`")))
}

fn string_array_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<Vec<String>, RuntimeError> {
    let array = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| RuntimeError::decode(format!("{context} missing array field `{field}`")))?;
    let mut values = Vec::with_capacity(array.len());
    for (index, value) in array.iter().enumerate() {
        let text = value.as_str().ok_or_else(|| {
            RuntimeError::decode(format!("{context} `{field}[{index}]` must be a string"))
        })?;
        values.push(text.to_owned());
    }

    Ok(values)
}

fn cardinality_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<Cardinality, RuntimeError> {
    let text = string_field(object, field, context)?;
    match text.as_str() {
        "many" => Ok(Cardinality::Many),
        "single" => Ok(Cardinality::Single),
        other => Err(RuntimeError::decode(format!(
            "{context} `{field}` must be `many` or `single`, got `{other}`"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Cardinality, Catalog, ResolvedKind};
    use crate::failure::{ResolveError, RuntimeError};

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
    fn distinguishes_unknown_version_from_unknown_kind() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let version_error = catalog.resolve("missing.test/v1", "Widget").unwrap_err();
        let kind_error = catalog.resolve("example.test/v1", "Gadget").unwrap_err();

        // ASSERT
        assert!(matches!(
            version_error,
            RuntimeError::Resolve(ResolveError::UnknownApiVersion(_))
        ));
        assert!(matches!(
            kind_error,
            RuntimeError::Resolve(ResolveError::UnknownKind { .. })
        ));
    }

    #[test]
    fn rejects_malformed_catalog_shapes() {
        // ARRANGE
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
        let missing = Catalog::parse(&missing_kinds).unwrap_err();
        let entry = Catalog::parse(&bad_entry).unwrap_err();
        let field = Catalog::parse(&bad_field).unwrap_err();

        // ASSERT
        assert!(matches!(
            missing,
            RuntimeError::Resolve(ResolveError::MalformedCatalog(_))
        ));
        assert!(matches!(
            entry,
            RuntimeError::Resolve(ResolveError::MalformedCatalog(_))
        ));
        assert!(entry.to_string().contains("kinds[0]"));
        assert!(field.to_string().contains("status"));
    }
}
