//! Service handler tests for catalog, reads, writes, limits and configuration.

pub mod common;

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use reconcile_api::api::{Api, Limits, ListQuery, WatchFeed, WatchPolicy, monotonic_now};
    use reconcile_api::errors::ApiError;
    use reconcile_core::meta::{ResourceVersion, Uid};
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::Precondition;
    use serde_json::{Value, json};

    use super::common::{API_VERSION_STR, api, apply_body, document, later_clock, status_body};

    fn bad_message(error: ApiError) -> String {
        let ApiError::BadRequest { message } = error else {
            panic!("expected a bad request error, got {error:?}");
        };

        message
    }

    fn invalid_parts(error: ApiError) -> (Option<String>, Vec<(String, String)>) {
        let ApiError::Invalid { document, errors } = error else {
            panic!("expected an invalid error, got {error:?}");
        };
        let entries = errors
            .iter()
            .map(|error| {
                (
                    error.field.as_str().to_owned(),
                    error.reason.as_str().to_owned(),
                )
            })
            .collect();

        (document, entries)
    }

    fn item_names(list: &Value) -> Vec<String> {
        list.get("items")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|item| item.get("name").and_then(Value::as_str).unwrap().to_owned())
            .collect()
    }

    fn expected_entries(entries: &[(&str, &str)]) -> Vec<(String, String)> {
        entries
            .iter()
            .map(|entry| (entry.0.to_owned(), entry.1.to_owned()))
            .collect()
    }

    #[test]
    fn catalog_lists_kinds_in_registry_order_with_print_columns() {
        // ARRANGE
        let api = api();

        // ACT
        let catalog = api.catalog();

        // ASSERT
        assert_eq!(
            catalog,
            json!({
                "kinds": [
                    {
                        "api_version": "muak.dev/v1",
                        "kind": "Test",
                        "plural": "tests",
                        "singular": "test",
                        "short_names": ["ts"],
                        "status": true,
                        "deprecated": false,
                        "print_columns": ["READY", "VALUE", "LABEL"],
                    },
                    {
                        "api_version": "muak.dev/v1",
                        "kind": "NoStatus",
                        "plural": "nostatuses",
                        "singular": "nostatus",
                        "short_names": [],
                        "status": false,
                        "deprecated": false,
                        "print_columns": [],
                    },
                    {
                        "api_version": "muak.dev/v1",
                        "kind": "Pair",
                        "plural": "pairs",
                        "singular": "pair",
                        "short_names": ["pr"],
                        "status": false,
                        "deprecated": false,
                        "print_columns": [],
                    },
                ],
            })
        );
    }

    #[test]
    fn apply_creates_across_kinds_and_get_returns_resource_json() {
        // ARRANGE
        let api = api();
        let body = apply_body(&[
            document(API_VERSION_STR, "Test", "first", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Pair", "second", json!({ "value": 2_u64 })),
        ]);

        // ACT
        let result = api.apply(&body).unwrap();
        let resource = api.get(API_VERSION_STR, "tests", "first", false).unwrap();
        let pair = api.get(API_VERSION_STR, "pr", "second", false).unwrap();

        // ASSERT
        assert_eq!(
            result,
            json!({
                "created": [
                    { "api_version": "muak.dev/v1", "kind": "Test", "name": "first" },
                    { "api_version": "muak.dev/v1", "kind": "Pair", "name": "second" },
                ],
                "updated": [],
                "deleted": [],
                "resource_version": 2_u64,
            })
        );
        assert_eq!(
            resource,
            json!({
                "api_version": "muak.dev/v1",
                "kind": "Test",
                "name": "first",
                "uid": 1_u64,
                "generation": 1_u64,
                "resource_version": 1_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": null,
                "finalizers": [],
                "owner_refs": [],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": { "value": 1_u64 },
                "status": { "ready": false },
            })
        );
        assert_eq!(
            pair,
            json!({
                "api_version": "muak.dev/v1",
                "kind": "Pair",
                "name": "second",
                "uid": 2_u64,
                "generation": 1_u64,
                "resource_version": 2_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": null,
                "finalizers": [],
                "owner_refs": [],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": { "value": 2_u64 },
            })
        );
        assert!(pair.get("status").is_none());
    }

    #[test]
    fn apply_identical_spec_is_a_no_op_and_a_changed_spec_updates() {
        // ARRANGE
        let api = api();
        let created = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]);
        api.apply(&created).unwrap();
        let changed = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 2_u64 }),
        )]);

        // ACT
        let repeated = api.apply(&created).unwrap();
        let updated = api.apply(&changed).unwrap();
        let resource = api.get(API_VERSION_STR, "tests", "first", false).unwrap();

        // ASSERT
        assert_eq!(
            repeated,
            json!({
                "created": [],
                "updated": [],
                "deleted": [],
                "resource_version": 1_u64,
            })
        );
        assert_eq!(
            updated,
            json!({
                "created": [],
                "updated": [
                    { "api_version": "muak.dev/v1", "kind": "Test", "name": "first" },
                ],
                "deleted": [],
                "resource_version": 2_u64,
            })
        );
        assert_eq!(resource.get("generation"), Some(&json!(2_u64)));
        assert_eq!(resource.get("resource_version"), Some(&json!(2_u64)));
        assert_eq!(resource.get("spec"), Some(&json!({ "value": 2_u64 })));
    }

    #[test]
    fn apply_reports_every_store_validation_error() {
        // ARRANGE
        let api = api();
        let body = apply_body(&[document(
            API_VERSION_STR,
            "Pair",
            "pair",
            json!({ "value": 0_u64 }),
        )]);

        // ACT
        let error = api.apply(&body).unwrap_err();
        let (document, entries) = invalid_parts(error);

        // ASSERT
        assert_eq!(document, None);
        assert_eq!(
            entries,
            expected_entries(&[("value", "Zero"), ("value", "MustBePositive")])
        );
    }

    #[test]
    fn apply_is_atomic_across_kinds_when_a_later_document_is_invalid() {
        // ARRANGE
        let api = api();
        let body = apply_body(&[
            document(API_VERSION_STR, "Test", "first", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Pair", "pair", json!({ "value": 0_u64 })),
        ]);

        // ACT
        let (document, entries) = invalid_parts(api.apply(&body).unwrap_err());
        let listed = api
            .list(API_VERSION_STR, "tests", ListQuery::default())
            .unwrap();

        // ASSERT
        assert_eq!(document, None);
        assert_eq!(
            entries,
            expected_entries(&[("value", "Zero"), ("value", "MustBePositive")])
        );
        assert_eq!(item_names(&listed), Vec::<String>::new());
    }

    #[test]
    fn apply_reports_spec_decode_errors_with_document_identity() {
        // ARRANGE
        let api = api();
        let extra = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64, "extra": true }),
        )]);
        let missing = apply_body(&[document(API_VERSION_STR, "Test", "first", json!({}))]);

        // ACT
        let (document, entries) = invalid_parts(api.apply(&extra).unwrap_err());
        let (missing_document, missing_entries) = invalid_parts(api.apply(&missing).unwrap_err());

        // ASSERT
        assert_eq!(document, Some(String::from("Test first")));
        assert_eq!(entries, expected_entries(&[("extra", "unknown field")]));
        assert_eq!(missing_document, Some(String::from("Test first")));
        assert_eq!(
            missing_entries,
            expected_entries(&[("value", "missing field")])
        );
    }

    #[test]
    fn apply_rejects_malformed_and_mistyped_envelopes() {
        // ARRANGE
        let api = api();
        let long_name = "x".repeat(64);
        let cases: Vec<(Vec<u8>, &str)> = vec![
            (
                br#"{"api_version":"muak.dev/v1"}"#.to_vec(),
                "body must be an array of documents",
            ),
            (
                apply_body(&[json!({
                    "api_version": API_VERSION_STR,
                    "kind": "Test",
                    "name": "first",
                })]),
                "documents[0]: missing field spec",
            ),
            (
                apply_body(&[json!({
                    "api_version": API_VERSION_STR,
                    "kind": "Test",
                    "name": "first",
                    "spec": { "value": 1_u64 },
                    "extra": 1_u64,
                })]),
                "documents[0]: unknown field extra",
            ),
            (
                apply_body(&[json!({
                    "api_version": 7_u64,
                    "kind": "Test",
                    "name": "first",
                    "spec": { "value": 1_u64 },
                })]),
                "documents[0].api_version must be a string",
            ),
            (
                apply_body(&[json!({
                    "api_version": API_VERSION_STR,
                    "kind": "Test",
                    "name": 7_u64,
                    "spec": { "value": 1_u64 },
                })]),
                "documents[0].name must be a string",
            ),
            (
                apply_body(&[json!(7_u64)]),
                "documents[0] must be an object",
            ),
            (
                apply_body(&[document(
                    API_VERSION_STR,
                    "Test",
                    &long_name,
                    json!({ "value": 1_u64 }),
                )]),
                "documents[0].name: name is longer than 63 bytes",
            ),
        ];

        // ACT
        let malformed = bad_message(api.apply(b"not json").unwrap_err());

        // ASSERT
        assert!(malformed.starts_with("malformed JSON: "));
        for (body, expected) in cases {
            // ACT
            let message = bad_message(api.apply(&body).unwrap_err());

            // ASSERT
            assert_eq!(message, expected);
        }
    }

    #[test]
    fn apply_rejects_unknown_kind_and_mismatched_api_version() {
        // ARRANGE
        let api = api();
        let unknown_kind = apply_body(&[document(
            API_VERSION_STR,
            "Ghost",
            "ghost",
            json!({ "value": 1_u64 }),
        )]);
        let wrong_version = apply_body(&[document(
            "muak.dev/v2",
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]);

        // ACT
        let (kind_document, kind_entries) = invalid_parts(api.apply(&unknown_kind).unwrap_err());
        let (version_document, version_entries) =
            invalid_parts(api.apply(&wrong_version).unwrap_err());

        // ASSERT
        assert_eq!(kind_document, None);
        assert_eq!(kind_entries, expected_entries(&[("kind", "UnknownKind")]));
        assert_eq!(version_document, None);
        assert_eq!(
            version_entries,
            expected_entries(&[("api_version", "UnknownApiVersion")])
        );
    }

    #[test]
    fn apply_rejects_duplicate_documents() {
        // ARRANGE
        let api = api();
        let body = apply_body(&[
            document(API_VERSION_STR, "Test", "first", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Test", "first", json!({ "value": 2_u64 })),
        ]);

        // ACT
        let (document, entries) = invalid_parts(api.apply(&body).unwrap_err());
        let listed = api
            .list(API_VERSION_STR, "tests", ListQuery::default())
            .unwrap();

        // ASSERT
        assert_eq!(document, None);
        assert_eq!(entries, expected_entries(&[("name", "Duplicate")]));
        assert_eq!(item_names(&listed), Vec::<String>::new());
    }

    #[test]
    fn apply_and_status_reject_bodies_over_the_configured_limit() {
        // ARRANGE
        let api = api().with_limits(Limits {
            max_body_bytes: 16,
            max_list_limit: 10,
        });
        let body = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]);

        // ACT
        let apply_error = api.apply(&body).unwrap_err();
        let status_error = api
            .update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &status_body(1, json!({ "ready": true })),
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(apply_error, ApiError::RequestTooLarge);
        assert_eq!(status_error, ApiError::RequestTooLarge);
    }

    #[test]
    fn get_resolves_aliases_and_reports_unknown_paths_as_not_found() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let long_name = "x".repeat(64);

        // ACT
        let plural = api.get(API_VERSION_STR, "tests", "first", false).unwrap();
        let singular = api.get(API_VERSION_STR, "test", "first", false).unwrap();
        let short = api.get(API_VERSION_STR, "ts", "first", false).unwrap();
        let missing = api
            .get(API_VERSION_STR, "tests", "missing", false)
            .unwrap_err();
        let unknown_plural = api
            .get(API_VERSION_STR, "ghosts", "first", false)
            .unwrap_err();
        let wrong_version = api.get("muak.dev/v2", "tests", "first", false).unwrap_err();
        let invalid_name = api
            .get(API_VERSION_STR, "tests", &long_name, false)
            .unwrap_err();

        // ASSERT
        assert_eq!(plural, singular);
        assert_eq!(singular, short);
        assert_eq!(missing, ApiError::NotFound);
        assert_eq!(unknown_plural, ApiError::NotFound);
        assert_eq!(wrong_version, ApiError::NotFound);
        assert_eq!(invalid_name, ApiError::NotFound);
    }

    #[test]
    fn list_pages_in_key_order_with_continue_token() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[
            document(API_VERSION_STR, "Test", "b", json!({ "value": 2_u64 })),
            document(API_VERSION_STR, "Test", "a", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Test", "c", json!({ "value": 3_u64 })),
        ]))
        .unwrap();

        // ACT
        let all = api
            .list(API_VERSION_STR, "tests", ListQuery::default())
            .unwrap();
        let first_page = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: Some(2),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap();
        let second_page = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: Some(2),
                    continue_token: Some(String::from("b")),
                    columns: false,
                },
            )
            .unwrap();
        let past_end = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: None,
                    continue_token: Some(String::from("c")),
                    columns: false,
                },
            )
            .unwrap();

        // ASSERT
        assert_eq!(item_names(&all), vec!["a", "b", "c"]);
        assert_eq!(all.get("resource_version"), Some(&json!(3_u64)));
        assert!(all.get("continue").is_none());

        assert_eq!(item_names(&first_page), vec!["a", "b"]);
        assert_eq!(first_page.get("continue"), Some(&json!("b")));
        assert_eq!(first_page.get("resource_version"), Some(&json!(3_u64)));

        assert_eq!(item_names(&second_page), vec!["c"]);
        assert!(second_page.get("continue").is_none());

        assert_eq!(item_names(&past_end), Vec::<String>::new());
        assert!(past_end.get("continue").is_none());
    }

    #[test]
    fn list_rejects_bad_limits_and_continue_tokens() {
        // ARRANGE
        let api = api();
        let long_name = "x".repeat(64);

        // ACT
        let zero_limit = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: Some(0),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();
        let over_limit = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: Some(1_001),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();
        let empty_token = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: None,
                    continue_token: Some(String::new()),
                    columns: false,
                },
            )
            .unwrap_err();
        let long_token = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: None,
                    continue_token: Some(long_name),
                    columns: false,
                },
            )
            .unwrap_err();

        // ASSERT
        assert!(bad_message(zero_limit).contains("limit"));
        assert!(bad_message(over_limit).contains("1000"));
        assert_eq!(bad_message(empty_token), "name is empty");
        assert_eq!(bad_message(long_token), "name is longer than 63 bytes");
    }

    #[test]
    fn columns_render_from_spec_and_status_when_requested() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 7_u64 }),
        )]))
        .unwrap();
        api.update_status(
            API_VERSION_STR,
            "tests",
            "first",
            Precondition::default(),
            &status_body(1, json!({ "ready": true })),
        )
        .unwrap();

        // ACT
        let with_columns = api.get(API_VERSION_STR, "tests", "first", true).unwrap();
        let without_columns = api.get(API_VERSION_STR, "tests", "first", false).unwrap();
        let listed = api
            .list(
                API_VERSION_STR,
                "tests",
                ListQuery {
                    limit: None,
                    continue_token: None,
                    columns: true,
                },
            )
            .unwrap();

        // ASSERT
        assert_eq!(
            with_columns.get("columns"),
            Some(&json!([
                { "name": "READY", "value": true },
                { "name": "VALUE", "value": 7_u64 },
                { "name": "LABEL", "value": "ready" },
            ]))
        );
        assert!(without_columns.get("columns").is_none());
        let item = listed
            .get("items")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .unwrap();
        assert_eq!(
            item.get("columns"),
            Some(&json!([
                { "name": "READY", "value": true },
                { "name": "VALUE", "value": 7_u64 },
                { "name": "LABEL", "value": "ready" },
            ]))
        );
    }

    #[test]
    fn update_status_writes_status_and_returns_the_new_version() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();

        // ACT
        let response = api
            .update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &status_body(1, json!({ "ready": true })),
            )
            .unwrap();
        let resource = api.get(API_VERSION_STR, "tests", "first", false).unwrap();

        // ASSERT
        assert_eq!(response, json!({ "resource_version": 2_u64 }));
        assert_eq!(resource.get("status"), Some(&json!({ "ready": true })));
        assert_eq!(resource.get("observed_generation"), Some(&json!(1_u64)));
        assert_eq!(resource.get("generation"), Some(&json!(1_u64)));
        assert_eq!(resource.get("resource_version"), Some(&json!(2_u64)));
        assert_eq!(resource.get("updated_at"), Some(&json!(5_u64)));
    }

    #[test]
    fn update_status_identical_write_returns_the_stored_version() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let body = status_body(1, json!({ "ready": true }));
        api.update_status(
            API_VERSION_STR,
            "tests",
            "first",
            Precondition::default(),
            &body,
        )
        .unwrap();

        // ACT
        let response = api
            .update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &body,
            )
            .unwrap();
        let resource = api.get(API_VERSION_STR, "tests", "first", false).unwrap();

        // ASSERT
        assert_eq!(response, json!({ "resource_version": 2_u64 }));
        assert_eq!(resource.get("resource_version"), Some(&json!(2_u64)));
    }

    #[test]
    fn update_status_rejects_stale_and_ahead_observed_generations() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        api.update_status(
            API_VERSION_STR,
            "tests",
            "first",
            Precondition::default(),
            &status_body(1, json!({ "ready": true })),
        )
        .unwrap();

        // ACT
        let (stale_document, stale_entries) = invalid_parts(
            api.update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &status_body(0, json!({ "ready": false })),
            )
            .unwrap_err(),
        );
        let (ahead_document, ahead_entries) = invalid_parts(
            api.update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &status_body(2, json!({ "ready": true })),
            )
            .unwrap_err(),
        );

        // ASSERT
        assert_eq!(stale_document, None);
        assert_eq!(
            stale_entries,
            expected_entries(&[("observed_generation", "StaleObservedGeneration")])
        );
        assert_eq!(ahead_document, None);
        assert_eq!(
            ahead_entries,
            expected_entries(&[("observed_generation", "AheadOfGeneration")])
        );
    }

    #[test]
    fn update_status_rejects_kinds_without_a_status_subresource() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "NoStatus",
            "plain",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();

        // ACT
        let (document, entries) = invalid_parts(
            api.update_status(
                API_VERSION_STR,
                "nostatuses",
                "plain",
                Precondition::default(),
                &status_body(1, json!({})),
            )
            .unwrap_err(),
        );

        // ASSERT
        assert_eq!(document, None);
        assert_eq!(
            entries,
            expected_entries(&[("status", "NoStatusSubresource")])
        );
    }

    #[test]
    fn update_status_precondition_conflict_reports_stored_identity() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let body = status_body(1, json!({ "ready": true }));

        // ACT
        let wrong_uid = api
            .update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition {
                    uid: Some(Uid::new(99)),
                    resource_version: None,
                },
                &body,
            )
            .unwrap_err();
        let wrong_version = api
            .update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition {
                    uid: None,
                    resource_version: Some(ResourceVersion::new(9)),
                },
                &body,
            )
            .unwrap_err();
        let resource = api.get(API_VERSION_STR, "tests", "first", false).unwrap();

        // ASSERT
        let expected = ApiError::Conflict {
            uid: Uid::new(1),
            resource_version: ResourceVersion::new(1),
        };
        assert_eq!(wrong_uid, expected);
        assert_eq!(wrong_version, expected);
        assert_eq!(resource.get("resource_version"), Some(&json!(1_u64)));
        assert_eq!(resource.get("status"), Some(&json!({ "ready": false })));
    }

    #[test]
    fn update_status_rejects_bad_envelopes_and_decode_errors() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let cases: Vec<(Vec<u8>, &str)> = vec![
            (b"[]".to_vec(), "status body must be an object"),
            (
                br#"{"status":{"ready":true}}"#.to_vec(),
                "status body: missing field observed_generation",
            ),
            (
                br#"{"observed_generation":-1,"status":{"ready":true}}"#.to_vec(),
                "status body: observed_generation must be an unsigned integer",
            ),
            (
                br#"{"observed_generation":"1","status":{"ready":true}}"#.to_vec(),
                "status body: observed_generation must be an unsigned integer",
            ),
            (
                br#"{"observed_generation":1}"#.to_vec(),
                "status body: missing field status",
            ),
            (
                br#"{"observed_generation":1,"status":{"ready":true},"extra":1}"#.to_vec(),
                "status body: unknown field extra",
            ),
        ];

        // ACT
        let malformed = bad_message(
            api.update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                b"not json",
            )
            .unwrap_err(),
        );

        // ASSERT
        assert!(malformed.starts_with("malformed JSON: "));
        for (body, expected) in cases {
            // ACT
            let message = bad_message(
                api.update_status(
                    API_VERSION_STR,
                    "tests",
                    "first",
                    Precondition::default(),
                    &body,
                )
                .unwrap_err(),
            );

            // ASSERT
            assert_eq!(message, expected);
        }

        // ACT
        let (extra_document, extra_entries) = invalid_parts(
            api.update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &status_body(1, json!({ "ready": true, "extra": 1_u64 })),
            )
            .unwrap_err(),
        );
        let (type_document, type_entries) = invalid_parts(
            api.update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &status_body(1, json!({ "ready": "yes" })),
            )
            .unwrap_err(),
        );

        // ASSERT
        assert_eq!(extra_document, Some(String::from("Test first")));
        assert_eq!(
            extra_entries,
            expected_entries(&[("extra", "unknown field")])
        );
        assert_eq!(type_document, Some(String::from("Test first")));
        assert_eq!(
            type_entries,
            expected_entries(&[("ready", "expected a boolean")])
        );
    }

    #[test]
    fn update_status_reports_missing_resources_and_unknown_paths() {
        // ARRANGE
        let api = api();
        let body = status_body(1, json!({ "ready": true }));

        // ACT
        let missing = api
            .update_status(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition::default(),
                &body,
            )
            .unwrap_err();
        let unknown_plural = api
            .update_status(
                API_VERSION_STR,
                "ghosts",
                "first",
                Precondition::default(),
                &body,
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(missing, ApiError::NotFound);
        assert_eq!(unknown_plural, ApiError::NotFound);
    }

    #[test]
    fn delete_removes_the_resource_and_returns_its_identity() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();

        // ACT
        let deleted = api
            .delete(API_VERSION_STR, "tests", "first", Precondition::default())
            .unwrap();
        let missing = api
            .get(API_VERSION_STR, "tests", "first", false)
            .unwrap_err();
        let listed = api
            .list(API_VERSION_STR, "tests", ListQuery::default())
            .unwrap();
        let repeated = api
            .delete(API_VERSION_STR, "tests", "first", Precondition::default())
            .unwrap_err();

        // ASSERT
        assert_eq!(
            deleted,
            json!({ "api_version": "muak.dev/v1", "kind": "Test", "name": "first" })
        );
        assert_eq!(missing, ApiError::NotFound);
        assert_eq!(item_names(&listed), Vec::<String>::new());
        assert_eq!(repeated, ApiError::NotFound);
    }

    #[test]
    fn delete_precondition_conflict_reports_stored_identity() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();

        // ACT
        let conflict = api
            .delete(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition {
                    uid: Some(Uid::new(99)),
                    resource_version: None,
                },
            )
            .unwrap_err();
        let still_there = api.get(API_VERSION_STR, "tests", "first", false).unwrap();
        let deleted = api
            .delete(
                API_VERSION_STR,
                "tests",
                "first",
                Precondition {
                    uid: None,
                    resource_version: Some(ResourceVersion::new(1)),
                },
            )
            .unwrap();

        // ASSERT
        assert_eq!(
            conflict,
            ApiError::Conflict {
                uid: Uid::new(1),
                resource_version: ResourceVersion::new(1),
            }
        );
        assert_eq!(still_there.get("name"), Some(&json!("first")));
        assert_eq!(
            deleted,
            json!({ "api_version": "muak.dev/v1", "kind": "Test", "name": "first" })
        );
    }

    #[test]
    fn builders_override_the_clock_limits_and_watch_policy() {
        // ARRANGE
        let defaults = api();
        let limits = Limits {
            max_body_bytes: 4096,
            max_list_limit: 10,
        };
        let policy = WatchPolicy {
            heartbeat: Duration::from_secs(5),
            max_lifetime: Duration::from_secs(60),
        };
        let custom = api()
            .with_clock(later_clock)
            .with_limits(limits)
            .with_watch_policy(policy);

        // ACT
        let applied = custom.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]));
        let resource = custom
            .get(API_VERSION_STR, "tests", "first", false)
            .unwrap();

        // ASSERT
        assert_eq!(
            defaults.limits(),
            Limits {
                max_body_bytes: 0x0010_0000,
                max_list_limit: 1000,
            }
        );
        assert_eq!(
            defaults.watch_policy(),
            WatchPolicy {
                heartbeat: Duration::from_secs(30),
                max_lifetime: Duration::from_mins(30),
            }
        );
        assert_eq!(custom.limits(), limits);
        assert_eq!(custom.watch_policy(), policy);
        applied.unwrap();
        assert_eq!(resource.get("created_at"), Some(&json!(42_u64)));
        assert_eq!(resource.get("updated_at"), Some(&json!(42_u64)));
    }

    #[test]
    fn monotonic_now_is_non_decreasing() {
        // ARRANGE
        // ACT
        let first = monotonic_now();
        let second = monotonic_now();

        // ASSERT
        assert!(second >= first);
    }

    #[test]
    fn service_and_feed_are_thread_safe() {
        // ARRANGE
        fn assert_send_sync<T: Send + Sync>() {}
        fn assert_send<T: Send>() {}

        // ACT
        // ASSERT
        assert_send_sync::<Api<MemoryStore>>();
        assert_send::<WatchFeed<MemoryStore>>();
    }
}
