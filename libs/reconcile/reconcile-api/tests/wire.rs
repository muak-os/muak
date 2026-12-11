//! JSON wire type tests.

#[cfg(test)]
mod tests {
    use reconcile_api::wire::{
        ApiErrorJson, ApplyResultJson, DocumentJson, KeyJson, OwnerRefJson, PreconditionJson,
        ResourceJson, StatusUpdateJson, VersionJson, WatchEventJson,
    };
    use reconcile_core::key::{DEFAULT_NAMESPACE, Key, Kind, Name};
    use reconcile_core::meta::{ResourceVersion, Uid};
    use reconcile_store::store::{ApplyResult, Precondition};
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    fn round_trip<T: Serialize + DeserializeOwned>(value: &T) -> T {
        serde_json::from_str(&serde_json::to_string(value).unwrap()).unwrap()
    }

    fn serialize<T: Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap()
    }

    fn sample_resource() -> ResourceJson {
        ResourceJson {
            api_version: String::from("muak.dev/v1"),
            namespace: String::from("default"),
            kind: String::from("Test"),
            name: String::from("a"),
            uid: 1,
            generation: 1,
            resource_version: 2,
            observed_generation: 1,
            deletion_timestamp: None,
            finalizers: vec![String::from("muak.dev/test")],
            owner_refs: vec![OwnerRefJson {
                uid: 1,
                kind: String::from("Test"),
                name: String::from("parent"),
            }],
            created_at: 10,
            updated_at: 20,
            spec: json!({ "value": 7_u32 }),
            status: json!({ "ready": true }),
        }
    }

    #[test]
    fn document_round_trips() {
        // ARRANGE
        let document = DocumentJson {
            api_version: String::from("muak.dev/v1"),
            kind: String::from("Test"),
            name: String::from("a"),
            spec: json!({ "value": 7_u32 }),
        };

        // ACT
        let decoded = round_trip(&document);

        // ASSERT
        assert_eq!(decoded, document);
    }

    #[test]
    fn resource_round_trips() {
        // ARRANGE
        let resource = sample_resource();

        // ACT
        let decoded = round_trip(&resource);

        // ASSERT
        assert_eq!(decoded, resource);
    }

    #[test]
    fn watch_events_round_trip() {
        // ARRANGE
        let resource = sample_resource();
        let events = [
            WatchEventJson::Added {
                resource: Box::new(resource.clone()),
            },
            WatchEventJson::Modified {
                old: Box::new(resource.clone()),
                new: Box::new(resource.clone()),
            },
            WatchEventJson::Deleted {
                resource: Box::new(resource),
            },
            WatchEventJson::Bookmark { version: 3 },
            WatchEventJson::Resync,
        ];

        // ACT
        let decoded: Vec<WatchEventJson> = events.iter().map(round_trip).collect();

        // ASSERT
        assert_eq!(decoded, events);
    }

    #[test]
    fn added_event_serializes_with_a_tagged_type_and_resource() {
        // ARRANGE
        let event = WatchEventJson::Added {
            resource: Box::new(sample_resource()),
        };

        // ACT
        let value = serialize(&event);

        // ASSERT
        assert_eq!(value.get("type"), Some(&json!("added")));
        assert!(value.get("resource").is_some());
    }

    #[test]
    fn api_error_round_trips() {
        // ARRANGE
        let error = ApiErrorJson {
            code: String::from("invalid"),
            message: String::from("value: Zero"),
            field: Some(String::from("value")),
            reason: Some(String::from("Zero")),
        };

        // ACT
        let decoded = round_trip(&error);

        // ASSERT
        assert_eq!(decoded, error);
    }

    #[test]
    fn api_error_omits_absent_field_and_reason() {
        // ARRANGE
        let error = ApiErrorJson {
            code: String::from("not-found"),
            message: String::from("resource not found"),
            field: None,
            reason: None,
        };

        // ACT
        let value = serialize(&error);

        // ASSERT
        assert_eq!(
            value,
            json!({ "code": "not-found", "message": "resource not found" })
        );
        assert!(value.get("field").is_none());
        assert!(value.get("reason").is_none());
    }

    #[test]
    fn status_update_round_trips() {
        // ARRANGE
        let update = StatusUpdateJson {
            observed_generation: 2,
            status: json!({ "ready": true }),
        };

        // ACT
        let decoded = round_trip(&update);

        // ASSERT
        assert_eq!(decoded, update);
    }

    #[test]
    fn version_round_trips() {
        // ARRANGE
        let version = VersionJson {
            resource_version: 4,
        };

        // ACT
        let decoded = round_trip(&version);

        // ASSERT
        assert_eq!(decoded, version);
        assert_eq!(serialize(&version), json!({ "resource_version": 4_u64 }));
    }

    #[test]
    fn precondition_converts_and_round_trips() {
        // ARRANGE
        let precondition = Precondition {
            uid: Some(Uid::new(1)),
            resource_version: Some(ResourceVersion::new(2)),
        };

        // ACT
        let json = PreconditionJson::from(precondition);
        let decoded = round_trip(&json);
        let converted = Precondition::from(decoded);

        // ASSERT
        assert_eq!(json.uid, Some(1));
        assert_eq!(json.resource_version, Some(2));
        assert_eq!(converted, precondition);
    }

    #[test]
    fn apply_result_converts_and_round_trips() {
        // ARRANGE
        let key = Key::new(
            DEFAULT_NAMESPACE,
            Kind::new("Test"),
            Name::new("a").unwrap(),
        );
        let result = ApplyResult {
            created: vec![key],
            updated: Vec::new(),
            deleted: Vec::new(),
            generation: 3,
        };

        // ACT
        let json = ApplyResultJson::from(result);
        let decoded = round_trip(&json);

        // ASSERT
        assert_eq!(
            json.created,
            vec![KeyJson {
                namespace: String::from("default"),
                kind: String::from("Test"),
                name: String::from("a"),
            }]
        );
        assert_eq!(json.resource_version, 3);
        assert_eq!(decoded, json);
    }
}
