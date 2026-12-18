//! TOML value conversion and document parsing or encoding.

use serde_json::{Map, Number, Value};

use crate::failure::CodecError;

/// Converts a parsed TOML value into a JSON value.
///
/// # Errors
///
/// Returns [`CodecError`] when the value contains a datetime or non-finite float.
pub fn to_value(value: toml::Value) -> Result<Value, CodecError> {
    to_json(value, "")
}

/// Converts a JSON value into a TOML value.
///
/// # Errors
///
/// Returns [`CodecError`] for null values, non-finite floats, or unsigned integers
/// above [`i64::MAX`].
pub fn from_value(value: &Value) -> Result<toml::Value, CodecError> {
    to_toml(value, "")
}

/// Parses a TOML document into a JSON value.
///
/// # Errors
///
/// Returns [`CodecError`] for malformed TOML or unsupported TOML values.
pub fn parse_value(source: &str) -> Result<Value, CodecError> {
    let parsed: toml::Value =
        toml::from_str(source).map_err(|error| CodecError::new("", error.to_string()))?;

    to_json(parsed, "")
}

/// Encodes a JSON value as a TOML document.
///
/// # Errors
///
/// Returns [`CodecError`] when the value contains values TOML cannot represent.
pub fn encode_value(value: &Value) -> Result<String, CodecError> {
    let converted = to_toml(value, "")?;

    toml::to_string_pretty(&converted)
        .map_err(|error| CodecError::at("", format!("failed to encode TOML: {error}")))
}

fn to_json(value: toml::Value, path: &str) -> Result<Value, CodecError> {
    match value {
        toml::Value::String(text) => Ok(Value::String(text)),
        toml::Value::Integer(number) => Ok(Value::Number(Number::from(number))),
        toml::Value::Float(number) => Number::from_f64(number)
            .map(Value::Number)
            .ok_or_else(|| CodecError::at(path, "non-finite floats are not supported")),
        toml::Value::Boolean(flag) => Ok(Value::Bool(flag)),
        toml::Value::Datetime(_) => Err(CodecError::at(
            path,
            "TOML datetime values are not supported",
        )),
        toml::Value::Array(items) => {
            let mut values = Vec::with_capacity(items.len());
            for (index, item) in items.into_iter().enumerate() {
                let child = index_path(path, index);
                values.push(to_json(item, &child)?);
            }

            Ok(Value::Array(values))
        }
        toml::Value::Table(table) => {
            let mut object = Map::new();
            for (key, item) in table {
                let child = key_path(path, &key);
                object.insert(key, to_json(item, &child)?);
            }

            Ok(Value::Object(object))
        }
    }
}

fn to_toml(value: &Value, path: &str) -> Result<toml::Value, CodecError> {
    match *value {
        Value::Null => Err(CodecError::at(
            path,
            "null values cannot be encoded in TOML",
        )),
        Value::Bool(flag) => Ok(toml::Value::Boolean(flag)),
        Value::Number(ref number) => to_toml_number(number, path),
        Value::String(ref text) => Ok(toml::Value::String(text.clone())),
        Value::Array(ref items) => {
            let mut values = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let child = index_path(path, index);
                values.push(to_toml(item, &child)?);
            }

            Ok(toml::Value::Array(values))
        }
        Value::Object(ref object) => {
            let mut table = toml::Table::new();
            for (key, item) in object {
                let child = key_path(path, key);
                table.insert(key.clone(), to_toml(item, &child)?);
            }

            Ok(toml::Value::Table(table))
        }
    }
}

fn to_toml_number(number: &Number, path: &str) -> Result<toml::Value, CodecError> {
    if let Some(signed) = number.as_i64() {
        return Ok(toml::Value::Integer(signed));
    }
    if let Some(unsigned) = number.as_u64() {
        let signed = i64::try_from(unsigned).map_err(|_error| {
            CodecError::at(
                path,
                format!("unsigned integer `{unsigned}` exceeds the TOML integer range"),
            )
        })?;

        return Ok(toml::Value::Integer(signed));
    }
    if let Some(float) = number.as_f64() {
        if float.is_finite() {
            return Ok(toml::Value::Float(float));
        }
        return Err(CodecError::at(path, "non-finite floats are not supported"));
    }

    Err(CodecError::at(path, "number cannot be encoded in TOML"))
}

