#[cfg(test)]
mod tests {
    use reconcile_core::meta::{ResourceDocument, ResourceVersion, Uid};
    use reconcile_core::name::Name;
    use reconcile_store::failure::StoreError;
    use reconcile_store::types::MAX_LIST_LIMIT;

    use crate::common::{LINK_API, PLAIN_API, apply_now, link_doc, name, new_store, plain_doc};

    #[test]
    fn get_resolves_plural_singular_and_short_aliases() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("alpha"), plain_doc("plain0")], 10).unwrap();

        // ACT
        let mut link_uids = Vec::new();
        for alias in ["links", "link", "ln"] {
            let view = store.get(LINK_API, alias, &name("alpha")).unwrap();
            link_uids.push((view.key.kind.as_str(), view.resource.meta.uid));
        }
        let mut plain_uids = Vec::new();
        for alias in ["plains", "plain", "pl"] {
            let view = store.get(PLAIN_API, alias, &name("plain0")).unwrap();
            plain_uids.push((view.key.kind.as_str(), view.resource.meta.uid));
        }

        // ASSERT
        assert_eq!(
            link_uids,
            vec![
                ("Link", Uid::new(1)),
                ("Link", Uid::new(1)),
                ("Link", Uid::new(1))
            ]
        );
        assert_eq!(
            plain_uids,
            vec![
                ("Plain", Uid::new(2)),
                ("Plain", Uid::new(2)),
                ("Plain", Uid::new(2))
            ]
        );
    }

    #[test]
    fn canonical_kind_is_not_a_collection_alias() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("alpha"), plain_doc("plain0")], 10).unwrap();

        // ACT
        let link_kind = store.get(LINK_API, "Link", &name("alpha")).unwrap_err();
        let plain_kind = store.get(PLAIN_API, "Plain", &name("plain0")).unwrap_err();
        let list_kind = store.list(LINK_API, "Link", None, None).unwrap_err();

        // ASSERT
        let link_expected = StoreError::UnknownKind {
            api_version: String::from(LINK_API),
            kind: String::from("Link"),
        };
        assert_eq!(link_kind, link_expected);
        assert_eq!(
            plain_kind,
            StoreError::UnknownKind {
                api_version: String::from(PLAIN_API),
                kind: String::from("Plain"),
            }
        );
        assert_eq!(list_kind, link_expected);
    }

    #[test]
    fn get_reports_missing_and_unknown_errors() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("alpha")], 10).unwrap();

        // ACT
        let missing = store.get(LINK_API, "links", &name("missing")).unwrap_err();
        let unknown_kind = store
            .get(LINK_API, "missing-collection", &name("alpha"))
            .unwrap_err();
        let unknown_version = store
            .get("missing.reconcile.dev/v1", "links", &name("alpha"))
            .unwrap_err();

        // ASSERT
        assert_eq!(missing, StoreError::NotFound);
        assert_eq!(
            unknown_kind,
            StoreError::UnknownKind {
                api_version: String::from(LINK_API),
                kind: String::from("missing-collection"),
            }
        );
        assert_eq!(
            unknown_version,
            StoreError::UnknownApiVersion {
                api_version: String::from("missing.reconcile.dev/v1"),
            }
        );
    }

    #[test]
    fn list_sorts_by_name_byte_order() {
        // ARRANGE
        let mut store = new_store();
        let documents = [
            link_doc("beta"),
            link_doc("alpha"),
            link_doc("Zulu"),
            link_doc("alpha2"),
        ];
        apply_now(&mut store, &documents, 10).unwrap();

        // ACT
        let result = store.list(LINK_API, "links", None, None).unwrap();

        // ASSERT
        let names: Vec<&str> = result
            .items
            .iter()
            .map(|view| view.key.name.as_str())
            .collect();
        assert_eq!(names, vec!["Zulu", "alpha", "alpha2", "beta"]);
        assert_eq!(result.resource_version, ResourceVersion::new(4));
        assert!(result.continue_token.is_none());
    }

    #[test]
    fn list_pages_with_limit_and_continue_token() {
        // ARRANGE
        let mut store = new_store();
        let documents: Vec<ResourceDocument> = ["a", "b", "c", "d", "e"]
            .into_iter()
            .map(link_doc)
            .collect();
        apply_now(&mut store, &documents, 10).unwrap();

        // ACT
        let first = store.list(LINK_API, "links", Some(2), None).unwrap();
        let second = store
            .list(LINK_API, "links", Some(2), first.continue_token.as_ref())
            .unwrap();
        let third = store
            .list(LINK_API, "links", Some(2), second.continue_token.as_ref())
            .unwrap();

        // ASSERT
        let first_names: Vec<&str> = first
            .items
            .iter()
            .map(|view| view.key.name.as_str())
            .collect();
        let second_names: Vec<&str> = second
            .items
            .iter()
            .map(|view| view.key.name.as_str())
            .collect();
        let third_names: Vec<&str> = third
            .items
            .iter()
            .map(|view| view.key.name.as_str())
            .collect();
        assert_eq!(first_names, vec!["a", "b"]);
        assert_eq!(first.continue_token.as_ref().map(Name::as_str), Some("b"));
        assert_eq!(first.resource_version, ResourceVersion::new(5));
        assert_eq!(second_names, vec!["c", "d"]);
        assert_eq!(second.continue_token.as_ref().map(Name::as_str), Some("d"));
        assert_eq!(third_names, vec!["e"]);
        assert!(third.continue_token.is_none());
    }

    #[test]
    fn list_continue_token_filters_strictly_greater_names() {
        // ARRANGE
        let mut store = new_store();
        let documents = [link_doc("a"), link_doc("b"), link_doc("c"), link_doc("d")];
        apply_now(&mut store, &documents, 10).unwrap();

        // ACT
        let result = store
            .list(LINK_API, "links", None, Some(&name("b")))
            .unwrap();
        let beyond = store
            .list(LINK_API, "links", None, Some(&name("z")))
            .unwrap();

        // ASSERT
        let names: Vec<&str> = result
            .items
            .iter()
            .map(|view| view.key.name.as_str())
            .collect();
        assert_eq!(names, vec!["c", "d"]);
        assert!(result.continue_token.is_none());
        assert!(beyond.items.is_empty());
        assert!(beyond.continue_token.is_none());
        assert_eq!(beyond.resource_version, ResourceVersion::new(4));
    }

    #[test]
    fn list_limit_validation() {
        // ARRANGE
        let mut store = new_store();
        let documents = [link_doc("a"), link_doc("b")];
        apply_now(&mut store, &documents, 10).unwrap();

        // ACT
        let zero = store.list(LINK_API, "links", Some(0), None).unwrap_err();
        let too_large = store
            .list(LINK_API, "links", Some(MAX_LIST_LIMIT + 1), None)
            .unwrap_err();
        let max = store
            .list(LINK_API, "links", Some(MAX_LIST_LIMIT), None)
            .unwrap();

        // ASSERT
        assert_eq!(zero, StoreError::InvalidLimit(0));
        assert_eq!(too_large, StoreError::InvalidLimit(MAX_LIST_LIMIT + 1));
        assert_eq!(max.items.len(), 2);
    }

    #[test]
    fn list_exact_page_boundary_has_no_continue_token() {
        // ARRANGE
        let mut store = new_store();
        let documents = [link_doc("a"), link_doc("b"), link_doc("c"), link_doc("d")];
        apply_now(&mut store, &documents, 10).unwrap();

        // ACT
        let first = store.list(LINK_API, "links", Some(2), None).unwrap();
        let second = store
            .list(LINK_API, "links", Some(2), first.continue_token.as_ref())
            .unwrap();

        // ASSERT
        assert_eq!(first.items.len(), 2);
        assert_eq!(first.continue_token.as_ref().map(Name::as_str), Some("b"));
        assert_eq!(second.items.len(), 2);
        assert!(second.continue_token.is_none());
    }

    #[test]
    fn list_filters_by_kind_and_api_version() {
        // ARRANGE
        let mut store = new_store();
        apply_now(
            &mut store,
            &[link_doc("link-a"), plain_doc("plain-a"), link_doc("link-b")],
            10,
        )
        .unwrap();

        // ACT
        let links = store.list(LINK_API, "link", None, None).unwrap();
        let plains = store.list(PLAIN_API, "pl", None, None).unwrap();

        // ASSERT
        let link_names: Vec<&str> = links
            .items
            .iter()
            .map(|view| view.key.name.as_str())
            .collect();
        let plain_names: Vec<&str> = plains
            .items
            .iter()
            .map(|view| view.key.name.as_str())
            .collect();
        assert_eq!(link_names, vec!["link-a", "link-b"]);
        assert_eq!(plain_names, vec!["plain-a"]);
        assert_eq!(links.resource_version, ResourceVersion::new(3));
        assert_eq!(plains.resource_version, ResourceVersion::new(3));
    }

    #[test]
    fn list_empty_result_reports_snapshot_version() {
        // ARRANGE
        let mut store = new_store();

        // ACT
        let empty = store.list(LINK_API, "links", None, None).unwrap();
        assert!(empty.items.is_empty());
        assert_eq!(empty.resource_version, ResourceVersion::new(0));
        assert!(empty.continue_token.is_none());
        drop(empty);
        apply_now(&mut store, &[plain_doc("plain0")], 10).unwrap();
        let still_empty = store.list(LINK_API, "links", None, None).unwrap();

        // ASSERT
        assert!(still_empty.items.is_empty());
        assert_eq!(still_empty.resource_version, ResourceVersion::new(1));
    }

    #[test]
    fn list_rejects_unknown_collection_and_version() {
        // ARRANGE
        let store = new_store();

        // ACT
        let unknown_kind = store.list(LINK_API, "devices", None, None).unwrap_err();
        let unknown_version = store
            .list("missing.reconcile.dev/v1", "links", None, None)
            .unwrap_err();

        // ASSERT
        assert_eq!(
            unknown_kind,
            StoreError::UnknownKind {
                api_version: String::from(LINK_API),
                kind: String::from("devices"),
            }
        );
        assert_eq!(
            unknown_version,
            StoreError::UnknownApiVersion {
                api_version: String::from("missing.reconcile.dev/v1"),
            }
        );
    }
}
