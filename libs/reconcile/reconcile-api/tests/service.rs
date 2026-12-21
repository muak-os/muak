//! Service tests for catalog, resolution, reads, TOML apply, limits, and configuration.

pub mod common;

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use reconcile_api::errors::ApiError;
    use reconcile_api::types::{Limits, ListQuery, WatchPolicy};
    use serde_json::json;

    use crate::common::{
        DEVICE_KIND, LINK_API, LINK_KIND, PLAIN_API, PLAIN_KIND, api, apply_toml_body, bad_message,
        condition, document, expected, finalizers_body, invalid_parts, item_names, later_api,
        link_document, precondition, status_body,
    };

    #[test]
    fn catalog_lists_kinds_in_registry_order_with_cardinality_and_columns() {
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
                        "api_version": LINK_API,
                        "kind": LINK_KIND,
                        "plural": "links",
                        "singular": "link",
                        "short_names": ["ln"],
                        "status": true,
                        "conditions": true,
                        "cardinality": "many",
                        "print_columns": [
                            "Ready", "Admin", "Mtu", "Type", "Missing", "Condition"
                        ],
                    },
                    {
                        "api_version": LINK_API,
                        "kind": DEVICE_KIND,
                        "plural": "devices",
                        "singular": "device",
                        "short_names": ["dev"],
                        "status": false,
                        "conditions": false,
                        "cardinality": "single",
                        "print_columns": ["Value"],
                    },
                    {
                        "api_version": PLAIN_API,
                        "kind": PLAIN_KIND,
                        "plural": "plains",
                        "singular": "plain",
                        "short_names": ["pl"],
                        "status": false,
                        "conditions": false,
                        "cardinality": "many",
                        "print_columns": ["Value", "Spec"],
                    },
                ],
            })
        );
        assert_eq!(api.registry().len(), 3);
    }

    #[test]
    fn resolve_matches_aliases_under_exact_api_version() {
        // ARRANGE
        let api = api();

        // ACT
        let plural = api.resolve(LINK_API, "links").unwrap();
        let singular = api.resolve(LINK_API, "link").unwrap();
        let short = api.resolve(LINK_API, "ln").unwrap();
        let unknown = api.resolve(LINK_API, "ghosts");
        let wrong_version = api.resolve("network.reconcile.dev/v2", "links");
        let kind_name = api.resolve(LINK_API, LINK_KIND);

        // ASSERT
        assert_eq!(plural.kind, LINK_KIND);
        assert_eq!(singular.kind, LINK_KIND);
        assert_eq!(short.kind, LINK_KIND);
        assert_eq!(unknown, Err(ApiError::NotFound));
        assert_eq!(wrong_version, Err(ApiError::NotFound));
        assert_eq!(kind_name, Err(ApiError::NotFound));
    }

    #[test]
    fn apply_toml_creates_and_get_returns_wire_shape() {
        // ARRANGE
        let api = api();
        let link_body = apply_toml_body(&[link_document("link0", json!({"mtu": 1500_u64}))]);
        let plain_body = apply_toml_body(&[document(PLAIN_API, PLAIN_KIND, "plain0", json!({}))]);

        // ACT
        let link_result = api.apply(Some("application/toml"), &link_body).unwrap();
        let plain_result = api.apply(Some("application/toml"), &plain_body).unwrap();
        let link = api.get(LINK_API, "links", "link0", false).unwrap();
        let plain = api.get(PLAIN_API, "plains", "plain0", false).unwrap();

        // ASSERT
        assert_eq!(
            link_result,
            json!({
                "created": [
                    {"api_version": LINK_API, "kind": LINK_KIND, "name": "link0"},
                ],
                "updated": [],
                "deleted": [],
                "resource_version": 1_u64,
            })
        );
        assert_eq!(
            plain_result,
            json!({
                "created": [
                    {"api_version": PLAIN_API, "kind": PLAIN_KIND, "name": "plain0"},
                ],
                "updated": [],
                "deleted": [],
                "resource_version": 2_u64,
            })
        );
        assert_eq!(
            link,
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "link0",
                "uid": 1_u64,
                "generation": 1_u64,
                "resource_version": 1_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": null,
                "finalizers": [],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": {"type": "dummy", "up": false, "mtu": 1500_u64},
                "status": {},
            })
        );
        assert_eq!(
            plain,
            json!({
                "api_version": PLAIN_API,
                "kind": PLAIN_KIND,
                "name": "plain0",
                "uid": 2_u64,
                "generation": 1_u64,
                "resource_version": 2_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": null,
                "finalizers": [],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": {"value": "unset"},
            })
        );
    }

    #[test]
    fn apply_repeat_is_noop_and_spec_change_updates() {
        // ARRANGE
        let api = api();
        let created = apply_toml_body(&[link_document("link0", json!({}))]);
        let changed = apply_toml_body(&[link_document("link0", json!({"mtu": 1500_u64}))]);
        api.apply(Some("application/toml"), &created).unwrap();

        // ACT
        let repeated = api.apply(Some("application/toml"), &created).unwrap();
        let updated = api.apply(Some("application/toml"), &changed).unwrap();
        let resource = api.get(LINK_API, "links", "link0", false).unwrap();

        // ASSERT
        assert_eq!(
            repeated,
            json!({
                "created": [],
                "updated": [
                    {"api_version": LINK_API, "kind": LINK_KIND, "name": "link0"},
                ],
                "deleted": [],
                "resource_version": 1_u64,
            })
        );
        assert_eq!(
            updated,
            json!({
                "created": [],
                "updated": [
                    {"api_version": LINK_API, "kind": LINK_KIND, "name": "link0"},
                ],
                "deleted": [],
                "resource_version": 2_u64,
            })
        );
        assert_eq!(resource["generation"], json!(2_u64));
        assert_eq!(resource["resource_version"], json!(2_u64));
        assert_eq!(resource["updated_at"], json!(5_u64));
        assert_eq!(
            resource["spec"],
            json!({"type": "dummy", "up": false, "mtu": 1500_u64})
        );
    }

    #[test]
    fn apply_rejects_unknown_kind_version_and_invalid_documents() {
        // ARRANGE
        let api = api();
        let unknown_kind = apply_toml_body(&[document(
            LINK_API,
            "Ghost",
            "ghost",
            json!({"type": "dummy"}),
        )]);
        let wrong_version = apply_toml_body(&[document(
            "network.reconcile.dev/v2",
            LINK_KIND,
            "first",
            json!({"type": "dummy"}),
        )]);
        let bad_name = apply_toml_body(&[link_document("bad/name", json!({}))]);
        let long_name = apply_toml_body(&[link_document("abcdefghijklmnop", json!({}))]);
        let extra_field = apply_toml_body(&[link_document("link0", json!({"extra": true}))]);
        let mistyped_spec = apply_toml_body(&[document(
            LINK_API,
            LINK_KIND,
            "link0",
            json!({"type": 7_u64}),
        )]);
        let missing_field = {
            let mut spec = json!({});
            spec.as_object_mut().unwrap().remove("type");
            apply_toml_body(&[document(LINK_API, LINK_KIND, "empty", spec)])
        };

        // ACT
        let kind_error = invalid_parts(
            api.apply(Some("application/toml"), &unknown_kind)
                .unwrap_err(),
        );
        let version_error = invalid_parts(
            api.apply(Some("application/toml"), &wrong_version)
                .unwrap_err(),
        );
        let name_error = invalid_parts(api.apply(Some("application/toml"), &bad_name).unwrap_err());
        let too_long_error =
            invalid_parts(api.apply(Some("application/toml"), &long_name).unwrap_err());
        let missing_error = invalid_parts(
            api.apply(Some("application/toml"), &missing_field)
                .unwrap_err(),
        );
        let extra_error = invalid_parts(
            api.apply(Some("application/toml"), &extra_field)
                .unwrap_err(),
        );
        let spec_error = invalid_parts(
            api.apply(Some("application/toml"), &mistyped_spec)
                .unwrap_err(),
        );
        let listed = api.list(LINK_API, "links", ListQuery::default()).unwrap();

        // ASSERT
        assert_eq!(kind_error, (None, expected(&[("kind", "UnknownKind")])));
        assert_eq!(
            version_error,
            (None, expected(&[("api_version", "UnknownApiVersion")]))
        );
        assert_eq!(
            name_error,
            (
                Some(String::from("Link bad/name")),
                expected(&[("name", "forbidden character")])
            )
        );
        assert_eq!(
            too_long_error,
            (
                Some(String::from("Link abcdefghijklmnop")),
                expected(&[("name", "too long")])
            )
        );
        assert_eq!(
            missing_error,
            (
                Some(String::from("Link empty")),
                expected(&[("type", "missing field")])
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
            spec_error,
            (
                Some(String::from("Link link0")),
                expected(&[("type", "expected a string")])
            )
        );
        assert_eq!(item_names(&listed), Vec::<String>::new());
    }

    #[test]
    fn apply_rejects_duplicates_and_partial_batches_atomically() {
        // ARRANGE
        let api = api();
        let duplicate = apply_toml_body(&[
            link_document("first", json!({})),
            link_document("first", json!({"mtu": 1500_u64})),
        ]);
        let atomic = apply_toml_body(&[
            link_document("first", json!({})),
            document(LINK_API, LINK_KIND, "second", json!({"type": "wrong"})),
        ]);

        // ACT
        let duplicate_error =
            invalid_parts(api.apply(Some("application/toml"), &duplicate).unwrap_err());
        let atomic_error = invalid_parts(api.apply(Some("application/toml"), &atomic).unwrap_err());
        let listed = api.list(LINK_API, "links", ListQuery::default()).unwrap();

        // ASSERT
        assert_eq!(
            duplicate_error,
            (
                Some(String::from("Link first")),
                expected(&[("name", "Duplicate")])
            )
        );
        assert_eq!(
            atomic_error,
            (
                Some(String::from("Link second")),
                expected(&[("type", "unsupported value")])
            )
        );
        assert_eq!(item_names(&listed), Vec::<String>::new());
    }

    #[test]
    fn apply_rejects_invalid_base_names_with_document_context() {
        // ARRANGE
        let api = api();
        let empty = apply_toml_body(&[link_document("", json!({}))]);
        let long = apply_toml_body(&[link_document(&"x".repeat(64), json!({}))]);

        // ACT
        let empty_error = invalid_parts(api.apply(Some("application/toml"), &empty).unwrap_err());
        let long_error = invalid_parts(api.apply(Some("application/toml"), &long).unwrap_err());

        // ASSERT
        assert_eq!(
            empty_error,
            (
                Some(String::from("Link ")),
                expected(&[("name", "name is empty")])
            )
        );
        assert_eq!(
            long_error,
            (
                Some(format!("Link {}", "x".repeat(64))),
                expected(&[("name", "name is too long")])
            )
        );
    }

    #[test]
    fn apply_resolves_kind_and_version_before_base_name_validation() {
        // ARRANGE
        let api = api();
        let raw_name = "x".repeat(64);
        let unknown_kind = apply_toml_body(&[document(LINK_API, "Ghost", &raw_name, json!({}))]);
        let unknown_version = apply_toml_body(&[document(
            "network.reconcile.dev/v2",
            LINK_KIND,
            &raw_name,
            json!({"type": "dummy"}),
        )]);

        // ACT
        let kind_error = invalid_parts(
            api.apply(Some("application/toml"), &unknown_kind)
                .unwrap_err(),
        );
        let version_error = invalid_parts(
            api.apply(Some("application/toml"), &unknown_version)
                .unwrap_err(),
        );

        // ASSERT
        assert_eq!(kind_error, (None, expected(&[("kind", "UnknownKind")])));
        assert_eq!(
            version_error,
            (None, expected(&[("api_version", "UnknownApiVersion")]))
        );
    }

    #[test]
    fn apply_reports_unknown_kind_when_version_exists_without_kind() {
        // ARRANGE
        let api = api();
        let body = apply_toml_body(&[document(
            PLAIN_API,
            LINK_KIND,
            "link0",
            json!({"type": "dummy"}),
        )]);

        // ACT
        let error = invalid_parts(api.apply(Some("application/toml"), &body).unwrap_err());
        let listed = api.list(PLAIN_API, "plains", ListQuery::default()).unwrap();

        // ASSERT
        assert_eq!(error, (None, expected(&[("kind", "UnknownKind")])));
        assert_eq!(listed["items"], json!([]));
    }

    #[test]
    fn apply_terminating_spec_change_maps_conflict_envelope() {
        // ARRANGE
        let api = api();
        let created = apply_toml_body(&[link_document("link0", json!({}))]);
        api.apply(Some("application/toml"), &created).unwrap();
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
        let changed = apply_toml_body(&[link_document("link0", json!({"mtu": 1500_u64}))]);

        // ACT
        let error = api.apply(Some("application/toml"), &changed).unwrap_err();
        let envelope = error.to_json();

        // ASSERT
        assert_eq!(error.status_code(), 409_u16);
        assert_eq!(
            envelope,
            json!({
                "reason": "Conflict",
                "message": "conflict with stored resource 1 at version 3",
                "details": {"uid": 1_u64, "resource_version": 3_u64},
            })
        );
        assert_eq!(
            error,
            ApiError::Conflict {
                uid: reconcile_core::meta::Uid::new(1),
                resource_version: reconcile_core::meta::ResourceVersion::new(3),
            }
        );
    }

    #[test]
    fn get_columns_render_scalar_and_null_values() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("link0", json!({}))]),
        )
        .unwrap();
        api.update_status(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &status_body(
                1,
                json!({
                    "ready": true,
                    "admin": false,
                    "mtu": 1500_u64,
                    "conditions": [condition("Ready", "True")],
                }),
            ),
        )
        .unwrap();

        // ACT
        let with_columns = api.get(LINK_API, "ln", "link0", true).unwrap();
        let without_columns = api.get(LINK_API, "link", "link0", false).unwrap();

        // ASSERT
        assert_eq!(
            with_columns["columns"],
            json!([
                {"name": "Ready", "value": true},
                {"name": "Admin", "value": false},
                {"name": "Mtu", "value": 1500_u64},
                {"name": "Type", "value": "dummy"},
                {"name": "Missing", "value": null},
                {"name": "Condition", "value": "True"},
            ])
        );
        assert!(without_columns.get("columns").is_none());
    }

    #[test]
    fn get_reports_unknown_paths_and_invalid_names_as_not_found() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("link0", json!({}))]),
        )
        .unwrap();
        let long_name = "x".repeat(64);

        // ACT
        let missing = api.get(LINK_API, "links", "missing", false).unwrap_err();
        let unknown = api.get(LINK_API, "ghosts", "link0", false).unwrap_err();
        let wrong_version = api
            .get("network.reconcile.dev/v2", "links", "link0", false)
            .unwrap_err();
        let invalid_name = api.get(LINK_API, "links", &long_name, false).unwrap_err();

        // ASSERT
        assert_eq!(missing, ApiError::NotFound);
        assert_eq!(unknown, ApiError::NotFound);
        assert_eq!(wrong_version, ApiError::NotFound);
        assert_eq!(invalid_name, ApiError::NotFound);
    }

    #[test]
    fn list_pages_in_name_order_with_continue_and_columns() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[
                link_document("b", json!({"mtu": 1500_u64})),
                link_document("a", json!({})),
                link_document("c", json!({})),
            ]),
        )
        .unwrap();
        api.update_status(
            LINK_API,
            "links",
            "a",
            precondition(None, None),
            &status_body(
                1,
                json!({
                    "ready": true,
                    "admin": false,
                    "mtu": 1500_u64,
                    "conditions": [condition("Ready", "True")],
                }),
            ),
        )
        .unwrap();

        // ACT
        let all = api.list(LINK_API, "links", ListQuery::default()).unwrap();
        let first_page = api
            .list(
                LINK_API,
                "ln",
                ListQuery {
                    limit: Some(2),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap();
        let second_page = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(2),
                    continue_token: Some(String::from("b")),
                    columns: false,
                },
            )
            .unwrap();
        let past_end = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: None,
                    continue_token: Some(String::from("c")),
                    columns: false,
                },
            )
            .unwrap();
        let with_columns = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(1),
                    continue_token: None,
                    columns: true,
                },
            )
            .unwrap();
        let no_columns_item = &first_page["items"][0];

        // ASSERT
        assert_eq!(item_names(&all), vec!["a", "b", "c"]);
        assert_eq!(all["resource_version"], json!(4_u64));
        assert!(all.get("continue").is_none());
        assert_eq!(item_names(&first_page), vec!["a", "b"]);
        assert_eq!(first_page["continue"], json!("b"));
        assert_eq!(first_page["resource_version"], json!(4_u64));
        assert!(no_columns_item.get("columns").is_none());
        assert_eq!(item_names(&second_page), vec!["c"]);
        assert!(second_page.get("continue").is_none());
        assert_eq!(item_names(&past_end), Vec::<String>::new());
        assert!(past_end.get("continue").is_none());
        assert_eq!(with_columns["continue"], json!("a"));
        assert_eq!(
            with_columns["items"][0]["columns"],
            json!([
                {"name": "Ready", "value": true},
                {"name": "Admin", "value": false},
                {"name": "Mtu", "value": 1500_u64},
                {"name": "Type", "value": "dummy"},
                {"name": "Missing", "value": null},
                {"name": "Condition", "value": "True"},
            ])
        );
    }

    #[test]
    fn list_renders_non_scalar_columns_as_null() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[document(PLAIN_API, PLAIN_KIND, "plain0", json!({}))]),
        )
        .unwrap();

        // ACT
        let listed = api
            .list(
                PLAIN_API,
                "plains",
                ListQuery {
                    limit: None,
                    continue_token: None,
                    columns: true,
                },
            )
            .unwrap();

        // ASSERT
        assert_eq!(
            listed["items"][0]["columns"],
            json!([
                {"name": "Value", "value": "unset"},
                {"name": "Spec", "value": null},
            ])
        );
    }

    #[test]
    fn list_rejects_bad_limits_and_continue_tokens() {
        // ARRANGE
        let api = api();
        let long_name = "x".repeat(64);

        // ACT
        let zero_limit = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(0),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();
        let over_limit = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(1001),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();
        let empty_token = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: None,
                    continue_token: Some(String::new()),
                    columns: false,
                },
            )
            .unwrap_err();
        let long_token = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: None,
                    continue_token: Some(long_name),
                    columns: false,
                },
            )
            .unwrap_err();
        let unknown = api
            .list(LINK_API, "ghosts", ListQuery::default())
            .unwrap_err();

        // ASSERT
        assert!(bad_message(zero_limit).contains("limit"));
        assert!(bad_message(over_limit).contains("1000"));
        assert_eq!(bad_message(empty_token), "name is empty");
        assert_eq!(bad_message(long_token), "name is too long");
        assert_eq!(unknown, ApiError::NotFound);
    }

    #[test]
    fn limits_policy_and_clock_are_configurable() {
        // ARRANGE
        let limits = Limits {
            max_body_bytes: 16,
            max_list_limit: 2,
        };
        let policy = WatchPolicy {
            heartbeat: Duration::from_millis(250),
            max_lifetime: Duration::from_secs(5),
        };
        let api = api().with_limits(limits).with_watch_policy(policy);
        let later = later_api();

        // ACT
        let too_large = api
            .apply(
                Some("application/toml"),
                &apply_toml_body(&[link_document("link0", json!({}))]),
            )
            .unwrap_err();
        let listed = api
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(3),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();
        let later_applied = later
            .apply(
                Some("application/toml"),
                &apply_toml_body(&[link_document("late", json!({}))]),
            )
            .unwrap();
        let late_resource = later.get(LINK_API, "links", "late", false).unwrap();

        // ASSERT
        assert_eq!(
            Limits::default(),
            Limits {
                max_body_bytes: 0x0010_0000_usize,
                max_list_limit: 1000,
            }
        );
        assert_eq!(
            WatchPolicy::default(),
            WatchPolicy {
                heartbeat: Duration::from_secs(30),
                max_lifetime: Duration::from_mins(30),
            }
        );
        assert_eq!(api.limits(), limits);
        assert_eq!(api.watch_policy(), policy);
        assert_eq!(too_large, ApiError::RequestTooLarge);
        assert!(bad_message(listed).contains('2'));
        assert_eq!(later_applied["resource_version"], json!(1_u64));
        assert_eq!(late_resource["created_at"], json!(42_u64));
        assert_eq!(late_resource["updated_at"], json!(42_u64));
    }

    #[test]
    fn with_limits_clamps_list_limit_to_store_range() {
        // ARRANGE
        let high = api().with_limits(Limits {
            max_body_bytes: 0x0010_0000,
            max_list_limit: 2000,
        });
        let zero = api().with_limits(Limits {
            max_body_bytes: 0x0010_0000,
            max_list_limit: 0,
        });
        zero.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("link0", json!({}))]),
        )
        .unwrap();

        // ACT
        let high_limits = high.limits();
        let high_over = high
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(1001),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();
        let high_max = high
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(1000),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap();
        let clamped_limits = zero.limits();
        let unbounded = zero.list(LINK_API, "links", ListQuery::default()).unwrap();
        let single = zero
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(1),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap();
        let requested_zero = zero
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(0),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();
        let requested_two = zero
            .list(
                LINK_API,
                "links",
                ListQuery {
                    limit: Some(2),
                    continue_token: None,
                    columns: false,
                },
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(high_limits.max_list_limit, 1000);
        assert_eq!(bad_message(high_over), "limit must be between 1 and 1000");
        assert_eq!(high_max["items"], json!([]));
        assert_eq!(clamped_limits.max_list_limit, 1);
        assert_eq!(item_names(&unbounded), vec!["link0"]);
        assert_eq!(item_names(&single), vec!["link0"]);
        assert_eq!(bad_message(requested_zero), "limit must be between 1 and 1");
        assert_eq!(bad_message(requested_two), "limit must be between 1 and 1");
    }
}
