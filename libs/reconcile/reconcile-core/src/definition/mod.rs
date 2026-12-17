//! Runtime resource definitions parsed from codec-neutral documents.

mod columns;
mod fields;
mod identity;
mod parse;
mod validate;

use alloc::string::String;
use alloc::vec::Vec;

use crate::columns::PrintColumn;
use crate::failure::{DefinitionError, ValidationErrors};
use crate::meta::Cardinality;
use crate::schema::Schema;
use crate::value::Value;

/// Runtime definition of a resource kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    /// Resource API version.
    pub api_version: String,
    /// Kind name.
    pub kind: String,
    /// Plural collection alias.
    pub plural: String,
    /// Singular collection alias.
    pub singular: String,
    /// Additional collection aliases.
    pub short_names: Vec<String>,
    /// Whether the kind exposes a status subresource.
    pub status: bool,
    /// Whether the status subresource carries standard unique-type conditions.
    pub conditions: bool,
    /// Resource file cardinality.
    pub cardinality: Cardinality,
    /// Schema validating resource names.
    pub name_schema: Schema,
    /// Schema validating and defaulting specs.
    pub spec_schema: Schema,
    /// Schema validating and defaulting status documents.
    pub status_schema: Option<Schema>,
    /// Declarative printer columns in definition order.
    pub print_columns: Vec<PrintColumn>,
}

impl Definition {
    /// Parses every definition entry from a definition document value.
    ///
    /// # Errors
    ///
    /// Returns [`DefinitionError`] with document or entry context on malformed documents.
    pub fn parse_document(value: &Value) -> Result<Vec<Self>, DefinitionError> {
        parse::parse_document(value)
    }

    /// Validates a candidate resource name against base rules and the name schema.
    ///
    /// # Errors
    ///
    /// Returns every name validation failure rooted at field `name`.
    pub fn validate_name(&self, name: &str) -> Result<(), ValidationErrors> {
        validate::validate_name(self, name)
    }

    /// Applies spec defaults, validates and returns the normalized spec.
    ///
    /// # Errors
    ///
    /// Returns every spec validation failure rooted at field `spec`.
    pub fn validate_spec(&self, spec: &Value) -> Result<Value, ValidationErrors> {
        validate::validate_spec(self, spec)
    }

    /// Applies status defaults and validates status, including condition type uniqueness.
    ///
    /// # Errors
    ///
    /// Returns every status validation failure rooted at field `status`.
    pub fn validate_status(&self, status: &Value) -> Result<Value, ValidationErrors> {
        validate::validate_status(self, status)
    }

    /// Returns whether this kind has status and condition uniqueness enabled.
    #[must_use = "callers need the conditions answer"]
    pub const fn is_conditioned(&self) -> bool {
        self.status && self.conditions
    }

    /// Returns whether this kind exposes a status subresource.
    #[must_use = "callers need the status answer"]
    pub const fn has_status(&self) -> bool {
        self.status
    }

