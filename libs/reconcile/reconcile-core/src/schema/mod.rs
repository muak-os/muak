//! JSON-Schema-like subset parser, defaulting and borrowed validation.

mod bounds;
mod constraints;
mod defaults;
mod equality;
mod matches;
mod node;
mod parse;
mod predicates;
mod typed;
mod validate;

use node::Node;
pub(crate) use node::SchemaType;
use serde_json::Value;

use crate::failure::{SchemaError, ValidationErrors};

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

    /// Tightens root string length bounds to the base resource name limits.
    pub(crate) fn apply_name_bounds(&mut self) {
        let Some(node) = self.nodes.get_mut(self.root) else {
            return;
        };
        node.min_length = Some(node.min_length.map_or(1, |minimum| minimum.max(1)));
        node.max_length = Some(
            node.max_length
                .map_or(crate::name::MAX_NAME_LEN, |maximum| {
                    maximum.min(crate::name::MAX_NAME_LEN)
                }),
        );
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
    use serde_json::{Number, Value, json};

    use super::{Schema, SchemaType};
    use crate::failure::ValidationErrors;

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

    fn schema_for_kind(kind: &str) -> Schema {
        let value = if kind == "array" {
            json!({"type": kind, "items": {"type": "string"}})
        } else {
            json!({"type": kind})
        };

        Schema::parse(&value).unwrap()
    }

    #[test]
    fn parse_rejects_missing_type_and_unknown_keywords() {
        // ARRANGE
        let no_type = json!({"minLength": 1_i64});
        let unknown = json!({"type": "string", "pattern": "a"});
        let root_default = json!({"type": "string", "default": "x"});
        let wrong_type_keyword = json!({"type": 1_i64});
        let bad_type = json!({"type": "null"});
        let string_properties = json!({"type": "string", "properties": {}});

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
        let array_without_items = json!({"type": "array"});
        let duplicate_required = json!({
            "type": "object",
            "required": ["a", "a"]
        });
        let empty_enum = json!({"type": "string", "enum": []});
        let bad_bounds = json!({"type": "integer", "minimum": 10_i64, "maximum": 1_i64});
        let negative_count = json!({
            "type": "array",
            "items": {"type": "string"},
            "minItems": -1_i64
        });
        let bad_additional = json!({"type": "object", "additionalProperties": "yes"});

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
    fn parse_rejects_non_number_bounds_and_non_integer_counts() {
        // ARRANGE
        let string_minimum = json!({"type": "number", "minimum": "1"});
        let bool_maximum = json!({"type": "number", "maximum": true});
        let fractional_items = json!({
            "type": "array",
            "items": {"type": "string"},
            "minItems": 1.5_f64
        });
        let negative_length = json!({"type": "string", "maxLength": -2_i64});

        // ACT
        let minimum = Schema::parse(&string_minimum).unwrap_err();
        let maximum = Schema::parse(&bool_maximum).unwrap_err();
        let items = Schema::parse(&fractional_items).unwrap_err();
        let length = Schema::parse(&negative_length).unwrap_err();

        // ASSERT
        assert_eq!(minimum.path, "minimum");
        assert_eq!(minimum.message, "`minimum` must be a number");
        assert_eq!(maximum.path, "maximum");
        assert_eq!(maximum.message, "`maximum` must be a number");
        assert_eq!(items.path, "minItems");
        assert_eq!(items.message, "`minItems` must be a non-negative integer");
        assert_eq!(length.path, "maxLength");
        assert_eq!(length.message, "`maxLength` must be a non-negative integer");
    }

    #[test]
    fn validates_every_type_mismatch_reason() {
        // ARRANGE
        let cases = [
            ("boolean", json!(1_i64), "expected a boolean"),
            ("integer", json!(1.0_f64), "expected an integer"),
            ("number", json!("1"), "expected a number"),
            ("string", json!(true), "expected a string"),
            ("array", Value::Null, "expected an array"),
            ("object", json!([]), "expected an object"),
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
        let integer = Schema::parse(&json!({
            "type": "integer",
            "minimum": 10_i64,
            "maximum": 20_i64
        }))
        .unwrap();
        let number = Schema::parse(&json!({"type": "number"})).unwrap();

        // ACT
        let ok_signed = errors_of(&integer, &json!(10_i64));
        let ok_unsigned = errors_of(&integer, &json!(20_i64));
        let low = only_error(&integer, &json!(9_i64));
        let high = only_error(&integer, &json!(21_i64));
        let float_ok = errors_of(&number, &json!(1.5_f64));
        let float_int = only_error(&integer, &json!(12.0_f64));

        // ASSERT
        assert_eq!(ok_signed, Vec::new());
        assert_eq!(ok_unsigned, Vec::new());
        assert_eq!(low.1, "out of range");
        assert_eq!(high.1, "out of range");
        assert_eq!(float_ok, Vec::new());
        assert_eq!(float_int.1, "expected an integer");
    }

    #[test]
    fn validates_number_bounds_across_json_number_forms() {
        // ARRANGE
        let bounded = Schema::parse(&json!({
            "type": "number",
            "minimum": 1_i64,
            "maximum": 2.5_f64
        }))
        .unwrap();
        let wide = Schema::parse(&json!({
            "type": "integer",
            "minimum": Value::Number(Number::from(-5_i64)),
            "maximum": Value::Number(Number::from(u64::MAX))
        }))
        .unwrap();

        // ACT
        let float_min = errors_of(&bounded, &json!(1.0_f64));
        let float_max = errors_of(&bounded, &json!(2.5_f64));
        let low = only_error(&bounded, &json!(0.5_f64));
        let high = only_error(&bounded, &json!(2.6_f64));
        let unsigned_max = errors_of(&wide, &Value::Number(Number::from(u64::MAX)));
        let signed_low = only_error(&wide, &Value::Number(Number::from(i64::MIN)));

        // ASSERT
        assert_eq!(float_min, Vec::new());
        assert_eq!(float_max, Vec::new());
        assert_eq!(low.1, "out of range");
        assert_eq!(high.1, "out of range");
        assert_eq!(unsigned_max, Vec::new());
        assert_eq!(signed_low.1, "out of range");
    }

    #[test]
    fn validates_object_required_unknown_and_nested_paths() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "object",
            "properties": {
                "nested": {
                    "type": "object",
                    "properties": {
                        "value": {"type": "string", "minLength": 2_i64}
                    }
                },
                "items": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {"name": {"type": "string"}}
                    }
                }
            },
            "required": ["nested"]
        }))
        .unwrap();
        let permissive = Schema::parse(&json!({
            "type": "object",
            "additionalProperties": true
        }))
        .unwrap();

        // ACT
        let missing = only_error(&schema, &json!({}));
        let unknown = only_error(&schema, &json!({"nested": {"value": "ok"}, "bogus": null}));
        let nested = only_error(&schema, &json!({"nested": {"value": "x"}}));
        let array_path = only_error(
            &schema,
            &json!({"nested": {"value": "ok"}, "items": [{"name": 1_i64}]}),
        );
        let accepted = errors_of(&permissive, &json!({"anything": 1_i64}));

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
        let schema = Schema::parse(&json!({
            "type": "object",
            "required": ["mtu"]
        }))
        .unwrap();

        // ACT
        let error = only_error(&schema, &json!({}));

        // ASSERT
        assert_eq!(error, (String::from("mtu"), String::from("missing field")));
    }

    #[test]
    fn validates_string_constraints_in_utf8_bytes() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "string",
            "minLength": 2_i64,
            "maxLength": 4_i64,
            "forbiddenCharacters": "/:",
            "forbidWhitespace": true
        }))
        .unwrap();

        // ACT
        let short = only_error(&schema, &json!("a"));
        let long = only_error(&schema, &json!("abcde"));
        let forbidden = only_error(&schema, &json!("a/b"));
        let whitespace = only_error(&schema, &json!("a b"));
        let valid = errors_of(&schema, &json!("éé"));
        let all = errors_of(&schema, &json!(" "));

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
        let schema = Schema::parse(&json!({
            "type": "array",
            "items": {"type": "integer", "minimum": 1_i64},
            "minItems": 1_i64,
            "maxItems": 2_i64
        }))
        .unwrap();

        // ACT
        let empty = only_error(&schema, &json!([]));
        let too_many = only_error(&schema, &json!([1_i64, 2_i64, 3_i64]));
        let item = only_error(&schema, &json!([1_i64, 0_i64]));
        let valid = errors_of(&schema, &json!([1_i64]));

        // ASSERT
        assert_eq!(empty, (String::new(), String::from("out of range")));
        assert_eq!(too_many, (String::new(), String::from("out of range")));
        assert_eq!(item, (String::from("[1]"), String::from("out of range")));
        assert_eq!(valid, Vec::new());
    }

    #[test]
    fn validates_enum_const_and_not() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "string",
            "enum": ["dummy", "other"],
            "const": "dummy",
            "not": {"enum": ["dummy"]}
        }))
        .unwrap();
        let name_schema = Schema::parse(&json!({
            "type": "string",
            "not": {"enum": [".", ".."]}
        }))
        .unwrap();

        // ACT
        let unsupported = only_error(&schema, &json!("other"));
        let not_satisfied = only_error(&schema, &json!("dummy"));
        let name_dot = only_error(&name_schema, &json!("."));
        let name_valid = errors_of(&name_schema, &json!("link0"));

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
        let enum_only = Schema::parse(&json!({
            "type": "string",
            "enum": ["a", "b"]
        }))
        .unwrap();
        let const_only = Schema::parse(&json!({"type": "string", "const": "a"})).unwrap();

        // ACT
        let enum_error = only_error(&enum_only, &json!("c"));
        let const_error = only_error(&const_only, &json!("b"));

        // ASSERT
        assert_eq!(enum_error.1, "unsupported value");
        assert_eq!(const_error.1, "unsupported value");
    }

    #[test]
    fn applies_object_and_nested_defaults_before_validation() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "object",
            "properties": {
                "up": {"type": "boolean", "default": false},
                "mtu": {"type": "integer"},
                "nested": {
                    "type": "object",
                    "properties": {
                        "flag": {"type": "boolean", "default": true}
                    }
                },
                "items": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "up": {"type": "boolean", "default": false}
                        }
                    }
                }
            },
            "required": ["up", "mtu"]
        }))
        .unwrap();
        let input = json!({
            "up": true,
            "mtu": 1500_i64,
            "nested": {},
            "items": [{}, {"up": true}]
        });

        // ACT
        let normalized = schema.validate_and_default(&input).unwrap();

        // ASSERT
        assert_eq!(normalized.get("up"), Some(&json!(true)));
        assert_eq!(normalized.get("mtu"), Some(&json!(1500_i64)));
        let nested = normalized.get("nested").unwrap();
        assert_eq!(nested.get("flag"), Some(&json!(true)));
        let items = normalized.get("items").and_then(Value::as_array).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].get("up"), Some(&json!(false)));
        assert_eq!(items[1].get("up"), Some(&json!(true)));
    }

    #[test]
    fn default_satisfies_required_and_reports_validation_errors() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "object",
            "properties": {
                "up": {"type": "boolean", "default": false}
            },
            "required": ["up"]
        }))
        .unwrap();
        let reference = Schema::parse(&json!({
            "type": "object",
            "properties": {
                "up": {"type": "boolean"}
            },
            "required": ["up"]
        }))
        .unwrap();

        // ACT
        let normalized = schema.validate_and_default(&json!({})).unwrap();
        let rejected = reference.validate_and_default(&json!({})).unwrap_err();

        // ASSERT
        assert_eq!(normalized.get("up"), Some(&json!(false)));
        assert_eq!(rejected.errors[0].field.as_str(), "up");
        assert_eq!(rejected.errors[0].reason.as_str(), "missing field");
    }

    #[test]
    fn invalid_defaults_are_rejected_at_parse() {
        // ARRANGE
        let bad_default = json!({
            "type": "object",
            "properties": {
                "up": {"type": "boolean", "default": "no"}
            }
        });

        // ACT
        let error = Schema::parse(&bad_default).unwrap_err();

        // ASSERT
        assert_eq!(error.path, "properties.up.default");
        assert_eq!(error.message, "invalid default: expected a boolean");
    }

    #[test]
    fn root_type_and_not_schema_parse_rules() {
        // ARRANGE
        let root = Schema::parse(&json!({"type": "object"})).unwrap();
        let not_with_type = Schema::parse(&json!({
            "type": "string",
            "not": {"type": "string", "minLength": 2_i64}
        }))
        .unwrap();

        // ACT
        let kind = root.root_kind();
        let not_error = only_error(&not_with_type, &json!("ab"));

        // ASSERT
        assert_eq!(kind, Some(SchemaType::Object));
        assert_eq!(not_error.1, "not satisfied");
    }

    #[test]
    fn enum_and_const_compare_numbers_numerically() {
        // ARRANGE
        let enum_schema = Schema::parse(&json!({
            "type": "number",
            "enum": [1.0_f64]
        }))
        .unwrap();
        let const_schema = Schema::parse(&json!({
            "type": "number",
            "const": 0_i64
        }))
        .unwrap();
        let nested_schema = Schema::parse(&json!({
            "type": "object",
            "properties": {"n": {"type": "number"}},
            "enum": [{"n": 1_i64}]
        }))
        .unwrap();
        let not_schema = Schema::parse(&json!({
            "type": "number",
            "not": {"enum": [1_i64]}
        }))
        .unwrap();

        // ACT
        let enum_signed = errors_of(&enum_schema, &Value::Number(Number::from(1_i64)));
        let enum_unsigned = errors_of(&enum_schema, &Value::Number(Number::from(1_u64)));
        let enum_float = errors_of(&enum_schema, &json!(1.0_f64));
        let enum_rejected = only_error(&enum_schema, &json!(1.5_f64));
        let const_negative_zero = errors_of(&const_schema, &json!(-0.0_f64));
        let const_rejected = only_error(&const_schema, &json!(1_i64));
        let nested_equal = errors_of(&nested_schema, &json!({"n": 1.0_f64}));
        let nested_rejected = only_error(&nested_schema, &json!({"n": 1.5_f64}));
        let not_equal = only_error(&not_schema, &json!(1.0_f64));
        let not_different = errors_of(&not_schema, &json!(1.5_f64));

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
        assert_eq!(nested_equal, Vec::new());
        assert_eq!(nested_rejected.1, "unsupported value");
        assert_eq!(not_equal, (String::new(), String::from("not satisfied")));
        assert_eq!(not_different, Vec::new());
    }

    #[test]
    fn nested_not_schemas_negate_recursively() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "string",
            "not": {
                "type": "string",
                "not": {"const": "blocked"}
            }
        }))
        .unwrap();

        // ACT
        let blocked = errors_of(&schema, &json!("blocked"));
        let other = only_error(&schema, &json!("other"));

        // ASSERT
        assert_eq!(blocked, Vec::new());
        assert_eq!(other, (String::new(), String::from("not satisfied")));
    }

    #[test]
    fn not_matching_shares_validation_constraint_predicates() {
        // ARRANGE
        let numeric = Schema::parse(&json!({
            "type": "number",
            "not": {"type": "number", "minimum": 0_i64, "maximum": 5_i64}
        }))
        .unwrap();
        let string = Schema::parse(&json!({
            "type": "string",
            "not": {"type": "string", "minLength": 2_i64, "forbiddenCharacters": "/"}
        }))
        .unwrap();
        let array = Schema::parse(&json!({
            "type": "array",
            "items": {"type": "integer"},
            "not": {"type": "array", "items": {"type": "integer"}, "minItems": 2_i64}
        }))
        .unwrap();
        let object = Schema::parse(&json!({
            "type": "object",
            "additionalProperties": true,
            "not": {
                "type": "object",
                "required": ["a"],
                "properties": {"a": {"type": "integer"}}
            }
        }))
        .unwrap();
        let kind = Schema::parse(&json!({
            "type": "number",
            "not": {"type": "integer"}
        }))
        .unwrap();

        // ACT
        let numeric_inside = only_error(&numeric, &json!(3_i64));
        let numeric_outside = errors_of(&numeric, &json!(6_i64));
        let string_inside = only_error(&string, &json!("ab"));
        let string_short = errors_of(&string, &json!("a"));
        let string_forbidden = errors_of(&string, &json!("a/b"));
        let array_inside = only_error(&array, &json!([1_i64, 2_i64]));
        let array_short = errors_of(&array, &json!([1_i64]));
        let object_inside = only_error(&object, &json!({"a": 1_i64}));
        let object_unknown = errors_of(&object, &json!({"a": 1_i64, "b": 2_i64}));
        let object_missing = errors_of(&object, &json!({}));
        let kind_integer = only_error(&kind, &json!(1_i64));
        let kind_fraction = errors_of(&kind, &json!(1.5_f64));

        // ASSERT
        assert_eq!(numeric_inside.1, "not satisfied");
        assert_eq!(numeric_outside, Vec::new());
        assert_eq!(string_inside.1, "not satisfied");
        assert_eq!(string_short, Vec::new());
        assert_eq!(string_forbidden, Vec::new());
        assert_eq!(array_inside.1, "not satisfied");
        assert_eq!(array_short, Vec::new());
        assert_eq!(object_inside.1, "not satisfied");
        assert_eq!(object_unknown, Vec::new());
        assert_eq!(object_missing, Vec::new());
        assert_eq!(kind_integer.1, "not satisfied");
        assert_eq!(kind_fraction, Vec::new());
    }

    #[test]
    fn nested_defaults_are_applied_before_default_validation() {
        // ARRANGE
        let valid = json!({
            "type": "object",
            "properties": {
                "wrapped": {
                    "type": "object",
                    "required": ["flag"],
                    "properties": {
                        "flag": {"type": "boolean", "default": false}
                    },
                    "default": {}
                }
            }
        });
        let invalid = json!({
            "type": "object",
            "properties": {
                "wrapped": {
                    "type": "object",
                    "required": ["missing"],
                    "default": {}
                }
            }
        });

        // ACT
        let schema = Schema::parse(&valid).unwrap();
        let normalized = schema.validate_and_default(&json!({})).unwrap();
        let error = Schema::parse(&invalid).unwrap_err();

        // ASSERT
        assert_eq!(
            normalized
                .get("wrapped")
                .and_then(|value| value.get("flag")),
            Some(&json!(false))
        );
        assert_eq!(error.path, "properties.wrapped.default");
        assert_eq!(error.message, "invalid default: missing: missing field");
    }

    #[test]
    fn defaults_preserve_unknown_keys_when_additional_properties_allowed() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "object",
            "additionalProperties": true,
            "properties": {
                "up": {"type": "boolean", "default": false}
            }
        }))
        .unwrap();
        let input = json!({"extra": 7_i64});

        // ACT
        let normalized = schema.apply_defaults(&input);

        // ASSERT
        assert_eq!(normalized.get("extra"), Some(&json!(7_i64)));
        assert_eq!(normalized.get("up"), Some(&json!(false)));
    }

    #[test]
    fn defaults_and_objects_use_sorted_json_keys() {
        // ARRANGE
        let schema = Schema::parse(&json!({
            "type": "object",
            "additionalProperties": true,
            "properties": {
                "up": {"type": "boolean", "default": false}
            }
        }))
        .unwrap();
        let input = json!({"z": 1_i64, "a": 2_i64});

        // ACT
        let normalized = schema.apply_defaults(&input);
        let keys: Vec<&str> = normalized
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();

        // ASSERT
        assert_eq!(keys, vec!["a", "up", "z"]);
    }
}
