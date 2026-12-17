//! JSON-Schema-like subset parser, defaulting and borrowed validation.

mod bounds;
mod constraints;
mod defaults;
mod matches;
mod node;
mod parse;
mod typed;
mod validate;

use alloc::vec::Vec;

use node::Node;
pub(crate) use node::SchemaType;

use crate::failure::{SchemaError, ValidationErrors};
use crate::value::Value;

/// Parsed schema supporting the exact Muak schema keyword subset.
#[derive(Clone, Debug, PartialEq)]
pub struct Schema {
    nodes: Vec<Node>,
    root: usize,
}

impl Schema {
    /// Parses and validates a schema document.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] for malformed schemas, unsupported keywords or invalid defaults.
    pub fn parse(value: &Value) -> Result<Self, SchemaError> {
        parse::parse(value)
    }

    /// Applies object property defaults recursively and returns the owned normalized value.
    ///
    /// May allocate to materialize defaults or clone the input into the normalized tree.
    #[must_use = "the normalized value must be stored or used"]
    pub fn apply_defaults(&self, value: &Value) -> Value {
        defaults::apply(self, value)
    }

    /// Validates a value and appends every failure to `errors` without allocating on success.
    pub fn validate(&self, value: &Value, errors: &mut ValidationErrors) {
        self.validate_at(value, "", errors);
    }

    /// Applies defaults, validates the normalized value and returns it on success.
    ///
    /// Returns an owned normalized value and may allocate to materialize defaults or clone
    /// the input. Validation itself only allocates when reporting failures.
    ///
    /// # Errors
    ///
    /// Returns every validation failure when the normalized value does not match the schema.
    pub fn validate_and_default(&self, value: &Value) -> Result<Value, ValidationErrors> {
        let normalized = self.apply_defaults(value);
        let mut errors = ValidationErrors::new();
        self.validate(&normalized, &mut errors);

        if errors.is_empty() {
            Ok(normalized)
        } else {
            Err(errors)
        }
    }

    /// Validates a value reporting root failures under `root_field`.
    pub(crate) fn validate_at(
        &self,
        value: &Value,
        root_field: &'static str,
        errors: &mut ValidationErrors,
    ) {
        validate::validate_root(self, value, root_field, errors);
    }

    /// Validates a borrowed string reporting root failures under `root_field`.
    pub(crate) fn validate_str_at(
        &self,
        text: &str,
        root_field: &'static str,
        errors: &mut ValidationErrors,
    ) {
        validate::validate_str(self, text, root_field, errors);
    }

    /// Returns the root schema type when present.
    pub(crate) fn root_kind(&self) -> Option<SchemaType> {
        let node = self.nodes.get(self.root)?;

        node.kind
    }

