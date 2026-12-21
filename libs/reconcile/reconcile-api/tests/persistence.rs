//! Persistence callback snapshot and failure tests.

extern crate alloc;

pub mod common;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;

    use reconcile_api::api::Api;
    use reconcile_api::errors::ApiError;
    use reconcile_api::types::{ListQuery, Persistence};
    use reconcile_store::failure::PersistError;
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, LINK_KIND, apply_toml_body, capturing_api, finalizers_body, fixed_clock,
        item_names, link_document, precondition, status_body, store, switch_api,
    };

    struct Panicking;

    impl Persistence for Panicking {
        fn save(&self, _snapshot: &Value) -> Result<(), PersistError> {
            panic_persistence()
        }
    }

    fn panic_persistence() -> ! {
        panic!("persistence panic");
    }

    #[test]
    fn persistence_captures_every_commit_and_skips_noops() {
        // ARRANGE
        let (api, persistence) = capturing_api();
        let apply = apply_toml_body(&[link_document("link0", json!({}))]);
        let status = status_body(1, json!({"ready": true}));
        let finalizers = finalizers_body(&["reconcile.dev/link"]);

        // ACT
        api.apply(Some("application/toml"), &apply).unwrap();
        let after_create = persistence.snapshots.lock().unwrap().clone();
        api.apply(Some("application/toml"), &apply).unwrap();
        let after_apply_noop = persistence.snapshots.lock().unwrap().len();
        api.update_status(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &status,
        )
        .unwrap();
        let after_status = persistence.snapshots.lock().unwrap().clone();
        api.update_status(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &status,
        )
        .unwrap();
        let after_status_noop = persistence.snapshots.lock().unwrap().len();
        api.update_finalizers(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &finalizers,
        )
        .unwrap();
        let after_finalizer = persistence.snapshots.lock().unwrap().clone();
        api.update_finalizers(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &finalizers,
        )
        .unwrap();
        let after_finalizer_noop = persistence.snapshots.lock().unwrap().len();
        api.delete(LINK_API, "links", "link0", precondition(None, None))
            .unwrap();
        let after_delete = persistence.snapshots.lock().unwrap().clone();
        api.delete(LINK_API, "links", "link0", precondition(None, None))
            .unwrap();
        let after_delete_noop = persistence.snapshots.lock().unwrap().len();
        api.update_finalizers(
            LINK_API,
            "links",
            "link0",
            precondition(None, None),
            &finalizers_body(&[]),
        )
        .unwrap();
        let after_finalize = persistence.snapshots.lock().unwrap().clone();

        // ASSERT
        assert_eq!(after_create.len(), 1);
        assert_eq!(after_create[0]["api_version"], json!("reconcile.dev/v1"));
        assert_eq!(after_create[0]["resource_version"], json!(1_u64));
        assert_eq!(after_create[0]["next_uid"], json!(2_u64));
        assert_eq!(after_create[0]["resource"].as_array().unwrap().len(), 1);
        assert_eq!(after_create[0]["resource"][0]["kind"], json!(LINK_KIND));
        assert_eq!(
            after_create[0]["resource"][0]["spec"],
            json!({"type": "dummy", "up": false})
        );
        assert_eq!(after_create[0]["resource"][0]["status"], json!({}));
        assert_eq!(after_apply_noop, 1);
        assert_eq!(after_status.len(), 2);
        assert_eq!(after_status[1]["resource_version"], json!(2_u64));
        assert_eq!(
            after_status[1]["resource"][0]["observed_generation"],
            json!(1_u64)
        );
        assert_eq!(
            after_status[1]["resource"][0]["status"],
            json!({"ready": true})
        );
        assert_eq!(after_status_noop, 2);
        assert_eq!(after_finalizer.len(), 3);
        assert_eq!(after_finalizer[2]["resource_version"], json!(3_u64));
        assert_eq!(
            after_finalizer[2]["resource"][0]["finalizers"],
            json!(["reconcile.dev/link"])
        );
        assert_eq!(after_finalizer_noop, 3);
        assert_eq!(after_delete.len(), 4);
        assert_eq!(after_delete[3]["resource_version"], json!(4_u64));
        assert_eq!(
            after_delete[3]["resource"][0]["deletion_timestamp"],
            json!(5_u64)
        );
        assert_eq!(after_delete_noop, 4);
        assert_eq!(after_finalize.len(), 5);
        assert_eq!(after_finalize[4]["resource_version"], json!(5_u64));
        assert_eq!(after_finalize[4]["resource"], json!([]));
    }

    #[test]
    fn persistence_failure_maps_internal_and_leaves_store_unchanged() {
        // ARRANGE
        let (api, persistence) = switch_api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("link0", json!({}))]),
        )
        .unwrap();
        persistence.set_fail(true);

        // ACT
        let apply_error = api
            .apply(
                Some("application/toml"),
                &apply_toml_body(&[link_document("link1", json!({}))]),
            )
            .unwrap_err();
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
        let delete_error = api
            .delete(LINK_API, "links", "link0", precondition(None, None))
            .unwrap_err();
        let listed_while_failing = api.list(LINK_API, "links", ListQuery::default()).unwrap();
        let resource_while_failing = api.get(LINK_API, "links", "link0", false).unwrap();
        persistence.set_fail(false);
        let recovered = api
            .apply(
                Some("application/toml"),
                &apply_toml_body(&[link_document("link1", json!({}))]),
            )
            .unwrap();

        // ASSERT
        assert_eq!(apply_error, ApiError::Internal);
        assert_eq!(status_error, ApiError::Internal);
        assert_eq!(finalizer_error, ApiError::Internal);
        assert_eq!(delete_error, ApiError::Internal);
        assert_eq!(item_names(&listed_while_failing), vec!["link0"]);
        assert_eq!(resource_while_failing["resource_version"], json!(1_u64));
        assert_eq!(resource_while_failing["status"], json!({}));
        assert_eq!(resource_while_failing["finalizers"], json!([]));
        assert_eq!(persistence.snapshots.lock().unwrap().len(), 2);
        assert_eq!(recovered["resource_version"], json!(2_u64));
    }

    #[test]
    fn poisoned_lock_maps_internal() {
        // ARRANGE
        let api = Api::new(store(), Arc::new(Panicking)).with_clock(fixed_clock);
        let body = apply_toml_body(&[link_document("link0", json!({}))]);

        // ACT
        let panicked = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
            api.apply(Some("application/toml"), &body)
        }));
        let apply_error = api.apply(Some("application/toml"), &body).unwrap_err();
        let get_error = api.get(LINK_API, "links", "link0", false).unwrap_err();
        let list_error = api
            .list(LINK_API, "links", ListQuery::default())
            .unwrap_err();

        // ASSERT
        let payload = panicked.unwrap_err();
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"persistence panic"));
        assert_eq!(apply_error, ApiError::Internal);
        assert_eq!(get_error, ApiError::Internal);
        assert_eq!(list_error, ApiError::Internal);
    }
}