fn key_path(base: &str, key: &str) -> String {
    if base.is_empty() {
        String::from(key)
    } else {
        format!("{base}.{key}")
    }
}

fn index_path(base: &str, index: usize) -> String {
    if base.is_empty() {
        format!("[{index}]")
    } else {
        format!("{base}[{index}]")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Number, Value, json};

    use super::{encode_value, from_value, parse_value, to_value};

    fn object(entries: &[(&str, Value)]) -> Value {
        let mut map = Map::new();
        for entry in entries {
            map.insert(String::from(entry.0), entry.1.clone());
        }

        Value::Object(map)
    }

    #[test]
    fn parses_scalars_arrays_and_tables_into_json_values() {
        // ARRANGE
        let source = r#"
title = "hello"
enabled = true
positive = 42
negative = -7
ratio = 1.5
names = ["a", "b"]
[[items]]
name = "one"
"#;

        // ACT
        let value = parse_value(source).unwrap();

        // ASSERT
        assert_eq!(value.get("title").and_then(Value::as_str), Some("hello"));
        assert_eq!(value.get("enabled").and_then(Value::as_bool), Some(true));
        assert_eq!(value.get("positive").and_then(Value::as_i64), Some(42));
        assert_eq!(value.get("negative").and_then(Value::as_i64), Some(-7));
        assert_eq!(value.get("ratio").and_then(Value::as_f64), Some(1.5_f64));
        assert_eq!(
            value.get("names").and_then(Value::as_array).map(Vec::len),
            Some(2)
        );
        assert_eq!(
            value
                .get("items")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(|item| item.get("name"))
                .and_then(Value::as_str),
            Some("one")
        );
    }

    #[test]
    fn table_keys_are_sorted_into_btree_order() {
        // ARRANGE
        let source = "zeta = 1\nalpha = 2\nmiddle = 3\n";

        // ACT
        let value = parse_value(source).unwrap();
        let keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();

        // ASSERT
        assert_eq!(keys, vec!["alpha", "middle", "zeta"]);
        assert_eq!(
            value,
            json!({"alpha": 2_i64, "middle": 3_i64, "zeta": 1_i64})
        );
    }

    #[test]
    fn converts_toml_value_and_json_value_directly() {
        // ARRANGE
        let mut table = toml::Table::new();
        table.insert(String::from("value"), toml::Value::Integer(9));
        let toml_value = toml::Value::Table(table);
        let json_value = json!({"value": 9_i64});

        // ACT
        let converted = to_value(toml_value).unwrap();
        let back = from_value(&json_value).unwrap();

        // ASSERT
        assert_eq!(converted, json_value);
        assert_eq!(back.get("value").and_then(toml::Value::as_integer), Some(9));
    }

    #[test]
    fn rejects_datetime_date_and_time_values_with_field_path() {
        // ARRANGE
        let datetime = "created = 1979-05-27T07:32:00Z\n";
        let date = "created = 1979-05-27\n";
        let time = "created = 07:32:00\n";

        // ACT
        let datetime_error = parse_value(datetime).unwrap_err();
        let date_error = parse_value(date).unwrap_err();
        let time_error = parse_value(time).unwrap_err();

        // ASSERT
        assert_eq!(datetime_error.context, "created");
        assert!(datetime_error.message.contains("datetime"));
        assert_eq!(date_error.context, "created");
        assert!(date_error.message.contains("datetime"));
        assert_eq!(time_error.context, "created");
        assert!(time_error.message.contains("datetime"));
    }

    #[test]
    fn rejects_nonfinite_floats_on_parse_and_conversion() {
        // ARRANGE
        let source = "ratio = inf\n";

        // ACT
        let parsed = parse_value(source).unwrap_err();
        let nan = to_value(toml::Value::Float(f64::NAN)).unwrap_err();
        let infinite = to_value(toml::Value::Float(f64::NEG_INFINITY)).unwrap_err();

        // ASSERT
        assert_eq!(parsed.context, "ratio");
        assert!(parsed.message.contains("non-finite"));
        assert!(nan.message.contains("non-finite"));
        assert!(infinite.message.contains("non-finite"));
    }

    #[test]
    fn rejects_null_and_out_of_range_unsigned_on_encode() {
        // ARRANGE
        let null_value = json!({"missing": null});
        let unsigned_value = json!({"big": Number::from(u64::MAX)});
        let representable = json!({"ok": Number::from(7_u64)});

        // ACT
        let null_error = encode_value(&null_value).unwrap_err();
        let root_null = encode_value(&Value::Null).unwrap_err();
        let unsigned_error = encode_value(&unsigned_value).unwrap_err();
        let encoded = encode_value(&representable).unwrap();

        // ASSERT
        assert_eq!(null_error.context, "missing");
        assert!(null_error.message.contains("null"));
        assert!(root_null.message.contains("null"));
        assert_eq!(unsigned_error.context, "big");
        assert!(unsigned_error.message.contains("exceeds"));
        assert_eq!(parse_value(&encoded).unwrap(), representable);
    }

    #[test]
    fn enforces_i64_boundaries_for_json_integers() {
        // ARRANGE
        let max_signed = i64::MAX;
        let min_signed = i64::MIN;
        let max_unsigned = u64::try_from(max_signed).unwrap();
        let signed_value = json!({"max": max_signed});
        let minimum_value = json!({"min": min_signed});
        let unsigned_value = json!({"max": Number::from(max_unsigned)});
        let over_max = json!({"over": Number::from(max_unsigned + 1)});

        // ACT
        let encoded_signed = encode_value(&signed_value).unwrap();
        let parsed_signed = parse_value(&encoded_signed).unwrap();
        let encoded_minimum = encode_value(&minimum_value).unwrap();
        let parsed_minimum = parse_value(&encoded_minimum).unwrap();
        let encoded_unsigned = encode_value(&unsigned_value).unwrap();
        let parsed_unsigned = parse_value(&encoded_unsigned).unwrap();
        let over_error = encode_value(&over_max).unwrap_err();

        // ASSERT
        assert_eq!(parsed_signed, signed_value);
        assert_eq!(
            parsed_signed.get("max").and_then(Value::as_i64),
            Some(i64::MAX)
        );
        assert_eq!(parsed_minimum, minimum_value);
        assert_eq!(
            parsed_minimum.get("min").and_then(Value::as_i64),
            Some(i64::MIN)
        );
        assert_eq!(parsed_unsigned, unsigned_value);
        assert_eq!(over_error.context, "over");
        assert!(over_error.message.contains("exceeds"));
        assert!(over_error.message.contains("TOML integer range"));
    }

    #[test]
    fn encodes_nested_arrays_and_tables_round_trip() {
        // ARRANGE
        let value = json!({
            "name": "demo",
            "nested": {
                "flags": [true, false],
                "ratio": 2.5_f64,
            },
        });

        // ACT
        let encoded = encode_value(&value).unwrap();
        let parsed = parse_value(&encoded).unwrap();

        // ASSERT
        assert_eq!(parsed, value);
        assert!(encoded.contains("ratio = 2.5"));
    }

    #[test]
    fn malformed_toml_reports_line_and_column() {
        // ARRANGE
        let source = "broken = \n";

        // ACT
        let error = parse_value(source).unwrap_err();
        let rendered = format!("{error}");

        // ASSERT
        assert!(rendered.contains("TOML parse error"));
        assert!(rendered.contains("line 1"));
        assert!(rendered.contains("column"));
    }

    #[test]
    fn encodes_empty_object_as_empty_document() {
        // ARRANGE
        let empty = object(&[]);

        // ACT
        let encoded = encode_value(&empty).unwrap();
        let parsed = parse_value(&encoded).unwrap();

        // ASSERT
        assert_eq!(parsed, empty);
    }
}