    fn node(&self, index: usize) -> Option<&Node> {
        self.nodes.get(index)
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::{Schema, SchemaType};
    use crate::failure::ValidationErrors;
    use crate::value::{Object, Value};

    fn object(entries: &[(&str, Value)]) -> Value {
        let mut map = Object::new();
        for entry in entries {
            map.insert(String::from(entry.0), entry.1.clone());
        }

        Value::Object(map)
    }

    fn string(value: &str) -> Value {
        Value::String(String::from(value))
    }

    fn array(items: Vec<Value>) -> Value {
        Value::Array(items)
    }

    fn parse_schema(entries: &[(&str, Value)]) -> Schema {
        Schema::parse(&object(entries)).unwrap()
    }

    fn errors_of(schema: &Schema, value: &Value) -> Vec<(String, String)> {
        let mut errors = ValidationErrors::new();
        schema.validate(value, &mut errors);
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

    fn only_error(schema: &Schema, value: &Value) -> (String, String) {
        let errors = errors_of(schema, value);
        assert_eq!(errors.len(), 1, "expected one error, got {errors:?}");

        errors.into_iter().next().unwrap()
    }

    fn nested_schema(name: &str, entries: &[(&str, Value)]) -> Value {
        let mut map = Object::new();
        for entry in entries {
            map.insert(String::from(entry.0), entry.1.clone());
        }
        let mut object = Object::new();
        object.insert(String::from("type"), string("object"));
        object.insert(
            String::from("properties"),
            object_with(&[(name, Value::Object(map))]),
        );

        Value::object(object)
    }

    fn object_with(entries: &[(&str, Value)]) -> Value {
        let mut map = Object::new();
        for entry in entries {
            map.insert(String::from(entry.0), entry.1.clone());
        }

        Value::object(map)
    }

    fn schema_for_kind(kind: &str) -> Schema {
        if kind == "array" {
            parse_schema(&[
                ("type", string(kind)),
                ("items", object(&[("type", string("string"))])),
            ])
        } else {
            parse_schema(&[("type", string(kind))])
        }
    }

    #[test]
    fn parse_rejects_missing_type_and_unknown_keywords() {
        // ARRANGE
        let no_type = object(&[("minLength", Value::unsigned(1))]);
        let unknown = object(&[("type", string("string")), ("pattern", string("a"))]);
        let root_default = object(&[("type", string("string")), ("default", string("x"))]);
        let wrong_type_keyword = object(&[("type", Value::signed(1))]);
        let bad_type = object(&[("type", string("null"))]);
        let string_properties = object(&[
            ("type", string("string")),
            ("properties", Value::Object(Object::new())),
        ]);

        // ACT
        let missing = Schema::parse(&no_type).unwrap_err();
        let unsupported = Schema::parse(&unknown).unwrap_err();
        let default = Schema::parse(&root_default).unwrap_err();
        let wrong = Schema::parse(&wrong_type_keyword).unwrap_err();
        let unsupported_type = Schema::parse(&bad_type).unwrap_err();
        let misplaced = Schema::parse(&string_properties).unwrap_err();

        // ASSERT
        assert_eq!(missing.path, "type");
        assert!(missing.message.contains("missing required"));
        assert_eq!(unsupported.path, "pattern");
        assert!(unsupported.message.contains("unsupported schema keyword"));
        assert_eq!(default.path, "default");
        assert!(
            default
                .message
                .contains("only allowed on object properties")
        );
        assert_eq!(wrong.path, "type");
        assert_eq!(unsupported_type.path, "type");
        assert!(unsupported_type.message.contains("unsupported type"));
        assert_eq!(misplaced.path, "properties");
    }

    #[test]
    fn parse_rejects_malformed_keyword_values() {
        // ARRANGE
        let array_without_items = object(&[("type", string("array"))]);
        let duplicate_required = object(&[
            ("type", string("object")),
            ("required", array(vec![string("a"), string("a")])),
        ]);
        let empty_enum = object(&[("type", string("string")), ("enum", array(vec![]))]);
        let bad_bounds = object(&[
            ("type", string("integer")),
            ("minimum", Value::signed(10)),
            ("maximum", Value::signed(1)),
        ]);
        let negative_count = object(&[
            ("type", string("array")),
            ("items", object(&[("type", string("string"))])),
            ("minItems", Value::signed(-1)),
        ]);
        let bad_additional = object(&[
            ("type", string("object")),
            ("additionalProperties", string("yes")),
        ]);

        // ACT
        let items = Schema::parse(&array_without_items).unwrap_err();
        let required = Schema::parse(&duplicate_required).unwrap_err();
        let enum_error = Schema::parse(&empty_enum).unwrap_err();
        let bounds = Schema::parse(&bad_bounds).unwrap_err();
        let count = Schema::parse(&negative_count).unwrap_err();
        let additional = Schema::parse(&bad_additional).unwrap_err();

        // ASSERT
        assert_eq!(items.path, "items");
        assert_eq!(required.path, "required[1]");
        assert!(required.message.contains("duplicate required"));
        assert_eq!(enum_error.path, "enum");
        assert_eq!(bounds.path, "maximum");
        assert_eq!(count.path, "minItems");
        assert_eq!(additional.path, "additionalProperties");
    }

    #[test]
    fn parse_rejects_non_finite_numbers_in_schema() {
        // ARRANGE
        let values = [
            object(&[
                ("type", string("number")),
                ("minimum", Value::float(f64::NAN)),
            ]),
            object(&[
                ("type", string("number")),
                ("maximum", Value::float(f64::INFINITY)),
            ]),
            object(&[
                ("type", string("number")),
                ("const", Value::float(f64::INFINITY)),
            ]),
            object(&[
                ("type", string("string")),
                ("enum", array(vec![Value::float(f64::NEG_INFINITY)])),
            ]),
            object(&[
                ("type", string("object")),
                (
                    "properties",
                    object_with(&[(
                        "ratio",
                        object(&[
                            ("type", string("number")),
                            ("default", Value::float(f64::INFINITY)),
                        ]),
                    )]),
                ),
            ]),
        ];

        // ACT
        let results: Vec<(String, String)> = values
            .iter()
            .map(|value| {
                let error = Schema::parse(value).unwrap_err();
                (error.path, error.message)
            })
            .collect();

        // ASSERT
        assert_eq!(
            results,
            vec![
                (
                    String::from("minimum"),
                    String::from("number must be finite")
                ),
                (
                    String::from("maximum"),
                    String::from("number must be finite")
                ),
                (String::from("const"), String::from("number must be finite")),
                (
                    String::from("enum[0]"),
                    String::from("number must be finite")
                ),
                (
                    String::from("properties.ratio.default"),
                    String::from("number must be finite")
                ),
            ]
        );
    }

    #[test]
    fn validates_every_type_mismatch_reason() {
        // ARRANGE
        let cases = [
            ("boolean", Value::signed(1), "expected a boolean"),
            ("integer", Value::float(1.0), "expected an integer"),
            ("number", string("1"), "expected a number"),
            ("string", Value::boolean(true), "expected a string"),
            ("array", Value::Null, "expected an array"),
            ("object", array(vec![]), "expected an object"),
        ];

        // ACT
        let outcomes: Vec<(String, String)> = cases
            .iter()
            .map(|entry| {
                let schema = schema_for_kind(entry.0);

                only_error(&schema, &entry.1)
            })
            .collect();

        // ASSERT
        for (index, entry) in cases.iter().enumerate() {
            let outcome = &outcomes[index];
            assert_eq!(outcome.0, "");
            assert_eq!(outcome.1, entry.2);
        }
    }

    #[test]
    fn validates_integer_number_and_range_boundaries() {
        // ARRANGE
        let integer = parse_schema(&[
            ("type", string("integer")),
            ("minimum", Value::unsigned(10)),
            ("maximum", Value::signed(20)),
        ]);
        let number = parse_schema(&[("type", string("number"))]);

        // ACT
        let ok_signed = errors_of(&integer, &Value::signed(10));
        let ok_unsigned = errors_of(&integer, &Value::unsigned(20));
        let low = only_error(&integer, &Value::signed(9));
        let high = only_error(&integer, &Value::unsigned(21));
        let float_ok = errors_of(&number, &Value::float(1.5));
        let float_int = only_error(&integer, &Value::float(12.0));
        let nan = only_error(&number, &Value::float(f64::NAN));
        let infinity = only_error(&number, &Value::float(f64::INFINITY));

        // ASSERT
        assert_eq!(ok_signed, Vec::new());
        assert_eq!(ok_unsigned, Vec::new());
        assert_eq!(low.1, "out of range");
        assert_eq!(high.1, "out of range");
        assert_eq!(float_ok, Vec::new());
        assert_eq!(float_int.1, "expected an integer");
        assert_eq!(nan.1, "out of range");
        assert_eq!(infinity.1, "out of range");
    }

    #[test]
    fn validates_object_required_unknown_and_nested_paths() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[
                    (
                        "nested",
                        nested_schema(
                            "value",
                            &[
                                ("type", string("string")),
                                ("minLength", Value::unsigned(2)),
                            ],
                        ),
                    ),
                    (
                        "items",
                        object(&[
                            ("type", string("array")),
                            (
                                "items",
                                object(&[
                                    ("type", string("object")),
                                    (
                                        "properties",
                                        object_with(&[(
                                            "name",
                                            object(&[("type", string("string"))]),
                                        )]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
            ("required", array(vec![string("nested")])),
        ]);
        let permissive = parse_schema(&[
            ("type", string("object")),
            ("additionalProperties", Value::boolean(true)),
        ]);

        // ACT
        let missing = only_error(&schema, &object(&[]));
        let unknown = only_error(
            &schema,
            &object(&[
                ("nested", object_with(&[("value", string("ok"))])),
                ("bogus", Value::Null),
            ]),
        );
        let nested = only_error(
            &schema,
            &object(&[("nested", object_with(&[("value", string("x"))]))]),
        );
        let array_path = only_error(
            &schema,
            &object(&[
                ("nested", object_with(&[("value", string("ok"))])),
                ("items", array(vec![object(&[("name", Value::signed(1))])])),
            ]),
        );
        let accepted = errors_of(&permissive, &object(&[("anything", Value::signed(1))]));

        // ASSERT
        assert_eq!(
            missing,
            (String::from("nested"), String::from("missing field"))
        );
        assert_eq!(
            unknown,
            (String::from("bogus"), String::from("unknown field"))
        );
        assert_eq!(
            nested,
            (String::from("nested.value"), String::from("too short"))
        );
        assert_eq!(
            array_path,
            (
                String::from("items[0].name"),
                String::from("expected a string")
            )
        );
        assert_eq!(accepted, Vec::new());
    }

    #[test]
    fn reports_missing_required_field_after_defaults() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("object")),
            ("required", array(vec![string("mtu")])),
        ]);

        // ACT
        let error = only_error(&schema, &object(&[]));

        // ASSERT
        assert_eq!(error, (String::from("mtu"), String::from("missing field")));
    }

    #[test]
    fn validates_string_constraints_in_utf8_bytes() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("string")),
            ("minLength", Value::unsigned(2)),
            ("maxLength", Value::unsigned(4)),
            ("forbiddenCharacters", string("/:")),
            ("forbidWhitespace", Value::boolean(true)),
        ]);

        // ACT
        let short = only_error(&schema, &string("a"));
        let long = only_error(&schema, &string("abcde"));
        let forbidden = only_error(&schema, &string("a/b"));
        let whitespace = only_error(&schema, &string("a b"));
        let valid = errors_of(&schema, &string("éé"));
        let all = errors_of(&schema, &string(" "));

        // ASSERT
        assert_eq!(short, (String::new(), String::from("too short")));
        assert_eq!(long, (String::new(), String::from("too long")));
        assert_eq!(
            forbidden,
            (String::new(), String::from("forbidden character"))
        );
        assert_eq!(
            whitespace,
            (String::new(), String::from("whitespace forbidden"))
        );
        assert_eq!(valid, Vec::new());
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn validates_array_length_and_items() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("array")),
            (
                "items",
                object(&[("type", string("integer")), ("minimum", Value::signed(1))]),
            ),
            ("minItems", Value::unsigned(1)),
            ("maxItems", Value::unsigned(2)),
        ]);

        // ACT
        let empty = only_error(&schema, &array(vec![]));
        let too_many = only_error(
            &schema,
            &array(vec![Value::signed(1), Value::signed(2), Value::signed(3)]),
        );
        let item = only_error(&schema, &array(vec![Value::signed(1), Value::signed(0)]));
        let valid = errors_of(&schema, &array(vec![Value::signed(1)]));

        // ASSERT
        assert_eq!(empty, (String::new(), String::from("out of range")));
        assert_eq!(too_many, (String::new(), String::from("out of range")));
        assert_eq!(item, (String::from("[1]"), String::from("out of range")));
        assert_eq!(valid, Vec::new());
    }

    #[test]
    fn validates_enum_const_and_not() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("string")),
            ("enum", array(vec![string("dummy"), string("other")])),
            ("const", string("dummy")),
            ("not", object(&[("enum", array(vec![string("dummy")]))])),
        ]);
        let name_schema = parse_schema(&[
            ("type", string("string")),
            (
                "not",
                object(&[("enum", array(vec![string("."), string("..")]))]),
            ),
        ]);

        // ACT
        let unsupported = only_error(&schema, &string("other"));
        let not_satisfied = only_error(&schema, &string("dummy"));
        let name_dot = only_error(&name_schema, &string("."));
        let name_valid = errors_of(&name_schema, &string("link0"));

        // ASSERT
        assert_eq!(
            unsupported,
            (String::new(), String::from("unsupported value"))
        );
        assert_eq!(
            not_satisfied,
            (String::new(), String::from("not satisfied"))
        );
        assert_eq!(name_dot, (String::new(), String::from("not satisfied")));
        assert_eq!(name_valid, Vec::new());
    }

    #[test]
    fn rejects_enum_and_const_separately() {
        // ARRANGE
        let enum_only = parse_schema(&[
            ("type", string("string")),
            ("enum", array(vec![string("a"), string("b")])),
        ]);
        let const_only = parse_schema(&[("type", string("string")), ("const", string("a"))]);

        // ACT
        let enum_error = only_error(&enum_only, &string("c"));
        let const_error = only_error(&const_only, &string("b"));

        // ASSERT
        assert_eq!(enum_error.1, "unsupported value");
        assert_eq!(const_error.1, "unsupported value");
    }

    #[test]
    fn applies_object_and_nested_defaults_before_validation() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[
                    (
                        "up",
                        object(&[
                            ("type", string("boolean")),
                            ("default", Value::boolean(false)),
                        ]),
                    ),
                    ("mtu", object(&[("type", string("integer"))])),
                    (
                        "nested",
                        object(&[
                            ("type", string("object")),
                            (
                                "properties",
                                object_with(&[(
                                    "flag",
                                    object(&[
                                        ("type", string("boolean")),
                                        ("default", Value::boolean(true)),
                                    ]),
                                )]),
                            ),
                        ]),
                    ),
                    (
                        "items",
                        object(&[
                            ("type", string("array")),
                            (
                                "items",
                                object(&[
                                    ("type", string("object")),
                                    (
                                        "properties",
                                        object_with(&[(
                                            "up",
                                            object(&[
                                                ("type", string("boolean")),
                                                ("default", Value::boolean(false)),
                                            ]),
                                        )]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
            ("required", array(vec![string("up"), string("mtu")])),
        ]);
        let input = object(&[
            ("up", Value::boolean(true)),
            ("mtu", Value::signed(1500)),
            ("nested", object(&[])),
            (
                "items",
                array(vec![object(&[]), object(&[("up", Value::boolean(true))])]),
            ),
        ]);

        // ACT
        let normalized = schema.validate_and_default(&input).unwrap();

        // ASSERT
        assert_eq!(normalized.get("up"), Some(&Value::boolean(true)));
        assert_eq!(normalized.get("mtu"), Some(&Value::signed(1500)));
        let nested = normalized.get("nested").and_then(Value::as_object).unwrap();
        assert_eq!(nested.get("flag"), Some(&Value::boolean(true)));
        let items = normalized.get("items").and_then(Value::as_array).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].get("up"), Some(&Value::boolean(false)));
        assert_eq!(items[1].get("up"), Some(&Value::boolean(true)));
    }

    #[test]
    fn default_satisfies_required_and_reports_validation_errors() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[(
                    "up",
                    object(&[
                        ("type", string("boolean")),
                        ("default", Value::boolean(false)),
                    ]),
                )]),
            ),
            ("required", array(vec![string("up")])),
        ]);
        let reference = parse_schema(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[("up", object(&[("type", string("boolean"))]))]),
            ),
            ("required", array(vec![string("up")])),
        ]);

        // ACT
        let normalized = schema.validate_and_default(&object(&[])).unwrap();
        let rejected = reference.validate_and_default(&object(&[])).unwrap_err();

        // ASSERT
        assert_eq!(normalized.get("up"), Some(&Value::boolean(false)));
        assert_eq!(rejected.errors[0].field.as_str(), "up");
        assert_eq!(rejected.errors[0].reason.as_str(), "missing field");
    }

    #[test]
    fn invalid_defaults_are_rejected_at_parse() {
        // ARRANGE
        let bad_default = object(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[(
                    "up",
                    object(&[("type", string("boolean")), ("default", string("no"))]),
                )]),
            ),
        ]);

        // ACT
        let error = Schema::parse(&bad_default).unwrap_err();

        // ASSERT
        assert_eq!(error.path, "properties.up.default");
        assert_eq!(error.message, "invalid default: expected a boolean");
    }

    #[test]
    fn root_type_and_not_schema_parse_rules() {
        // ARRANGE
        let root = parse_schema(&[("type", string("object"))]);
        let not_with_type = parse_schema(&[
            ("type", string("string")),
            (
                "not",
                object(&[
                    ("type", string("string")),
                    ("minLength", Value::unsigned(2)),
                ]),
            ),
        ]);

        // ACT
        let kind = root.root_kind();
        let not_error = only_error(&not_with_type, &string("ab"));

        // ASSERT
        assert_eq!(kind, Some(SchemaType::Object));
        assert_eq!(not_error.1, "not satisfied");
    }

    #[test]
    fn enum_and_const_compare_numbers_numerically() {
        // ARRANGE
        let enum_schema = parse_schema(&[
            ("type", string("number")),
            ("enum", array(vec![Value::float(1.0)])),
        ]);
        let const_schema =
            parse_schema(&[("type", string("number")), ("const", Value::unsigned(0))]);

        // ACT
        let enum_signed = errors_of(&enum_schema, &Value::signed(1));
        let enum_unsigned = errors_of(&enum_schema, &Value::unsigned(1));
        let enum_float = errors_of(&enum_schema, &Value::float(1.0));
        let enum_rejected = only_error(&enum_schema, &Value::float(1.5));
        let const_negative_zero = errors_of(&const_schema, &Value::float(-0.0));
        let const_rejected = only_error(&const_schema, &Value::signed(1));

        // ASSERT
        assert_eq!(enum_signed, Vec::new());
        assert_eq!(enum_unsigned, Vec::new());
        assert_eq!(enum_float, Vec::new());
        assert_eq!(
            enum_rejected,
            (String::new(), String::from("unsupported value"))
        );
        assert_eq!(const_negative_zero, Vec::new());
        assert_eq!(
            const_rejected,
            (String::new(), String::from("unsupported value"))
        );
    }

    #[test]
    fn nested_not_schemas_negate_recursively() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("string")),
            (
                "not",
                object(&[
                    ("type", string("string")),
                    ("not", object(&[("const", string("blocked"))])),
                ]),
            ),
        ]);

        // ACT
        let blocked = errors_of(&schema, &string("blocked"));
        let other = only_error(&schema, &string("other"));

        // ASSERT
        assert_eq!(blocked, Vec::new());
        assert_eq!(other, (String::new(), String::from("not satisfied")));
    }

    #[test]
    fn nested_defaults_are_applied_before_default_validation() {
        // ARRANGE
        let valid = object(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[(
                    "wrapped",
                    object(&[
                        ("type", string("object")),
                        ("required", array(vec![string("flag")])),
                        (
                            "properties",
                            object_with(&[(
                                "flag",
                                object(&[
                                    ("type", string("boolean")),
                                    ("default", Value::boolean(false)),
                                ]),
                            )]),
                        ),
                        ("default", object(&[])),
                    ]),
                )]),
            ),
        ]);
        let invalid = object(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[(
                    "wrapped",
                    object(&[
                        ("type", string("object")),
                        ("required", array(vec![string("missing")])),
                        ("default", object(&[])),
                    ]),
                )]),
            ),
        ]);

        // ACT
        let schema = Schema::parse(&valid).unwrap();
        let normalized = schema.validate_and_default(&object(&[])).unwrap();
        let error = Schema::parse(&invalid).unwrap_err();

        // ASSERT
        assert_eq!(
            normalized
                .get("wrapped")
                .and_then(|value| value.get("flag")),
            Some(&Value::boolean(false))
        );
        assert_eq!(error.path, "properties.wrapped.default");
        assert_eq!(error.message, "invalid default: missing: missing field");
    }

    #[test]
    fn rejects_non_finite_floats_anywhere_in_values() {
        // ARRANGE
        let number = parse_schema(&[("type", string("number"))]);
        let permissive = parse_schema(&[
            ("type", string("object")),
            (
                "properties",
                object_with(&[("known", object(&[("type", string("number"))]))]),
            ),
            ("additionalProperties", Value::boolean(true)),
        ]);
        let non_finite = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];

        // ACT
        let number_errors: Vec<(String, String)> = non_finite
            .iter()
            .map(|value| only_error(&number, &Value::float(*value)))
            .collect();
        let unknown_float = only_error(&permissive, &object(&[("extra", Value::float(f64::NAN))]));
        let unknown_infinity = only_error(
            &permissive,
            &object(&[("extra", Value::float(f64::INFINITY))]),
        );
        let unknown_array = only_error(
            &permissive,
            &object(&[("extra", array(vec![Value::float(f64::NAN)]))]),
        );
        let unknown_object = only_error(
            &permissive,
            &object(&[(
                "extra",
                object_with(&[("deep", Value::float(f64::NEG_INFINITY))]),
            )]),
        );
        let known = only_error(
            &permissive,
            &object(&[("known", Value::float(f64::INFINITY))]),
        );

        // ASSERT
        for outcome in &number_errors {
            assert_eq!(outcome, &(String::new(), String::from("out of range")));
        }
        assert_eq!(
            unknown_float,
            (String::from("extra"), String::from("out of range"))
        );
        assert_eq!(
            unknown_infinity,
            (String::from("extra"), String::from("out of range"))
        );
        assert_eq!(
            unknown_array,
            (String::from("extra[0]"), String::from("out of range"))
        );
        assert_eq!(
            unknown_object,
            (String::from("extra.deep"), String::from("out of range"))
        );
        assert_eq!(known, (String::from("known"), String::from("out of range")));
    }

    #[test]
    fn defaults_preserve_unknown_keys_when_additional_properties_allowed() {
        // ARRANGE
        let schema = parse_schema(&[
            ("type", string("object")),
            ("additionalProperties", Value::boolean(true)),
            (
                "properties",
                object_with(&[(
                    "up",
                    object(&[
                        ("type", string("boolean")),
                        ("default", Value::boolean(false)),
                    ]),
                )]),
            ),
        ]);
        let input = object(&[("extra", Value::signed(7))]);

        // ACT
        let normalized = schema.apply_defaults(&input);

        // ASSERT
        assert_eq!(normalized.get("extra"), Some(&Value::signed(7)));
        assert_eq!(normalized.get("up"), Some(&Value::boolean(false)));
    }
}
