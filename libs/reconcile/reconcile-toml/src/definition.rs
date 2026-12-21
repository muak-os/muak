//! Definition document TOML codec.

use reconcile_core::definition::Definition;

use crate::convert::parse_value;
use crate::failure::FileError;

/// Parses one flattened definition from TOML.
///
/// # Errors
///
/// Returns [`FileError`] for malformed TOML, unsupported TOML values, or
/// definition validation failures.
pub fn parse_definition_file(source: &str) -> Result<Definition, FileError> {
    let value =
        parse_value(source).map_err(|error| FileError::from_codec("definition.toml", error))?;

    Definition::parse(&value).map_err(|error| {
        FileError::new(
            format!("definition.toml ({})", error.context),
            error.field,
            error.message,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::parse_definition_file;

    const LINK_DEFINITION: &str = r#"
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"
short_names = ["ln"]
status = true
conditions = true
cardinality = "many"

[name_schema]
type = "string"
minLength = 1
maxLength = 15
forbiddenCharacters = "/:"
forbidWhitespace = true
not = { enum = [".", ".."] }

[spec_schema]
type = "object"
additionalProperties = false
required = ["type"]

[spec_schema.properties.type]
type = "string"
enum = ["dummy"]

[spec_schema.properties.up]
type = "boolean"
default = false

[spec_schema.properties.mtu]
type = "integer"
minimum = 576
maximum = 65535

[status_schema]
type = "object"
additionalProperties = false

[status_schema.properties.ready]
type = "boolean"

[status_schema.properties.exists]
type = "boolean"

[status_schema.properties.admin]
type = "boolean"

[status_schema.properties.mtu]
type = "integer"

[[print_columns]]
name = "Ready"
path = "status.ready"

[[print_columns]]
name = "Admin"
path = "status.admin"
"#;

    #[test]
    fn parses_link_definition_example() {
        // ARRANGE
        let source = LINK_DEFINITION;

        // ACT
        let definition = parse_definition_file(source).unwrap();

        // ASSERT
        assert_eq!(definition.api_version, "network.reconcile.dev/v1alpha1");
        assert_eq!(definition.kind, "Link");
        assert_eq!(definition.plural, "links");
        assert_eq!(definition.singular, "link");
        assert_eq!(definition.short_names, vec![String::from("ln")]);
        assert!(definition.status);
        assert!(definition.conditions);
        assert!(definition.status_schema.is_some());
        assert_eq!(definition.print_columns.len(), 2);
        assert_eq!(definition.print_columns[0].name, "Ready");
        let defaulted = definition
            .validate_spec(&serde_json::json!({"type": "dummy"}))
            .unwrap();
        assert_eq!(
            defaulted.get("up").and_then(serde_json::Value::as_bool),
            Some(false)
        );
    }

    #[test]
    fn rejects_missing_api_version_through_core_errors() {
        // ARRANGE
        let source = "kind = \"Link\"\n";

        // ACT
        let error = parse_definition_file(source).unwrap_err();

        // ASSERT
        assert_eq!(error.field, "api_version");
        assert_eq!(error.message, "missing field");
        assert!(error.context.contains("definition.toml"));
        assert!(error.context.contains("definition"));
    }

    #[test]
    fn rejects_old_definition_envelope() {
        // ARRANGE
        let source = r#"
api_version = "reconcile.dev/v1"

[[definition]]
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"

[definition.spec_schema]
type = "object"
"#;

        // ACT
        let error = parse_definition_file(source).unwrap_err();

        // ASSERT
        assert_eq!(error.field, "definition");
        assert_eq!(error.message, "unknown field");
        assert!(error.context.contains("definition.toml"));
    }

    #[test]
    fn rejects_multiple_definitions_and_unknown_top_level_fields() {
        // ARRANGE
        let multiple = r#"
api_version = "network.reconcile.dev/v1alpha1"
definitions = [
    { kind = "Link", plural = "links", singular = "link", spec_schema = { type = "object" } },
    { kind = "Other", plural = "others", singular = "other", spec_schema = { type = "object" } },
]
"#;
        let unknown = r#"
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"
spec_schema = { type = "object" }
extra = true
"#;

        // ACT
        let multiple_error = parse_definition_file(multiple).unwrap_err();
        let unknown_error = parse_definition_file(unknown).unwrap_err();

        // ASSERT
        assert_eq!(multiple_error.field, "definitions");
        assert_eq!(multiple_error.message, "unknown field");
        assert_eq!(unknown_error.field, "extra");
        assert_eq!(unknown_error.message, "unknown field");
    }

    #[test]
    fn rejects_wrong_schema_kind_and_invalid_defaults() {
        // ARRANGE
        let wrong_schema = r#"
api_version = "example.reconcile.dev/v1"
kind = "Thing"
plural = "things"
singular = "thing"

[spec_schema]
type = "string"
"#;
        let invalid_default = r#"
api_version = "example.reconcile.dev/v1"
kind = "Thing"
plural = "things"
singular = "thing"

[spec_schema]
type = "object"

[spec_schema.properties.enabled]
type = "boolean"
default = "yes"
"#;

        // ACT
        let schema_error = parse_definition_file(wrong_schema).unwrap_err();
        let default_error = parse_definition_file(invalid_default).unwrap_err();

        // ASSERT
        assert_eq!(schema_error.field, "spec_schema");
        assert!(schema_error.message.contains("object schema"));
        assert!(schema_error.context.contains("definition (Thing)"));
        assert_eq!(
            default_error.field,
            "spec_schema.properties.enabled.default"
        );
        assert!(default_error.message.contains("invalid default"));
        assert!(default_error.context.contains("definition (Thing)"));
    }

    #[test]
    fn rejects_malformed_toml_with_parse_context() {
        // ARRANGE
        let source = "api_version = \n";

        // ACT
        let error = parse_definition_file(source).unwrap_err();
        let rendered = format!("{error}");

        // ASSERT
        assert_eq!(error.context, "definition.toml");
        assert_eq!(error.field, "");
        assert!(rendered.contains("TOML parse error"));
        assert!(rendered.contains("line 1"));
    }
}
