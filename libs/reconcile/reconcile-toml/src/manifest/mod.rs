//! Extension metadata document parsing and kind binding validation.

mod kind;
mod parse;

use reconcile_core::definition::Definition;

use crate::convert::parse_value;
use crate::failure::FileError;

/// Metadata declared by an extension `extension.toml` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionMetadata {
    /// Metadata envelope API version.
    pub api_version: String,
    /// Extension package name.
    pub name: String,
    /// Controller role declaration.
    pub controller: Role,
    /// Executor role declaration.
    pub executor: Role,
}

/// Controller or executor role declared in extension metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// Role process name.
    pub name: String,
    /// Absolute role binary path.
    pub binary: String,
    /// Service unit name for the role.
    pub service: String,
    /// Kind specs formatted as `"{api_version}/{kind}"`.
    pub kinds: Vec<String>,
}

impl ExtensionMetadata {
    /// Validates that definitions and role kind bindings match within this extension.
    ///
    /// # Errors
    ///
    /// Returns [`FileError`] when a role kind list contains malformed or duplicate
    /// specs, a definition is missing from a role, or a role claims a kind not
    /// defined by this extension.
    pub fn validate_bindings(&self, definitions: &[Definition]) -> Result<(), FileError> {
        kind::validate_bindings(self, definitions)
    }
}

/// Parses an extension metadata file from TOML.
///
/// # Errors
///
/// Returns [`FileError`] for malformed TOML, unknown fields, invalid types,
/// duplicate kind entries, or malformed kind specs.
pub fn parse_extension_file(source: &str) -> Result<ExtensionMetadata, FileError> {
    let value =
        parse_value(source).map_err(|error| FileError::from_codec("extension.toml", error))?;

    parse::metadata(&value)
}

/// Splits a kind spec formatted as `"{api_version}/{kind}"` at the final `/`.
///
/// # Errors
///
/// Returns [`FileError`] when either part is empty or contains whitespace.
pub fn parse_kind_spec(spec: &str) -> Result<(&str, &str), FileError> {
    kind::parse_spec(spec).map_err(|message| FileError::new("kind spec", "", message))
}

/// Parses and validates a kind list, rejecting malformed and duplicate entries.
///
/// # Errors
///
/// Returns [`FileError`] for a malformed kind spec or duplicate kind entry.
pub fn parse_kinds(kinds: &[String]) -> Result<Vec<(&str, &str)>, FileError> {
    kind::parse_list(kinds, "kinds", "kinds")
}

#[cfg(test)]
mod tests {
    use super::{parse_extension_file, parse_kind_spec, parse_kinds};
    use crate::definition::parse_definition_file;

    const EXTENSION: &str = r#"
api_version = "muak.dev/v1"
name = "network"

[controller]
name = "networkd-controller"
binary = "/sbin/networkd-controller"
service = "networkd-controller.service"
kinds = ["network.muak.dev/v1alpha1/Link"]

[executor]
name = "networkd-executor"
binary = "/sbin/networkd-executor"
service = "networkd-executor.service"
kinds = ["network.muak.dev/v1alpha1/Link"]
"#;

