//! Generic wire resource parsing and metadata accessors.

use serde_json::{Map, Value};

use crate::failure::RuntimeError;
use crate::wire::identity::{Precondition, ResourceKey};

/// Parsed wire resource wrapping the raw JSON object.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    value: Value,
}

impl Resource {
    /// Parses a wire resource and validates the fields runtime loops depend on.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::Decode`] when required metadata fields are missing or malformed.
    pub fn parse(value: Value) -> Result<Self, RuntimeError> {
        let Some(object) = value.as_object() else {
            return Err(RuntimeError::decode("resource must be a JSON object"));
        };
        required_str(object, "api_version")?;
        required_str(object, "kind")?;
        required_str(object, "name")?;
        required_u64(object, "uid")?;
        required_u64(object, "generation")?;
        required_u64(object, "resource_version")?;
        required_u64(object, "observed_generation")?;
        optional_u64(object, "deletion_timestamp")?;
        validate_finalizers(object)?;
        let spec_valid = object.get("spec").is_some_and(Value::is_object);
        if !spec_valid {
            return Err(RuntimeError::decode(
                "resource field `spec` must be an object",
            ));
        }
        validate_status(object)?;
        optional_u64(object, "created_at")?;
        optional_u64(object, "updated_at")?;

        Ok(Self { value })
    }

    /// Returns the raw wire JSON value.
    #[must_use = "returns the raw wire value"]
    pub const fn value(&self) -> &Value {
        &self.value
    }

    /// Consumes the parsed resource and returns the raw wire value.
    #[must_use = "returns the raw wire value"]
    pub fn into_value(self) -> Value {
        self.value
    }

    /// Returns the resource identity key.
    #[must_use = "returns the resource key"]
    pub fn key(&self) -> ResourceKey {
        ResourceKey {
            api_version: self.api_version().to_owned(),
            kind: self.kind().to_owned(),
            name: self.name().to_owned(),
        }
    }

    /// Returns the resource API version.
    #[must_use = "returns the API version"]
    pub fn api_version(&self) -> &str {
        string_at(&self.value, "api_version")
    }

    /// Returns the resource kind.
    #[must_use = "returns the kind"]
    pub fn kind(&self) -> &str {
        string_at(&self.value, "kind")
    }

    /// Returns the resource name.
    #[must_use = "returns the name"]
    pub fn name(&self) -> &str {
        string_at(&self.value, "name")
    }

    /// Returns the resource UID.
    #[must_use = "returns the UID"]
    pub fn uid(&self) -> u64 {
        u64_at(&self.value, "uid")
    }

    /// Returns the spec generation.
    #[must_use = "returns the generation"]
    pub fn generation(&self) -> u64 {
        u64_at(&self.value, "generation")
    }

    /// Returns the resource version precondition token.
    #[must_use = "returns the resource version"]
    pub fn resource_version(&self) -> u64 {
        u64_at(&self.value, "resource_version")
    }

    /// Returns the observed spec generation.
    #[must_use = "returns the observed generation"]
    pub fn observed_generation(&self) -> u64 {
        u64_at(&self.value, "observed_generation")
    }

    /// Returns the UID and resource version preconditions for writes.
    #[must_use = "returns write preconditions"]
    pub fn precondition(&self) -> Precondition {
        Precondition {
            uid: self.uid(),
            resource_version: self.resource_version(),
        }
    }

    /// Returns the deletion timestamp when deletion has started.
    #[must_use = "returns the deletion timestamp"]
    pub fn deletion_timestamp(&self) -> Option<u64> {
        self.value.get("deletion_timestamp").and_then(Value::as_u64)
    }

    /// Returns whether deletion has started for this resource.
    #[must_use = "checks deletion state"]
    pub fn is_deleting(&self) -> bool {
        self.deletion_timestamp().is_some()
    }

    /// Returns the finalizer strings in wire order.
    #[must_use = "returns the finalizer list"]
    pub fn finalizers(&self) -> Vec<&str> {
        let Some(items) = self.value.get("finalizers").and_then(Value::as_array) else {
            return Vec::new();
        };

        items.iter().filter_map(Value::as_str).collect()
    }

    /// Returns whether the given finalizer is present.
    #[must_use = "checks finalizer presence"]
    pub fn has_finalizer(&self, finalizer: &str) -> bool {
        self.finalizers().contains(&finalizer)
    }

    /// Returns the resource spec JSON object.
    #[must_use = "returns the spec object"]
    pub fn spec(&self) -> &Value {
        match self.value.get("spec") {
            Some(value) => value,
            None => &Value::Null,
        }
    }

    /// Returns the resource status JSON object when present.
    #[must_use = "returns the status object"]
    pub fn status(&self) -> Option<&Value> {
        self.value.get("status").filter(|value| value.is_object())
    }

    /// Returns the creation timestamp when present.
    #[must_use = "returns the creation timestamp"]
    pub fn created_at(&self) -> Option<u64> {
        self.value.get("created_at").and_then(Value::as_u64)
    }

    /// Returns the last update timestamp when present.
    #[must_use = "returns the update timestamp"]
    pub fn updated_at(&self) -> Option<u64> {
        self.value.get("updated_at").and_then(Value::as_u64)
    }
}

fn required_str(object: &Map<String, Value>, field: &str) -> Result<(), RuntimeError> {
    if object.get(field).and_then(Value::as_str).is_some() {
        return Ok(());
    }

    Err(RuntimeError::decode(format!(
        "resource missing string field `{field}`"
    )))
}

