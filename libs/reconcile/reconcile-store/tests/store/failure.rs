#[cfg(test)]
mod tests {
    use reconcile_core::failure::{ValidationError, ValidationErrors};
    use reconcile_core::meta::{Generation, ResourceKey, ResourceVersion, Uid};
    use reconcile_core::name::Name;
    use reconcile_core::text::{FieldPath, Reason};
    use reconcile_store::failure::{PersistError, StoreError};
    use reconcile_store::types::Precondition;

    #[test]
    fn renders_every_error_variant() {
        // ARRANGE
        let invalid = StoreError::Invalid(ValidationErrors::from(ValidationError::new(
            FieldPath::new("spec"),
            Reason::new("missing field"),
        )));
        let key = ResourceKey::new(
            "network.reconcile.dev/v1alpha1",
            "Link",
            Name::new("link0").unwrap(),
        );
        let cases = vec![
            (StoreError::NotFound, String::from("resource not found")),
            (
                StoreError::Conflict {
                    uid: Uid::new(1),
                    resource_version: ResourceVersion::new(2),
                },
                String::from("resource conflict for uid 1 at resource version 2"),
            ),
            (
                invalid,
                String::from("invalid resource: spec: missing field"),
            ),
            (
                StoreError::Duplicate(key),
                String::from("duplicate resource network.reconcile.dev/v1alpha1/Link link0"),
            ),
            (
                StoreError::UnknownKind {
                    api_version: String::from("a/v1"),
                    kind: String::from("Missing"),
                },
                String::from("unknown kind a/v1/Missing"),
            ),
            (
                StoreError::UnknownApiVersion {
                    api_version: String::from("a/v1"),
                },
                String::from("unknown api version a/v1"),
            ),
            (
                StoreError::NoStatusSubresource,
                String::from("no status subresource"),
            ),
            (
                StoreError::StaleObservedGeneration {
                    stored: Generation::new(2),
                    requested: Generation::new(1),
                },
                String::from("observed generation 1 is behind stored generation 2"),
            ),
            (
                StoreError::AheadOfGeneration {
                    generation: Generation::new(2),
                    requested: Generation::new(3),
                },
                String::from("observed generation 3 is ahead of generation 2"),
            ),
            (
                StoreError::InvalidLimit(0),
                String::from("invalid list limit 0"),
            ),
            (
                StoreError::Gone,
                String::from("watch resource version is no longer available"),
            ),
            (
                StoreError::InvalidSnapshot {
                    context: String::from("ctx"),
                    message: String::from("bad"),
                },
                String::from("invalid snapshot entry ctx: bad"),
            ),
            (
                StoreError::Persistence(PersistError::new("disk full")),
                String::from("persistence failed: disk full"),
            ),
        ];

        // ACT
        let rendered: Vec<String> = cases.iter().map(|entry| format!("{}", entry.0)).collect();

        // ASSERT
        for ((error, expected), actual) in cases.into_iter().zip(rendered) {
            assert_eq!(actual, expected, "{error}");
        }
    }

    #[test]
    fn exposes_error_sources_for_invalid_and_persistence() {
        // ARRANGE
        let invalid = StoreError::Invalid(ValidationErrors::new());
        let persistence = StoreError::Persistence(PersistError::new("disk full"));
        let missing = StoreError::NotFound;

        // ACT
        let invalid_erased: &dyn core::error::Error = &invalid;
        let persistence_erased: &dyn core::error::Error = &persistence;
        let missing_erased: &dyn core::error::Error = &missing;

        // ASSERT
        assert!(invalid_erased.source().is_some());
        assert!(persistence_erased.source().is_some());
        assert!(missing_erased.source().is_none());
        assert_eq!(
            format!("{}", PersistError::new("full")),
            "persistence failed: full"
        );
    }

    #[test]
    fn precondition_defaults_and_constructors() {
        // ARRANGE
        let default = Precondition::default();

        // ACT
        let built = Precondition::new(Some(Uid::new(3)), Some(ResourceVersion::new(4)));

        // ASSERT
        assert_eq!(default, Precondition::new(None, None));
        assert_eq!(built.uid, Some(Uid::new(3)));
        assert_eq!(built.resource_version, Some(ResourceVersion::new(4)));
    }
}