    /// Returns the file cardinality.
    #[must_use = "callers need the cardinality"]
    pub const fn cardinality(&self) -> Cardinality {
        self.cardinality
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::Definition;
    use crate::meta::Cardinality;
    use crate::value::{Object, Value};

    fn object(entries: &[(&str, Value)]) -> Value {
        let mut map = Object::new();
        for entry in entries {
            map.insert(String::from(entry.0), entry.1.clone());
        }

        Value::object(map)
    }

    fn string(value: &str) -> Value {
        Value::string(value)
    }

    fn strings(values: &[&str]) -> Value {
        Value::Array(values.iter().map(|value| string(value)).collect())
    }

    fn name_schema_value() -> Value {
        object(&[
            ("type", string("string")),
            ("minLength", Value::unsigned(1)),
            ("maxLength", Value::unsigned(15)),
            ("forbiddenCharacters", string("/:")),
            ("forbidWhitespace", Value::boolean(true)),
            ("not", object(&[("enum", strings(&[".", ".."]))])),
        ])
    }

    fn spec_schema_value() -> Value {
        object(&[
            ("type", string("object")),
            ("additionalProperties", Value::boolean(false)),
            ("required", strings(&["type"])),
            (
                "properties",
                object(&[
                    (
                        "type",
                        object(&[("type", string("string")), ("enum", strings(&["dummy"]))]),
                    ),
                    (
                        "up",
                        object(&[
                            ("type", string("boolean")),
                            ("default", Value::boolean(false)),
                        ]),
                    ),
                    (
                        "mtu",
                        object(&[
                            ("type", string("integer")),
                            ("minimum", Value::signed(576)),
                            ("maximum", Value::signed(0xFFFF)),
                        ]),
                    ),
                ]),
            ),
        ])
    }

    fn status_schema_value() -> Value {
        object(&[
            ("type", string("object")),
            ("additionalProperties", Value::boolean(false)),
            (
                "properties",
                object(&[
                    ("ready", object(&[("type", string("boolean"))])),
                    ("exists", object(&[("type", string("boolean"))])),
                    ("admin", object(&[("type", string("boolean"))])),
                    ("mtu", object(&[("type", string("integer"))])),
                ]),
            ),
        ])
    }

    fn columns_value() -> Value {
        Value::Array(vec![
            object(&[("name", string("Ready")), ("path", string("status.ready"))]),
            object(&[("name", string("Admin")), ("path", string("status.admin"))]),
        ])
    }

    fn link_entry() -> Value {
        object(&[
            ("api_version", string("network.muak.dev/v1alpha1")),
            ("kind", string("Link")),
            ("plural", string("links")),
            ("singular", string("link")),
            ("short_names", strings(&["ln"])),
            ("status", Value::boolean(true)),
            ("conditions", Value::boolean(true)),
            ("cardinality", string("many")),
            ("name_schema", name_schema_value()),
            ("spec_schema", spec_schema_value()),
            ("status_schema", status_schema_value()),
            ("print_columns", columns_value()),
        ])
    }

    fn link_document() -> Value {
        object(&[
            ("api_version", string("muak.dev/v1")),
            ("definition", Value::Array(vec![link_entry()])),
        ])
    }

    fn link() -> Definition {
        let mut definitions = Definition::parse_document(&link_document()).unwrap();

        definitions.remove(0)
    }

    fn minimal_entry() -> Value {
        object(&[
            ("api_version", string("example.muak.dev/v1")),
            ("kind", string("Thing")),
            ("plural", string("things")),
            ("singular", string("thing")),
            ("spec_schema", object(&[("type", string("object"))])),
        ])
    }

    fn minimal_document(entry: Value) -> Value {
        object(&[
            ("api_version", string("muak.dev/v1")),
            ("definition", Value::Array(vec![entry])),
        ])
    }

    fn status_fields(errors: &crate::failure::ValidationErrors) -> Vec<(String, String)> {
        errors
            .iter()
            .map(|error| {
                (
                    String::from(error.field.as_str()),
                    String::from(error.reason.as_str()),
                )
            })
            .collect()
    }

    fn name_error(result: Result<(), crate::failure::ValidationErrors>) -> (String, String) {
        let errors = status_fields(&result.unwrap_err());
        assert_eq!(errors.len(), 1);

        errors.into_iter().next().unwrap()
    }

    #[test]
    fn parses_link_document_fields_and_defaults() {
        // ARRANGE
        let document = link_document();

        // ACT
        let definition = link();
        let parsed_again = Definition::parse_document(&document).unwrap();

        // ASSERT
        assert_eq!(definition.api_version, "network.muak.dev/v1alpha1");
        assert_eq!(definition.kind, "Link");
        assert_eq!(definition.plural, "links");
        assert_eq!(definition.singular, "link");
        assert_eq!(definition.short_names, vec![String::from("ln")]);
        assert_eq!(definition.cardinality, Cardinality::Many);
        assert_eq!(definition.cardinality(), Cardinality::Many);
        assert!(definition.has_status());
        assert!(definition.is_conditioned());
        assert!(definition.status_schema.is_some());
        assert_eq!(definition.print_columns[0].name, "Ready");
        assert_eq!(definition.print_columns[1].name, "Admin");
        assert_eq!(parsed_again.len(), 1);
    }

    #[test]
    fn link_name_schema_rules_apply() {
        // ARRANGE
        let definition = link();
        let exact = "é".repeat(7);
        let too_long = "a".repeat(16);

        // ACT
        let valid_ascii = definition.validate_name("link0");
        let valid_unicode = definition.validate_name(&exact);
        let empty = name_error(definition.validate_name(""));
        let long = name_error(definition.validate_name(&too_long));
        let slash = name_error(definition.validate_name("a/b"));
        let colon = name_error(definition.validate_name("a:b"));
        let whitespace = name_error(definition.validate_name("a b"));
        let dot = name_error(definition.validate_name("."));
        let dotdot = name_error(definition.validate_name(".."));

        // ASSERT
        valid_ascii.unwrap();
        valid_unicode.unwrap();
        assert_eq!(empty, (String::from("name"), String::from("too short")));
        assert_eq!(long, (String::from("name"), String::from("too long")));
        assert_eq!(
            slash,
            (String::from("name"), String::from("forbidden character"))
        );
        assert_eq!(colon, slash);
        assert_eq!(
            whitespace,
            (String::from("name"), String::from("whitespace forbidden"))
        );
        assert_eq!(dot, (String::from("name"), String::from("not satisfied")));
        assert_eq!(dotdot, dot);
    }

    #[test]
    fn validates_spec_defaults_and_relative_paths() {
        // ARRANGE
        let definition = link();

        // ACT
        let defaulted = definition
            .validate_spec(&object(&[("type", string("dummy"))]))
            .unwrap();
        let explicit = definition
            .validate_spec(&object(&[
                ("type", string("dummy")),
                ("up", Value::boolean(true)),
                ("mtu", Value::signed(1500)),
            ]))
            .unwrap();
        let missing_type = status_fields(&definition.validate_spec(&object(&[])).unwrap_err());
        let unknown = status_fields(
            &definition
                .validate_spec(&object(&[
                    ("type", string("dummy")),
                    ("bogus", Value::Null),
                ]))
                .unwrap_err(),
        );
        let small_mtu = status_fields(
            &definition
                .validate_spec(&object(&[
                    ("type", string("dummy")),
                    ("mtu", Value::signed(100)),
                ]))
                .unwrap_err(),
        );
        let root = status_fields(&definition.validate_spec(&Value::signed(1)).unwrap_err());

        // ASSERT
        assert_eq!(defaulted.get("up"), Some(&Value::boolean(false)));
        assert_eq!(defaulted.get("mtu"), None);
        assert_eq!(explicit.get("up"), Some(&Value::boolean(true)));
        assert_eq!(explicit.get("mtu"), Some(&Value::signed(1500)));
        assert_eq!(
            missing_type,
            vec![(String::from("type"), String::from("missing field"))]
        );
        assert_eq!(
            unknown,
            vec![(String::from("bogus"), String::from("unknown field"))]
        );
        assert_eq!(
            small_mtu,
            vec![(String::from("mtu"), String::from("out of range"))]
        );
        assert_eq!(
            root,
            vec![(String::from("spec"), String::from("expected an object"))]
        );
    }

    fn ready_condition(status: &str) -> Value {
        object(&[
            ("type", string("Ready")),
            ("status", string(status)),
            ("reason", string("Ready")),
            ("message", string("link matches spec")),
            ("observed_generation", Value::signed(1)),
            ("last_transition_time", Value::signed(100)),
        ])
    }

    #[test]
    fn validates_status_conditions_and_uniqueness() {
        // ARRANGE
        let definition = link();
        let valid_with_conditions = object(&[
            ("ready", Value::boolean(true)),
            ("conditions", Value::Array(vec![ready_condition("True")])),
        ]);
        let invalid_condition = object(&[
            ("type", string("Ready")),
            ("status", string("Maybe")),
            ("reason", string("R")),
            ("message", string("M")),
            ("observed_generation", Value::signed(-1)),
        ]);
        let duplicate = object(&[(
            "conditions",
            Value::Array(vec![ready_condition("True"), ready_condition("False")]),
        )]);
        let unknown_condition_field = object(&[(
            "conditions",
            Value::Array(vec![object(&[
                ("type", string("Ready")),
                ("status", string("True")),
                ("reason", string("R")),
                ("message", string("M")),
                ("observed_generation", Value::signed(1)),
                ("last_transition_time", Value::signed(1)),
                ("extra", Value::Null),
            ])]),
        )]);

        // ACT
        let empty_valid = definition.validate_status(&object(&[])).unwrap();
        let valid = definition.validate_status(&valid_with_conditions).unwrap();
        let invalid_condition_status =
            object(&[("conditions", Value::Array(vec![invalid_condition]))]);
        let invalid = status_fields(
            &definition
                .validate_status(&invalid_condition_status)
                .unwrap_err(),
        );
        let duplicates = status_fields(&definition.validate_status(&duplicate).unwrap_err());
        let unknown = status_fields(
            &definition
                .validate_status(&unknown_condition_field)
                .unwrap_err(),
        );
        let root = status_fields(&definition.validate_status(&Value::Null).unwrap_err());

        // ASSERT
        assert_eq!(empty_valid, object(&[]));
        assert_eq!(valid.get("ready"), Some(&Value::boolean(true)));
        assert_eq!(
            invalid,
            vec![
                (
                    String::from("conditions[0].last_transition_time"),
                    String::from("missing field")
                ),
                (
                    String::from("conditions[0].observed_generation"),
                    String::from("out of range")
                ),
                (
                    String::from("conditions[0].status"),
                    String::from("unsupported value")
                ),
            ]
        );
        assert_eq!(
            duplicates,
            vec![(
                String::from("conditions"),
                String::from("duplicate condition type")
            )]
        );
        assert_eq!(
            unknown,
            vec![(
                String::from("conditions[0].extra"),
                String::from("unknown field")
            )]
        );
        assert_eq!(
            root,
            vec![(String::from("status"), String::from("expected an object"))]
        );
    }

    #[test]
    fn minimal_definition_defaults_and_no_status_subresource() {
        // ARRANGE
        let document = minimal_document(minimal_entry());

        // ACT
        let definition = Definition::parse_document(&document).unwrap().remove(0);
        let status = definition.validate_status(&object(&[])).unwrap_err();
        let empty_name = name_error(definition.validate_name(""));

        // ASSERT
        assert_eq!(definition.cardinality, Cardinality::Many);
        assert_eq!(definition.short_names.len(), 0);
        assert!(!definition.status);
        assert!(!definition.conditions);
        assert!(!definition.is_conditioned());
        assert!(!definition.has_status());
        assert_eq!(definition.print_columns.len(), 0);
        assert!(definition.status_schema.is_none());
        assert_eq!(
            status_fields(&status),
            vec![(
                String::from("status"),
                String::from("no status subresource")
            )]
        );
        assert_eq!(
            empty_name,
            (String::from("name"), String::from("too short"))
        );
    }

    #[test]
    fn status_without_conditions_skips_condition_injection() {
        // ARRANGE
        let mut entry = minimal_entry().as_object().unwrap().clone();
        entry.insert(String::from("status"), Value::boolean(true));
        entry.insert(
            String::from("status_schema"),
            object(&[
                ("type", string("object")),
                ("additionalProperties", Value::boolean(false)),
                (
                    "properties",
                    object(&[("ready", object(&[("type", string("boolean"))]))]),
                ),
            ]),
        );
        let definition = Definition::parse_document(&minimal_document(Value::object(entry)))
            .unwrap()
            .remove(0);

        // ACT
        let accepted = definition
            .validate_status(&object(&[("ready", Value::boolean(true))]))
            .unwrap();
        let rejected = status_fields(
            &definition
                .validate_status(&object(&[("conditions", Value::Array(Vec::new()))]))
                .unwrap_err(),
        );

        // ASSERT
        assert!(definition.has_status());
        assert!(!definition.is_conditioned());
        assert_eq!(accepted.get("ready"), Some(&Value::boolean(true)));
        assert_eq!(
            rejected,
            vec![(String::from("conditions"), String::from("unknown field"))]
        );
    }

    #[test]
    fn base_name_limit_applies_when_schema_is_looser() {
        // ARRANGE
        let mut entry = minimal_entry().as_object().unwrap().clone();
        entry.insert(
            String::from("name_schema"),
            object(&[
                ("type", string("string")),
                ("minLength", Value::unsigned(0)),
                ("maxLength", Value::unsigned(100)),
            ]),
        );
        let definition = Definition::parse_document(&minimal_document(Value::object(entry)))
            .unwrap()
            .remove(0);
        let too_long = "a".repeat(64);

        // ACT
        let long = name_error(definition.validate_name(&too_long));
        let empty = name_error(definition.validate_name(""));
        let ok = definition.validate_name(&"a".repeat(63));

        // ASSERT
        assert_eq!(long, (String::from("name"), String::from("too long")));
        assert_eq!(empty, (String::from("name"), String::from("too short")));
        ok.unwrap();
    }

    #[test]
    fn rejects_document_envelope_errors() {
        // ARRANGE
        let wrong_version = object(&[
            ("api_version", string("muak.dev/v2")),
            ("definition", Value::Array(vec![])),
        ]);
        let unknown_key = object(&[
            ("api_version", string("muak.dev/v1")),
            ("definition", Value::Array(vec![])),
            ("extra", Value::Null),
        ]);
        let missing_list = object(&[("api_version", string("muak.dev/v1"))]);
        let wrong_list = object(&[
            ("api_version", string("muak.dev/v1")),
            ("definition", Value::Null),
        ]);

        // ACT
        let not_object = Definition::parse_document(&Value::Null).unwrap_err();
        let version = Definition::parse_document(&wrong_version).unwrap_err();
        let unknown = Definition::parse_document(&unknown_key).unwrap_err();
        let missing = Definition::parse_document(&missing_list).unwrap_err();
        let list = Definition::parse_document(&wrong_list).unwrap_err();

        // ASSERT
        assert_eq!(not_object.context, "document");
        assert_eq!(version.field, "api_version");
        assert_eq!(unknown.field, "extra");
        assert_eq!(missing.field, "definition");
        assert_eq!(list.field, "definition");
    }

    fn entry_error(entry: Value) -> crate::failure::DefinitionError {
        Definition::parse_document(&minimal_document(entry)).unwrap_err()
    }

    #[test]
    fn rejects_entry_identity_and_alias_errors() {
        // ARRANGE
        let unknown_key = object(&[
            ("api_version", string("example.muak.dev/v1")),
            ("kind", string("Thing")),
            ("plural", string("things")),
            ("singular", string("thing")),
            ("spec_schema", object(&[("type", string("object"))])),
            ("extra", Value::Null),
        ]);
        let bad_version = object(&[
            ("api_version", string("example.muak.dev")),
            ("kind", string("Thing")),
            ("plural", string("things")),
            ("singular", string("thing")),
            ("spec_schema", object(&[("type", string("object"))])),
        ]);
        let bad_kind = object(&[
            ("api_version", string("example.muak.dev/v1")),
            ("kind", string("Bad Kind")),
            ("plural", string("things")),
            ("singular", string("thing")),
            ("spec_schema", object(&[("type", string("object"))])),
        ]);
        let duplicate_alias = object(&[
            ("api_version", string("example.muak.dev/v1")),
            ("kind", string("Thing")),
            ("plural", string("things")),
            ("singular", string("things")),
            ("spec_schema", object(&[("type", string("object"))])),
        ]);
        let duplicate_short = object(&[
            ("api_version", string("example.muak.dev/v1")),
            ("kind", string("Thing")),
            ("plural", string("things")),
            ("singular", string("thing")),
            ("short_names", strings(&["t", "t"])),
            ("spec_schema", object(&[("type", string("object"))])),
        ]);
        let overlapping_short = object(&[
            ("api_version", string("example.muak.dev/v1")),
            ("kind", string("Thing")),
            ("plural", string("things")),
            ("singular", string("thing")),
            ("short_names", strings(&["things"])),
            ("spec_schema", object(&[("type", string("object"))])),
        ]);

        // ACT
        let unknown = entry_error(unknown_key);
        let version = entry_error(bad_version);
        let kind = entry_error(bad_kind);
        let singular = entry_error(duplicate_alias);
        let short = entry_error(duplicate_short);
        let overlap = entry_error(overlapping_short);

        // ASSERT
        assert!(unknown.context.contains("definition[0]"));
        assert_eq!(unknown.field, "extra");
        assert_eq!(unknown.message, "unknown field");
        assert!(version.context.contains("definition[0]"));
        assert_eq!(version.field, "api_version");
        assert!(kind.context.contains("definition[0]"));
        assert_eq!(kind.field, "kind");
        assert_eq!(singular.field, "singular");
        assert_eq!(short.field, "short_names[1]");
        assert_eq!(overlap.field, "short_names[0]");
    }

    #[test]
    fn rejects_status_conditions_and_cardinality_errors() {
        // ARRANGE
        let mut conditions_without_status = minimal_entry();
        conditions_without_status
            .as_object_mut()
            .unwrap()
            .insert(String::from("conditions"), Value::boolean(true));
        let mut status_without_schema = minimal_entry();
        status_without_schema
            .as_object_mut()
            .unwrap()
            .insert(String::from("status"), Value::boolean(true));
        let mut schema_without_status = minimal_entry();
        schema_without_status.as_object_mut().unwrap().insert(
            String::from("status_schema"),
            object(&[("type", string("object"))]),
        );
        let mut bad_cardinality = minimal_entry();
        bad_cardinality
            .as_object_mut()
            .unwrap()
            .insert(String::from("cardinality"), string("some"));
        let mut bad_spec_kind = minimal_entry();
        bad_spec_kind.as_object_mut().unwrap().insert(
            String::from("spec_schema"),
            object(&[("type", string("string"))]),
        );
        let mut bad_name_kind = minimal_entry();
        bad_name_kind.as_object_mut().unwrap().insert(
            String::from("name_schema"),
            object(&[("type", string("integer"))]),
        );

        // ACT
        let conditions = entry_error(conditions_without_status);
        let status_missing = entry_error(status_without_schema);
        let status_forbidden = entry_error(schema_without_status);
        let cardinality = entry_error(bad_cardinality);
        let spec_kind = entry_error(bad_spec_kind);
        let name_kind = entry_error(bad_name_kind);

        // ASSERT
        assert_eq!(conditions.field, "conditions");
        assert_eq!(conditions.message, "requires `status = true`");
        assert_eq!(status_missing.field, "status_schema");
        assert_eq!(status_missing.message, "missing field");
        assert_eq!(status_forbidden.field, "status_schema");
        assert_eq!(cardinality.field, "cardinality");
        assert_eq!(spec_kind.field, "spec_schema");
        assert_eq!(spec_kind.message, "must be an object schema");
        assert_eq!(name_kind.field, "name_schema");
        assert_eq!(name_kind.message, "must be a string schema");
    }

    #[test]
    fn rejects_schema_and_print_column_errors() {
        // ARRANGE
        let mut bad_schema_keyword = link_document();
        {
            let entry = bad_schema_keyword
                .as_object_mut()
                .unwrap()
                .get_mut("definition")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .first_mut()
                .unwrap()
                .as_object_mut()
                .unwrap();
            let spec = entry
                .get_mut("spec_schema")
                .unwrap()
                .as_object_mut()
                .unwrap();
            let properties = spec.get_mut("properties").unwrap().as_object_mut().unwrap();
            let type_property = properties.get_mut("type").unwrap().as_object_mut().unwrap();
            type_property.insert(String::from("pattern"), string("["));
        }
        let mut bad_default = link_document();
        {
            let entry = bad_default
                .as_object_mut()
                .unwrap()
                .get_mut("definition")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .first_mut()
                .unwrap()
                .as_object_mut()
                .unwrap();
            let spec = entry
                .get_mut("spec_schema")
                .unwrap()
                .as_object_mut()
                .unwrap();
            let properties = spec.get_mut("properties").unwrap().as_object_mut().unwrap();
            let up = properties.get_mut("up").unwrap().as_object_mut().unwrap();
            up.insert(String::from("default"), string("not"));
        }
        let mut bad_path = link_document();
        {
            let entry = bad_path
                .as_object_mut()
                .unwrap()
                .get_mut("definition")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .first_mut()
                .unwrap()
                .as_object_mut()
                .unwrap();
            entry.insert(
                String::from("print_columns"),
                Value::Array(vec![object(&[
                    ("name", string("Ready")),
                    ("path", string("status[")),
                ])]),
            );
        }
        let mut duplicate_column = link_document();
        {
            let entry = duplicate_column
                .as_object_mut()
                .unwrap()
                .get_mut("definition")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .first_mut()
                .unwrap()
                .as_object_mut()
                .unwrap();
            entry.insert(
                String::from("print_columns"),
                Value::Array(vec![
                    object(&[("name", string("Ready")), ("path", string("status.ready"))]),
                    object(&[("name", string("Ready")), ("path", string("status.admin"))]),
                ]),
            );
        }

        // ACT
        let keyword = Definition::parse_document(&bad_schema_keyword).unwrap_err();
        let default = Definition::parse_document(&bad_default).unwrap_err();
        let path = Definition::parse_document(&bad_path).unwrap_err();
        let duplicate = Definition::parse_document(&duplicate_column).unwrap_err();

        // ASSERT
        assert_eq!(keyword.field, "spec_schema.properties.type.pattern");
        assert_eq!(default.field, "spec_schema.properties.up.default");
        assert_eq!(default.message, "invalid default: expected a boolean");
        assert_eq!(path.field, "print_columns[0].path");
        assert_eq!(duplicate.field, "print_columns[1].name");
    }

    #[test]
    fn conditions_injection_reports_collisions_and_fills_missing_properties() {
        // ARRANGE
        let mut collision = link_document();
        {
            let entry = collision
                .as_object_mut()
                .unwrap()
                .get_mut("definition")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .first_mut()
                .unwrap()
                .as_object_mut()
                .unwrap();
            let status = entry
                .get_mut("status_schema")
                .unwrap()
                .as_object_mut()
                .unwrap();
            let properties = status
                .get_mut("properties")
                .unwrap()
                .as_object_mut()
                .unwrap();
            properties.insert(
                String::from("conditions"),
                object(&[("type", string("string"))]),
            );
        }
        let mut bare_status = link_document();
        {
            let entry = bare_status
                .as_object_mut()
                .unwrap()
                .get_mut("definition")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .first_mut()
                .unwrap()
                .as_object_mut()
                .unwrap();
            entry.insert(
                String::from("status_schema"),
                object(&[("type", string("object"))]),
            );
        }

        // ACT
        let collision = Definition::parse_document(&collision).unwrap_err();
        let definition = Definition::parse_document(&bare_status).unwrap().remove(0);
        let missing = status_fields(
            &definition
                .validate_status(&object(&[(
                    "conditions",
                    Value::Array(vec![object(&[("type", string("Ready"))])]),
                )]))
                .unwrap_err(),
        );

        // ASSERT
        assert_eq!(collision.field, "status_schema.properties.conditions");
        assert!(collision.message.contains("reserved"));
        assert!(
            missing
                .iter()
                .any(|entry| { entry.0 == "conditions[0].reason" && entry.1 == "missing field" })
        );
    }

    #[test]
    fn print_columns_reject_empty_names_and_unknown_keys() {
        // ARRANGE
        let mut empty_name = minimal_entry();
        empty_name.as_object_mut().unwrap().insert(
            String::from("print_columns"),
            Value::Array(vec![object(&[
                ("name", string("")),
                ("path", string("status.ready")),
            ])]),
        );
        let mut unknown_key = minimal_entry();
        unknown_key.as_object_mut().unwrap().insert(
            String::from("print_columns"),
            Value::Array(vec![object(&[
                ("name", string("Ready")),
                ("path", string("status.ready")),
                ("format", string("text")),
            ])]),
        );

        // ACT
        let empty = entry_error(empty_name);
        let unknown = entry_error(unknown_key);

        // ASSERT
        assert_eq!(empty.field, "print_columns[0].name");
        assert_eq!(empty.message, "column name must not be empty");
        assert_eq!(unknown.field, "print_columns[0].format");
        assert_eq!(unknown.message, "unknown field");
    }

    #[test]
    fn default_name_schema_enforces_63_byte_boundary() {
        // ARRANGE
        let definition = Definition::parse_document(&minimal_document(minimal_entry()))
            .unwrap()
            .remove(0);
        let accepted_name = "a".repeat(63);
        let rejected_name = "a".repeat(64);

        // ACT
        let accepted = definition.validate_name(&accepted_name);
        let rejected = name_error(definition.validate_name(&rejected_name));
        let empty = name_error(definition.validate_name(""));

        // ASSERT
        accepted.unwrap();
        assert_eq!(rejected, (String::from("name"), String::from("too long")));
        assert_eq!(empty, (String::from("name"), String::from("too short")));
    }

    #[test]
    fn preserves_multiple_definition_entry_order() {
        // ARRANGE
        let first = minimal_entry();
        let mut second = minimal_entry();
        {
            let object = second.as_object_mut().unwrap();
            object.insert(String::from("kind"), string("Widget"));
            object.insert(String::from("plural"), string("widgets"));
            object.insert(String::from("singular"), string("widget"));
        }
        let document = object(&[
            ("api_version", string("muak.dev/v1")),
            ("definition", Value::Array(vec![first, second])),
        ]);

        // ACT
        let definitions = Definition::parse_document(&document).unwrap();
        let kinds: Vec<&str> = definitions.iter().map(|item| item.kind.as_str()).collect();

        // ASSERT
        assert_eq!(kinds, vec!["Thing", "Widget"]);
    }
}