fn required_u64(object: &Map<String, Value>, field: &str) -> Result<(), RuntimeError> {
    if object.get(field).and_then(Value::as_u64).is_some() {
        return Ok(());
    }

    Err(RuntimeError::decode(format!(
        "resource missing integer field `{field}`"
    )))
}

fn optional_u64(object: &Map<String, Value>, field: &str) -> Result<(), RuntimeError> {
    let Some(value) = object.get(field) else {
        return Ok(());
    };
    if value.is_null() || value.as_u64().is_some() {
        return Ok(());
    }

    Err(RuntimeError::decode(format!(
        "resource field `{field}` must be an integer or null"
    )))
}

fn validate_finalizers(object: &Map<String, Value>) -> Result<(), RuntimeError> {
    let Some(array) = object.get("finalizers").and_then(Value::as_array) else {
        return Err(RuntimeError::decode(
            "resource missing array field `finalizers`",
        ));
    };
    if array.iter().any(|value| value.as_str().is_none()) {
        return Err(RuntimeError::decode(
            "resource field `finalizers` must contain only strings",
        ));
    }

    Ok(())
}

fn validate_status(object: &Map<String, Value>) -> Result<(), RuntimeError> {
    let Some(status) = object.get("status") else {
        return Ok(());
    };
    if status.is_null() || status.is_object() {
        return Ok(());
    }

    Err(RuntimeError::decode(
        "resource field `status` must be an object",
    ))
}

fn string_at<'a>(value: &'a Value, field: &str) -> &'a str {
    value.get(field).and_then(Value::as_str).unwrap_or_default()
}

fn u64_at(value: &Value, field: &str) -> u64 {
    value.get(field).and_then(Value::as_u64).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::Resource;
    use crate::failure::RuntimeError;

    fn resource_value() -> Value {
        json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": "one",
            "uid": 9_u64,
            "generation": 3_u64,
            "resource_version": 12_u64,
            "observed_generation": 2_u64,
            "deletion_timestamp": 44_u64,
            "finalizers": ["f.test/a", "f.test/b"],
            "created_at": 1_u64,
            "updated_at": 5_u64,
            "spec": {"size": 2_u64},
            "status": {"ready": true}
        })
    }

    #[test]
    fn parses_metadata_and_accessors() {
        // ARRANGE
        let value = resource_value();

        // ACT
        let resource = Resource::parse(value.clone()).unwrap();

        // ASSERT
        assert_eq!(resource.key().api_version, "example.test/v1");
        assert_eq!(resource.key().kind, "Widget");
        assert_eq!(resource.key().name, "one");
        assert_eq!(resource.uid(), 9);
        assert_eq!(resource.generation(), 3);
        assert_eq!(resource.resource_version(), 12);
        assert_eq!(resource.observed_generation(), 2);
        assert_eq!(resource.deletion_timestamp(), Some(44));
        assert!(resource.is_deleting());
        assert_eq!(resource.finalizers(), vec!["f.test/a", "f.test/b"]);
        assert!(resource.has_finalizer("f.test/b"));
        assert!(!resource.has_finalizer("f.test/c"));
        assert_eq!(resource.precondition().uid, 9);
        assert_eq!(resource.precondition().resource_version, 12);
        assert_eq!(resource.spec(), &json!({"size": 2_u64}));
        assert_eq!(resource.status(), Some(&json!({"ready": true})));
        assert_eq!(resource.created_at(), Some(1));
        assert_eq!(resource.updated_at(), Some(5));
        assert_eq!(resource.value(), &value);
        assert_eq!(resource.into_value(), value);
    }

    #[test]
    fn missing_status_and_deletion_are_allowed() {
        // ARRANGE
        let value = json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": "one",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {}
        });

        // ACT
        let resource = Resource::parse(value).unwrap();

        // ASSERT
        assert_eq!(resource.deletion_timestamp(), None);
        assert!(!resource.is_deleting());
        assert_eq!(resource.status(), None);
        assert_eq!(resource.created_at(), None);
        assert_eq!(resource.updated_at(), None);
    }

    #[test]
    fn rejects_missing_and_malformed_fields_with_clear_errors() {
        // ARRANGE
        let mut missing = resource_value();
        missing.as_object_mut().unwrap().remove("uid");
        let mut bad_finalizers = resource_value();
        bad_finalizers["finalizers"] = json!([1_u64]);
        let mut bad_deletion = resource_value();
        bad_deletion["deletion_timestamp"] = json!("soon");
        let mut bad_status = resource_value();
        bad_status["status"] = json!(true);
        let not_object = json!([]);

        // ACT
        let missing_error = Resource::parse(missing).unwrap_err();
        let finalizer_error = Resource::parse(bad_finalizers).unwrap_err();
        let deletion_error = Resource::parse(bad_deletion).unwrap_err();
        let status_error = Resource::parse(bad_status).unwrap_err();
        let object_error = Resource::parse(not_object).unwrap_err();

        // ASSERT
        assert!(matches!(&missing_error, RuntimeError::Decode(message) if message.contains("uid")));
        assert!(
            matches!(&finalizer_error, RuntimeError::Decode(message) if message.contains("finalizers"))
        );
        assert!(
            matches!(&deletion_error, RuntimeError::Decode(message) if message.contains("deletion_timestamp"))
        );
        assert!(
            matches!(&status_error, RuntimeError::Decode(message) if message.contains("status"))
        );
        assert!(object_error.to_string().contains("JSON object"));
    }
}
