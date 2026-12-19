//! Shared JSON object projection of resources.

use serde_json::{Map, Value};

use crate::meta::{Resource, ResourceKey};

/// Builds the common JSON object of a resource, omitting absent deletion and status fields.
#[must_use = "the object must be serialized"]
pub fn resource(key: &ResourceKey, resource: &Resource) -> Map<String, Value> {
    let meta = &resource.meta;
    let mut object = Map::new();
    object.insert(
        String::from("api_version"),
        Value::String(key.api_version.clone()),
    );
    object.insert(String::from("kind"), Value::String(key.kind.clone()));
    object.insert(
        String::from("name"),
        Value::String(String::from(key.name.as_str())),
    );
    object.insert(String::from("uid"), Value::from(meta.uid.get()));
    object.insert(
        String::from("generation"),
        Value::from(meta.generation.get()),
    );
    object.insert(
        String::from("resource_version"),
        Value::from(meta.resource_version.get()),
    );
    object.insert(
        String::from("observed_generation"),
        Value::from(meta.observed_generation.get()),
    );
    if let Some(timestamp) = meta.deletion_timestamp {
        object.insert(
            String::from("deletion_timestamp"),
            Value::from(timestamp.get()),
        );
    }
    object.insert(
        String::from("finalizers"),
        Value::Array(
            meta.finalizers
                .iter()
                .map(|finalizer| Value::String(finalizer.clone()))
                .collect(),
        ),
    );
    object.insert(
        String::from("created_at"),
        Value::from(meta.created_at.get()),
    );
    object.insert(
        String::from("updated_at"),
        Value::from(meta.updated_at.get()),
    );
    object.insert(String::from("spec"), resource.spec.clone());
    if let Some(status) = resource.status.as_ref() {
        object.insert(String::from("status"), status.clone());
    }

    object
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::resource;
    use crate::meta::{Generation, Meta, Resource, ResourceKey, ResourceVersion, Timestamp, Uid};
    use crate::name::Name;

    #[test]
    fn builds_object_with_optional_fields_present() {
        // ARRANGE
        let key = ResourceKey::new(
            "network.reconcile.dev/v1alpha1",
            "Link",
            Name::new("link0").unwrap(),
        );
        let mut meta = Meta::new(Uid::new(7), Timestamp::new(10));
        meta.generation = Generation::new(2);
        meta.resource_version = ResourceVersion::new(5);
        meta.observed_generation = Generation::new(1);
        meta.deletion_timestamp = Some(Timestamp::new(20));
        meta.finalizers = vec![String::from("reconcile.dev/link")];
        meta.updated_at = Timestamp::new(30);
        let stored = Resource::new(meta, json!({"type": "dummy"}), Some(json!({"ready": true})));

        // ACT
        let object = resource(&key, &stored);

        // ASSERT
        assert_eq!(object["api_version"], "network.reconcile.dev/v1alpha1");
        assert_eq!(object["kind"], "Link");
        assert_eq!(object["name"], "link0");
        assert_eq!(object["uid"], json!(7_u64));
        assert_eq!(object["generation"], json!(2_u64));
        assert_eq!(object["resource_version"], json!(5_u64));
        assert_eq!(object["observed_generation"], json!(1_u64));
        assert_eq!(object["deletion_timestamp"], json!(20_u64));
        assert_eq!(object["finalizers"], json!(["reconcile.dev/link"]));
        assert_eq!(object["created_at"], json!(10_u64));
        assert_eq!(object["updated_at"], json!(30_u64));
        assert_eq!(object["spec"], json!({"type": "dummy"}));
        assert_eq!(object["status"], json!({"ready": true}));
    }

    #[test]
    fn omits_absent_deletion_timestamp_and_status() {
        // ARRANGE
        let key = ResourceKey::new(
            "network.reconcile.dev/v1alpha1",
            "Link",
            Name::new("link0").unwrap(),
        );
        let stored = Resource::new(Meta::new(Uid::new(1), Timestamp::new(5)), json!({}), None);

        // ACT
        let object = resource(&key, &stored);

        // ASSERT
        assert!(!object.contains_key("deletion_timestamp"));
        assert!(!object.contains_key("status"));
        assert_eq!(object["spec"], json!({}));
    }
}
