//! Write handler tests for status, finalizers, and delete.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_api::api::Api;
    use reconcile_api::errors::ApiError;
    use reconcile_api::types::{Limits, ListQuery};
    use serde_json::json;

    use crate::common::{
        LINK_API, LINK_KIND, PLAIN_API, PLAIN_KIND, api, apply_toml_body, bad_message, condition,
        expected, finalizers_body, invalid_parts, link_document, precondition, status_body,
    };

    fn apply_link(api: &Api, name: &str) {
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document(name, json!({}))]),
        )
        .unwrap();
    }

    fn apply_plain(api: &Api, name: &str) {
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[crate::common::document(
                PLAIN_API,
                PLAIN_KIND,
                name,
                json!({}),
            )]),
        )
        .unwrap();
    }

    #[test]
    fn update_status_writes_status_and_noop_repeats() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        let body = status_body(1, json!({"ready": true}));

        // ACT
        let response = api
            .update_status(LINK_API, "links", "link0", precondition(None, None), &body)
            .unwrap();
        let resource = api.get(LINK_API, "links", "link0", false).unwrap();
        let repeated = api
            .update_status(LINK_API, "ln", "link0", precondition(None, None), &body)
            .unwrap();
        let after_repeat = api.get(LINK_API, "links", "link0", false).unwrap();

        // ASSERT
        assert_eq!(response, json!({"resource_version": 2_u64}));
        assert_eq!(resource["status"], json!({"ready": true}));
        assert_eq!(resource["observed_generation"], json!(1_u64));
        assert_eq!(resource["generation"], json!(1_u64));
        assert_eq!(resource["resource_version"], json!(2_u64));
        assert_eq!(resource["updated_at"], json!(5_u64));
        assert_eq!(repeated, json!({"resource_version": 2_u64}));
        assert_eq!(after_repeat, resource);
    }

    #[test]
    fn update_status_validates_schema_and_conditions_with_document_context() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        let bad_type = status_body(1, json!({"ready": "yes"}));
        let non_object = status_body(1, json!("not an object"));
        let extra = status_body(1, json!({"ready": true, "extra": 1_u64}));
        let duplicate_conditions = status_body(
            1,
            json!({"conditions": [condition("Ready", "True"), condition("Ready", "False")]}),
        );

        // ACT
        let type_error = invalid_parts(
            api.update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &bad_type,
            )
            .unwrap_err(),
        );
        let non_object_error = invalid_parts(
            api.update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &non_object,
            )
            .unwrap_err(),
        );
        let extra_error = invalid_parts(
            api.update_status(LINK_API, "links", "link0", precondition(None, None), &extra)
                .unwrap_err(),
        );
        let condition_error = invalid_parts(
            api.update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &duplicate_conditions,
            )
            .unwrap_err(),
        );

        // ASSERT
        assert_eq!(
            type_error,
            (
                Some(String::from("Link link0")),
                expected(&[("ready", "expected a boolean")])
            )
        );
        assert_eq!(
            non_object_error,
            (
                Some(String::from("Link link0")),
                expected(&[("status", "expected an object")])
            )
        );
        assert_eq!(
            extra_error,
            (
                Some(String::from("Link link0")),
                expected(&[("extra", "unknown field")])
            )
        );
        assert_eq!(
            condition_error,
            (
                Some(String::from("Link link0")),
                expected(&[("conditions", "duplicate condition type")])
            )
        );
    }

    #[test]
    fn update_status_rejects_stale_ahead_and_kinds_without_status() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        api.update_status(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &status_body(1, json!({"ready": true})),
        )
        .unwrap();
        apply_plain(&api, "plain0");

        // ACT
        let stale = invalid_parts(
            api.update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &status_body(0, json!({"ready": false})),
            )
            .unwrap_err(),
        );
        let ahead = invalid_parts(
            api.update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &status_body(2, json!({"ready": true})),
            )
            .unwrap_err(),
        );
        let no_status = invalid_parts(
            api.update_status(
                PLAIN_API,
                "plains",
                "plain0",
                precondition(None, None),
                &status_body(1, json!({})),
            )
            .unwrap_err(),
        );

        // ASSERT
        assert_eq!(
            stale,
            (
                None,
                expected(&[("observed_generation", "StaleObservedGeneration")])
            )
        );
        assert_eq!(
            ahead,
            (
                None,
                expected(&[("observed_generation", "AheadOfGeneration")])
            )
        );
        assert_eq!(
            no_status,
            (None, expected(&[("status", "no status subresource")]))
        );
    }

    #[test]
    fn update_status_checks_preconditions_and_reports_missing_resources() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        let body = status_body(1, json!({"ready": true}));
        let long_name = "x".repeat(64);

        // ACT
        let wrong_uid = api
            .update_status(
                LINK_API,
                "links",
                "link0",
                precondition(Some(99), None),
                &body,
            )
            .unwrap_err();
        let wrong_version = api
            .update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, Some(9)),
                &body,
            )
            .unwrap_err();
        let missing = api
            .update_status(
                LINK_API,
                "links",
                "missing",
                precondition(None, None),
                &body,
            )
            .unwrap_err();
        let unknown = api
            .update_status(LINK_API, "ghosts", "link0", precondition(None, None), &body)
            .unwrap_err();
        let invalid_name = api
            .update_status(
                LINK_API,
                "links",
                &long_name,
                precondition(None, None),
                &body,
            )
            .unwrap_err();
        let resource = api.get(LINK_API, "links", "link0", false).unwrap();

        // ASSERT
        let expected_conflict = ApiError::Conflict {
            uid: reconcile_core::meta::Uid::new(1),
            resource_version: reconcile_core::meta::ResourceVersion::new(1),
        };
        assert_eq!(wrong_uid, expected_conflict);
        assert_eq!(wrong_version, expected_conflict);
        assert_eq!(missing, ApiError::NotFound);
        assert_eq!(unknown, ApiError::NotFound);
        assert_eq!(invalid_name, ApiError::NotFound);
        assert_eq!(resource["resource_version"], json!(1_u64));
        assert_eq!(resource["status"], json!({}));
    }

    #[test]
    fn update_status_rejects_malformed_status_bodies() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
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
                br#"{"observed_generation":1,"status":{},"extra":1}"#.to_vec(),
                "status body: unknown field extra",
            ),
        ];

        // ACT
        let malformed = bad_message(
            api.update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                b"not json",
            )
            .unwrap_err(),
        );

        // ASSERT
        assert!(malformed.starts_with("malformed JSON: "));
        for (body, expected_message) in cases {
            // ACT
            let message = bad_message(
                api.update_status(LINK_API, "links", "link0", precondition(None, None), &body)
                    .unwrap_err(),
            );

            // ASSERT
            assert_eq!(message, expected_message);
        }
    }

    #[test]
    fn update_finalizers_adds_and_noop_repeats() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        let body = finalizers_body(&["reconcile.dev/link"]);

        // ACT
        let response = api
            .update_finalizers(LINK_API, "links", "link0", precondition(None, None), &body)
            .unwrap();
        let resource = api.get(LINK_API, "links", "link0", false).unwrap();
        let repeated = api
            .update_finalizers(LINK_API, "ln", "link0", precondition(None, None), &body)
            .unwrap();

        // ASSERT
        assert_eq!(
            response,
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "link0",
                "resource_version": 2_u64,
            })
        );
        assert_eq!(resource["finalizers"], json!(["reconcile.dev/link"]));
        assert_eq!(resource["resource_version"], json!(2_u64));
        assert_eq!(resource["updated_at"], json!(5_u64));
        assert_eq!(repeated, response);
    }

    #[test]
    fn update_finalizers_rejects_bad_bodies_and_constraints() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        let cases: Vec<(Vec<u8>, &str)> = vec![
            (b"[]".to_vec(), "finalizers body must be an object"),
            (b"{}".to_vec(), "finalizers body: missing field finalizers"),
            (
                br#"{"finalizers":"x"}"#.to_vec(),
                "finalizers body: finalizers must be an array",
            ),
            (
                br#"{"finalizers":[1]}"#.to_vec(),
                "finalizers body: finalizers[0] must be a string",
            ),
            (
                br#"{"finalizers":[],"extra":1}"#.to_vec(),
                "finalizers body: unknown field extra",
            ),
        ];

        // ACT
        let empty = invalid_parts(
            api.update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &finalizers_body(&[""]),
            )
            .unwrap_err(),
        );
        let duplicate = invalid_parts(
            api.update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &finalizers_body(&["a", "a"]),
            )
            .unwrap_err(),
        );
        // ASSERT
        assert_eq!(
            empty,
            (
                Some(String::from("Link link0")),
                expected(&[("finalizers[0]", "empty")])
            )
        );
        assert_eq!(
            duplicate,
            (
                Some(String::from("Link link0")),
                expected(&[("finalizers[1]", "duplicate")])
            )
        );
        for (body, expected_message) in cases {
            // ACT
            let message = bad_message(
                api.update_finalizers(LINK_API, "links", "link0", precondition(None, None), &body)
                    .unwrap_err(),
            );

            // ASSERT
            assert_eq!(message, expected_message);
        }
    }

    #[test]
    fn update_finalizers_accepts_eight_and_rejects_nine() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        let eight = ["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7"];
        let nine = ["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8"];
        let accepted = finalizers_body(&eight);
        let rejected = finalizers_body(&nine);

        // ACT
        let response = api
            .update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &accepted,
            )
            .unwrap();
        let stored = api.get(LINK_API, "links", "link0", false).unwrap();
        let too_many = invalid_parts(
            api.update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &rejected,
            )
            .unwrap_err(),
        );

        // ASSERT
        assert_eq!(
            response,
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "link0",
                "resource_version": 2_u64,
            })
        );
        assert_eq!(stored["finalizers"], json!(eight));
        assert_eq!(
            too_many,
            (
                Some(String::from("Link link0")),
                expected(&[("finalizers", "too many")])
            )
        );
    }

    #[test]
    fn finalizer_removal_completes_delete_and_checks_preconditions() {
        // ARRANGE
        let api = api();
        apply_link(&api, "link0");
        api.update_finalizers(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &finalizers_body(&["reconcile.dev/link"]),
        )
        .unwrap();
        api.delete(LINK_API, "links", "link0", precondition(None, None))
            .unwrap();

        // ACT
        let deleting = api.get(LINK_API, "links", "link0", false).unwrap();
        let second_delete = api
            .delete(LINK_API, "links", "link0", precondition(None, None))
            .unwrap();
        let wrong_pin = api
            .update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, Some(2)),
                &finalizers_body(&[]),
            )
            .unwrap_err();
        let response = api
            .update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, Some(3)),
                &finalizers_body(&[]),
            )
            .unwrap();
        let deleted = api.get(LINK_API, "links", "link0", false).unwrap_err();
        let missing = api
            .update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &finalizers_body(&[]),
            )
            .unwrap_err();
        let listed = api.list(LINK_API, "links", ListQuery::default()).unwrap();

        // ASSERT
        assert_eq!(
            deleting,
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "link0",
                "uid": 1_u64,
                "generation": 1_u64,
                "resource_version": 3_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": 5_u64,
                "finalizers": ["reconcile.dev/link"],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": {"type": "dummy", "up": false},
                "status": {},
            })
        );
        assert_eq!(
            second_delete,
            json!({"api_version": LINK_API, "kind": LINK_KIND, "name": "link0"})
        );
        assert_eq!(
            wrong_pin,
            ApiError::Conflict {
                uid: reconcile_core::meta::Uid::new(1),
                resource_version: reconcile_core::meta::ResourceVersion::new(3),
            }
        );
        assert_eq!(
            response,
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "link0",
                "resource_version": 4_u64,
            })
        );
        assert_eq!(deleted, ApiError::NotFound);
        assert_eq!(missing, ApiError::NotFound);
        assert_eq!(listed["items"], json!([]));
    }

    #[test]
    fn update_finalizers_reports_missing_and_unknown_paths() {
        // ARRANGE
        let api = api();
        let body = finalizers_body(&[]);

        // ACT
        let missing = api
            .update_finalizers(
                LINK_API,
                "links",
                "missing",
                precondition(None, None),
                &body,
            )
            .unwrap_err();
        let unknown = api
            .update_finalizers(LINK_API, "ghosts", "link0", precondition(None, None), &body)
            .unwrap_err();
        let invalid_name = api
            .update_finalizers(
                LINK_API,
                "links",
                &"x".repeat(64),
                precondition(None, None),
                &body,
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(missing, ApiError::NotFound);
        assert_eq!(unknown, ApiError::NotFound);
        assert_eq!(invalid_name, ApiError::NotFound);
    }

    #[test]
    fn delete_removes_immediately_and_reports_missing_and_precondition_conflicts() {
        // ARRANGE
        let api = api();
        apply_plain(&api, "plain0");
        apply_link(&api, "link0");

        // ACT
        let removed = api
            .delete(PLAIN_API, "plains", "plain0", precondition(None, None))
            .unwrap();
        let wrong_uid = api
            .delete(LINK_API, "links", "link0", precondition(Some(99), None))
            .unwrap_err();
        let wrong_version = api
            .delete(LINK_API, "links", "link0", precondition(None, Some(9)))
            .unwrap_err();
        let still_there = api.get(LINK_API, "links", "link0", false).unwrap();
        let removed_again = api
            .delete(PLAIN_API, "plains", "plain0", precondition(None, None))
            .unwrap_err();
        let unknown = api
            .delete(LINK_API, "ghosts", "link0", precondition(None, None))
            .unwrap_err();

        // ASSERT
        assert_eq!(
            removed,
            json!({"api_version": PLAIN_API, "kind": PLAIN_KIND, "name": "plain0"})
        );
        let expected_conflict = ApiError::Conflict {
            uid: reconcile_core::meta::Uid::new(2),
            resource_version: reconcile_core::meta::ResourceVersion::new(2),
        };
        assert_eq!(wrong_uid, expected_conflict);
        assert_eq!(wrong_version, expected_conflict);
        assert_eq!(still_there["name"], json!("link0"));
        assert_eq!(removed_again, ApiError::NotFound);
        assert_eq!(unknown, ApiError::NotFound);
    }

    #[test]
    fn status_and_finalizer_bodies_respect_the_body_limit() {
        // ARRANGE
        let api = api().with_limits(Limits {
            max_body_bytes: 16,
            max_list_limit: 10,
        });

        // ACT
        let status_error = api
            .update_status(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &status_body(1, json!({"ready": true})),
            )
            .unwrap_err();
        let finalizer_error = api
            .update_finalizers(
                LINK_API,
                "links",
                "link0",
                precondition(None, None),
                &finalizers_body(&["reconcile.dev/link"]),
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(status_error, ApiError::RequestTooLarge);
        assert_eq!(finalizer_error, ApiError::RequestTooLarge);
    }
}
