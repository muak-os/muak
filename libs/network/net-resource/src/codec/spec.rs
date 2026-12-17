//! JSON spec encoding and decoding for links.

use core::any::Any;

use reconcile_api::codec;
use reconcile_core::definition::ValidationErrors;
use serde_json::{Map, Value};

use super::{decode_optional_u32, failure};
use crate::{LinkSpec, LinkType, rules};

pub(super) fn decode(value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
    let Some(object) = value.as_object() else {
        return Err(ValidationErrors::from(failure(
            "spec",
            "expected an object",
        )));
    };
    let mut errors = ValidationErrors::new();
    codec::reject_unknown_json(object, &["type", "up", "mtu"], &mut errors);
    let type_ = decode_type(object, &mut errors);
    let up = decode_up(object, &mut errors);
    let mtu = decode_optional_u32(object, "mtu", &mut errors);
    rules::validate_mtu(mtu, &mut errors);
    errors.finish()?;

    Ok(Box::new(LinkSpec { type_, up, mtu }))
}

pub(super) fn encode(spec: &(dyn Any + Send + Sync)) -> Option<Value> {
    let spec = spec.downcast_ref::<LinkSpec>()?;
    let mut object = Map::new();
    object.insert(
        "type".to_owned(),
        Value::String(type_str(spec.type_).to_owned()),
    );
    object.insert("up".to_owned(), Value::Bool(spec.up));
    if let Some(mtu) = spec.mtu {
        object.insert("mtu".to_owned(), Value::from(mtu));
    }

    Some(Value::Object(object))
}

fn decode_type(object: &Map<String, Value>, errors: &mut ValidationErrors) -> LinkType {
    let Some(value) = object.get("type") else {
        errors.push(failure("type", "missing field"));
        return LinkType::Dummy;
    };
    let Some(value) = value.as_str() else {
        errors.push(failure("type", "expected a string"));
        return LinkType::Dummy;
    };

    if value == "dummy" {
        LinkType::Dummy
    } else {
        errors.push(failure("type", "unsupported type"));
        LinkType::Dummy
    }
}

fn decode_up(object: &Map<String, Value>, errors: &mut ValidationErrors) -> bool {
    let Some(value) = object.get("up") else {
        return false;
    };
    let Some(up) = value.as_bool() else {
        errors.push(failure("up", "expected a boolean"));
        return false;
    };

    up
}

const fn type_str(type_: LinkType) -> &'static str {
    match type_ {
        LinkType::Dummy => "dummy",
    }
}

#[cfg(test)]
mod tests {
    use reconcile_core::definition::ValidationErrors;
    use serde_json::{Value, json};

    use super::{decode, encode};
    use crate::{LinkSpec, LinkType};

    fn rendered(errors: &ValidationErrors) -> Vec<(String, String)> {
        errors
            .iter()
            .map(|error| {
                (
                    error.field.as_str().to_owned(),
                    error.reason.as_str().to_owned(),
                )
            })
            .collect()
    }

    fn decode_err(value: &Value) -> Vec<(String, String)> {
        let errors = decode(value).expect_err("invalid spec");

        rendered(&errors)
    }

    #[test]
    fn decodes_full_spec() {
        // ARRANGE
        let value = json!({"type": "dummy", "up": true, "mtu": 1500_u32});

        // ACT
        let decoded = decode(&value).unwrap();

        // ASSERT
        assert_eq!(
            decoded.downcast_ref::<LinkSpec>(),
            Some(&LinkSpec {
                type_: LinkType::Dummy,
                up: true,
                mtu: Some(1500),
            })
        );
    }

    #[test]
    fn decodes_defaults() {
        // ARRANGE
        let value = json!({"type": "dummy"});

        // ACT
        let decoded = decode(&value).unwrap();

        // ASSERT
        assert_eq!(
            decoded.downcast_ref::<LinkSpec>(),
            Some(&LinkSpec {
                type_: LinkType::Dummy,
                up: false,
                mtu: None,
            })
        );
    }

    #[test]
    fn encodes_canonical_object() {
        // ARRANGE
        let with_mtu = LinkSpec {
            type_: LinkType::Dummy,
            up: true,
            mtu: Some(1500),
        };
        let without_mtu = LinkSpec {
            type_: LinkType::Dummy,
            up: false,
            mtu: None,
        };

        // ACT
        let full = encode(&with_mtu).unwrap();
        let minimal = encode(&without_mtu).unwrap();

        // ASSERT
        assert_eq!(full, json!({"type": "dummy", "up": true, "mtu": 1500_u32}));
        assert_eq!(minimal, json!({"type": "dummy", "up": false}));
    }

    #[test]
    fn encode_returns_none_for_wrong_type() {
        // ARRANGE
        let wrong = 0_u32;

        // ACT
        let encoded = encode(&wrong);

        // ASSERT
        assert!(encoded.is_none());
    }

    #[test]
    fn non_object_is_rejected() {
        // ARRANGE
        let value = json!([]);

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(String::from("spec"), String::from("expected an object"))]
        );
    }

    #[test]
    fn missing_type_is_rejected() {
        // ARRANGE
        let value = json!({"up": true});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(String::from("type"), String::from("missing field"))]
        );
    }

    #[test]
    fn non_string_type_is_rejected() {
        // ARRANGE
        let value = json!({"type": 1_i32});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(String::from("type"), String::from("expected a string"))]
        );
    }

    #[test]
    fn unsupported_type_is_rejected() {
        // ARRANGE
        let value = json!({"type": "ethernet"});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(String::from("type"), String::from("unsupported type"))]
        );
    }

    #[test]
    fn invalid_mtu_range_is_rejected() {
        // ARRANGE
        let value = json!({"type": "dummy", "mtu": 100_u32});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(String::from("mtu"), String::from("OutOfRange"))]
        );
    }

    #[test]
    fn null_and_non_integer_mtus_are_rejected() {
        // ARRANGE
        let null = json!({"type": "dummy", "mtu": null});
        let negative = json!({"type": "dummy", "mtu": -1_i32});
        let oversized = json!({"type": "dummy", "mtu": 0x1_0000_0000_u64});

        // ACT
        let null_errors = decode_err(&null);
        let negative_errors = decode_err(&negative);
        let oversized_errors = decode_err(&oversized);

        // ASSERT
        assert_eq!(
            null_errors,
            vec![(String::from("mtu"), String::from("expected an integer"))]
        );
        assert_eq!(
            negative_errors,
            vec![(String::from("mtu"), String::from("out of range"))]
        );
        assert_eq!(
            oversized_errors,
            vec![(String::from("mtu"), String::from("out of range"))]
        );
    }

    #[test]
    fn wrong_field_types_and_unknown_fields_are_collected() {
        // ARRANGE
        let value = json!({"type": "dummy", "up": "yes", "extra": true});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![
                (String::from("extra"), String::from("unknown field")),
                (String::from("up"), String::from("expected a boolean")),
            ]
        );
    }
}