    const LINK_DEFINITION: &str = r#"
api_version = "muak.dev/v1"

[[definition]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"

[definition.spec_schema]
type = "object"
"#;

    #[test]
    fn parses_valid_extension_metadata() {
        // ARRANGE
        let source = EXTENSION;

        // ACT
        let metadata = parse_extension_file(source).unwrap();

        // ASSERT
        assert_eq!(metadata.api_version, "muak.dev/v1");
        assert_eq!(metadata.name, "network");
        assert_eq!(metadata.controller.name, "networkd-controller");
        assert_eq!(metadata.controller.binary, "/sbin/networkd-controller");
        assert_eq!(metadata.controller.service, "networkd-controller.service");
        assert_eq!(
            metadata.controller.kinds,
            vec!["network.muak.dev/v1alpha1/Link"]
        );
        assert_eq!(metadata.executor.name, "networkd-executor");
        assert_eq!(
            metadata.executor.kinds,
            vec!["network.muak.dev/v1alpha1/Link"]
        );
    }

    #[test]
    fn rejects_missing_unknown_and_wrong_typed_fields() {
        // ARRANGE
        let missing_name = "api_version = \"muak.dev/v1\"\n[controller]\nname = \"c\"\nbinary = \"/c\"\nservice = \"c.service\"\nkinds = []\n[executor]\nname = \"e\"\nbinary = \"/e\"\nservice = \"e.service\"\nkinds = []\n";
        let unknown = "api_version = \"muak.dev/v1\"\nname = \"network\"\nextra = true\n";
        let bad_version = "api_version = \"muak.dev/v2\"\nname = \"network\"\n";
        let empty_name = "api_version = \"muak.dev/v1\"\nname = \"\"\n";
        let bad_role = "api_version = \"muak.dev/v1\"\nname = \"network\"\ncontroller = \"bad\"\n";
        let bad_kinds = r#"
api_version = "muak.dev/v1"
name = "network"

[controller]
name = "c"
binary = "/c"
service = "c.service"
kinds = "not-array"

[executor]
name = "e"
binary = "/e"
service = "e.service"
extra = "no"
kinds = []
"#;

        // ACT
        let missing = parse_extension_file(missing_name).unwrap_err();
        let unknown_field = parse_extension_file(unknown).unwrap_err();
        let version = parse_extension_file(bad_version).unwrap_err();
        let empty = parse_extension_file(empty_name).unwrap_err();
        let role = parse_extension_file(bad_role).unwrap_err();
        let kinds = parse_extension_file(bad_kinds).unwrap_err();

        // ASSERT
        assert_eq!(missing.field, "name");
        assert_eq!(missing.message, "missing field");
        assert_eq!(unknown_field.field, "extra");
        assert_eq!(unknown_field.message, "unknown field");
        assert_eq!(version.field, "api_version");
        assert!(version.message.contains("muak.dev/v1"));
        assert_eq!(empty.field, "name");
        assert!(empty.message.contains("non-empty"));
        assert_eq!(role.field, "controller");
        assert_eq!(role.message, "expected a table");
        assert_eq!(kinds.field, "controller.kinds");
        assert_eq!(kinds.message, "expected an array of strings");
    }

    #[test]
    fn rejects_unknown_role_fields_and_empty_strings() {
        // ARRANGE
        let unknown_role_field = EXTENSION.replace(
            "service = \"networkd-controller.service\"",
            "service = \"networkd-controller.service\"\nweight = 1",
        );
        let empty_binary: String =
            EXTENSION.replace("binary = \"/sbin/networkd-executor\"", "binary = \"\"");
        let missing_service = EXTENSION.replace("service = \"networkd-controller.service\"\n", "");

        // ACT
        let unknown = parse_extension_file(&unknown_role_field).unwrap_err();
        let binary = parse_extension_file(&empty_binary).unwrap_err();
        let service = parse_extension_file(&missing_service).unwrap_err();

        // ASSERT
        assert_eq!(unknown.field, "controller.weight");
        assert_eq!(unknown.message, "unknown field");
        assert_eq!(binary.field, "executor.binary");
        assert!(binary.message.contains("non-empty"));
        assert_eq!(service.field, "controller.service");
        assert_eq!(service.message, "missing field");
    }

    #[test]
    fn rejects_duplicate_and_malformed_kind_specs() {
        // ARRANGE
        let duplicate = EXTENSION.replace(
            "kinds = [\"network.muak.dev/v1alpha1/Link\"]",
            "kinds = [\"network.muak.dev/v1alpha1/Link\", \"network.muak.dev/v1alpha1/Link\"]",
        );
        let malformed = EXTENSION.replace(
            "kinds = [\"network.muak.dev/v1alpha1/Link\"]",
            "kinds = [\"missing-slash\"]",
        );
        let empty_part = EXTENSION.replace(
            "kinds = [\"network.muak.dev/v1alpha1/Link\"]",
            "kinds = [\"network.muak.dev/v1alpha1/\"]",
        );

        // ACT
        let duplicate_error = parse_extension_file(&duplicate).unwrap_err();
        let malformed_error = parse_extension_file(&malformed).unwrap_err();
        let empty_error = parse_extension_file(&empty_part).unwrap_err();
        let parsed = parse_kind_spec("network.muak.dev/v1alpha1/Link").unwrap();

        // ASSERT
        assert_eq!(duplicate_error.field, "controller.kinds[1]");
        assert!(duplicate_error.message.contains("duplicate"));
        assert_eq!(malformed_error.field, "controller.kinds[0]");
        assert!(malformed_error.message.contains('/'));
        assert_eq!(empty_error.field, "controller.kinds[0]");
        assert_eq!(parsed, ("network.muak.dev/v1alpha1", "Link"));
        assert_eq!(
            parse_kind_spec("group/v1/Kind").unwrap(),
            ("group/v1", "Kind")
        );
        assert!(
            parse_kind_spec("/Link")
                .unwrap_err()
                .message
                .contains("non-empty")
        );
        assert!(
            parse_kind_spec("a b/c")
                .unwrap_err()
                .message
                .contains("non-empty")
        );
    }

    #[test]
    fn parses_kind_lists_and_rejects_duplicates() {
        // ARRANGE
        let valid = vec![String::from("network.muak.dev/v1alpha1/Link")];
        let duplicate = vec![
            String::from("network.muak.dev/v1alpha1/Link"),
            String::from("network.muak.dev/v1alpha1/Link"),
        ];

        // ACT
        let parsed = parse_kinds(&valid).unwrap();
        let error = parse_kinds(&duplicate).unwrap_err();

        // ASSERT
        assert_eq!(parsed, vec![("network.muak.dev/v1alpha1", "Link")]);
        assert_eq!(error.context, "kinds");
        assert_eq!(error.field, "kinds[1]");
        assert!(error.message.contains("duplicate"));
    }

    #[test]
    fn validate_bindings_checks_both_roles_and_definition_coverage() {
        // ARRANGE
        let definitions = parse_definition_file(LINK_DEFINITION).unwrap();
        let metadata = parse_extension_file(EXTENSION).unwrap();
        let mut missing_executor = metadata.clone();
        missing_executor.executor.kinds = Vec::new();
        let mut foreign = metadata.clone();
        foreign.controller.kinds = vec![String::from("other.muak.dev/v1/Widget")];

        // ACT
        let valid = metadata.validate_bindings(&definitions);
        let missing = missing_executor
            .validate_bindings(&definitions)
            .unwrap_err();
        let foreign_error = foreign.validate_bindings(&definitions).unwrap_err();

        // ASSERT
        valid.unwrap();
        assert_eq!(missing.field, "executor.kinds");
        assert!(missing.message.contains("network.muak.dev/v1alpha1/Link"));
        assert_eq!(foreign_error.field, "controller.kinds[0]");
        assert!(foreign_error.message.contains("not defined"));
    }

    #[test]
    fn rejects_malformed_toml_with_parse_context() {
        // ARRANGE
        let source = "api_version = \n";

        // ACT
        let error = parse_extension_file(source).unwrap_err();
        let rendered = format!("{error}");

        // ASSERT
        assert_eq!(error.context, "extension.toml");
        assert_eq!(error.field, "");
        assert!(rendered.contains("TOML parse error"));
        assert!(rendered.contains("line 1"));
    }
}
