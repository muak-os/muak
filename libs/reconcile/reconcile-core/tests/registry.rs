//! Registry lookup tests.

#[cfg(test)]
mod tests {
    use core::any::Any;

    use reconcile_core::definition::{
        ColumnValue, Definition, PrintColumn, ValidationContext, ValidationError, ValidationErrors,
    };
    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{ApiVersion, Kind};
    use reconcile_core::meta::Meta;
    use reconcile_core::registry::Registry;
    use reconcile_core::resource::Resource;
    use reconcile_core::text::{FieldPath, Reason};

    const LINK_KIND: Kind = Kind::new("Link");

    static DEFINITIONS: [Definition; 1] = [Definition::for_resource::<LinkResource>(
        ApiVersion::new("muak/v1"),
        LINK_KIND,
        "links",
        "link",
        validate,
    )
    .with_short_names(&["ln"])
    .with_columns(&[PrintColumn::new("READY", ready)])
    .with_status()];

    static DUPLICATE_KINDS: [Definition; 2] = [
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            LINK_KIND,
            "links",
            "link",
            validate,
        ),
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            LINK_KIND,
            "ties",
            "tie",
            validate,
        ),
    ];

    static DUPLICATE_PLURALS: [Definition; 2] = [
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            LINK_KIND,
            "links",
            "link",
            validate,
        ),
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            Kind::new("Tie"),
            "links",
            "tie",
            validate,
        ),
    ];

    static TIED_ALIAS: [Definition; 1] = [Definition::for_resource::<LinkResource>(
        ApiVersion::new("muak/v1"),
        LINK_KIND,
        "links",
        "links",
        validate,
    )];

    static SHORT_NAME_MATCHES_OTHER_PLURAL: [Definition; 2] = [
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            LINK_KIND,
            "links",
            "link",
            validate,
        ),
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            Kind::new("Tie"),
            "ties",
            "tie",
            validate,
        )
        .with_short_names(&["links"]),
    ];

    static DUPLICATE_SHORT_NAMES: [Definition; 2] = [
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            LINK_KIND,
            "links",
            "link",
            validate,
        )
        .with_short_names(&["ln"]),
        Definition::for_resource::<LinkResource>(
            ApiVersion::new("muak/v1"),
            Kind::new("Tie"),
            "ties",
            "tie",
            validate,
        )
        .with_short_names(&["ln"]),
    ];

    #[derive(Clone)]
    struct LinkResource {
        meta: Meta,
        spec: (),
        status: (),
    }

    impl Resource for LinkResource {
        const KIND: Kind = LINK_KIND;

        type Spec = ();
        type Status = ();

        fn meta(&self) -> &Meta {
            &self.meta
        }

        fn meta_mut(&mut self) -> &mut Meta {
            &mut self.meta
        }

        fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
            Self { meta, spec, status }
        }

        fn spec(&self) -> &Self::Spec {
            &self.spec
        }

        fn spec_mut(&mut self) -> &mut Self::Spec {
            &mut self.spec
        }

        fn status(&self) -> &Self::Status {
            &self.status
        }

        fn status_mut(&mut self) -> &mut Self::Status {
            &mut self.status
        }
    }

    impl_any_resource!(LinkResource);

    fn ready(_spec: &(dyn Any + Send + Sync), _status: &(dyn Any + Send + Sync)) -> ColumnValue {
        ColumnValue::Bool(true)
    }

    fn validate(
        _spec: &(dyn Any + Send + Sync),
        context: &ValidationContext,
    ) -> Result<(), ValidationErrors> {
        if context.name.as_str() == "invalid" {
            return Err(
                ValidationError::new(FieldPath::new("spec"), Reason::new("Invalid")).into(),
            );
        }

        Ok(())
    }

    #[test]
    fn lookup_by_kind_and_plural_finds_the_definition() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);
        let api_version = ApiVersion::new("muak/v1");
        let kind = Kind::new("Link");

        // ACT
        let by_kind = registry.by_kind(api_version, kind);
        let by_plural = registry.by_plural("links");

        // ASSERT
        assert_eq!(by_kind.map(Definition::kind), Some(kind));
        assert_eq!(by_plural.map(Definition::kind), Some(kind));
    }

    #[test]
    fn lookup_by_name_matches_plural_singular_and_short_names() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);
        let kind = Kind::new("Link");

        // ACT
        let by_plural = registry.by_name("links");
        let by_singular = registry.by_name("link");
        let by_short = registry.by_name("ln");

        // ASSERT
        assert_eq!(by_plural.map(Definition::kind), Some(kind));
        assert_eq!(by_singular.map(Definition::kind), Some(kind));
        assert_eq!(by_short.map(Definition::kind), Some(kind));
    }

    #[test]
    fn lookup_by_name_misses_return_none() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);

        // ACT
        let missing = registry.by_name("missing");

        // ASSERT
        assert!(missing.is_none());
    }

    #[test]
    fn lookup_misses_return_none() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);

        // ACT
        let missing_kind = registry.by_kind(ApiVersion::new("muak/v1"), Kind::new("Missing"));
        let missing_plural = registry.by_plural("missing");

        // ASSERT
        assert!(missing_kind.is_none());
        assert!(missing_plural.is_none());
    }

    #[test]
    fn lookup_with_wrong_api_version_returns_none() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);

        // ACT
        let definition = registry.by_kind(ApiVersion::new("muak/v2"), Kind::new("Link"));

        // ASSERT
        assert!(definition.is_none());
    }

    #[test]
    fn runtime_validation_error_names_a_nested_field_path() {
        // ARRANGE
        let index = 0_usize;
        let path = format!("spec.interfaces[{index}].mtu");
        let error = ValidationError::new(
            FieldPath::owned(path.clone()),
            Reason::owned(format!("{path} exceeds the interface MTU")),
        );

        // ACT
        let rendered = error.to_string();

        // ASSERT
        assert_eq!(error.field.as_str(), path);
        assert!(rendered.starts_with(&path));
        assert!(rendered.ends_with("exceeds the interface MTU"));
    }

    #[test]
    fn definitions_are_returned_unchanged() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);

        // ACT
        let definitions = registry.definitions();

        // ASSERT
        assert_eq!(definitions.len(), 1);
    }

    #[test]
    #[should_panic(expected = "duplicate kind")]
    fn registry_rejects_duplicate_kinds() {
        // ARRANGE
        let definitions = &DUPLICATE_KINDS;

        // ACT
        let _registry = Registry::new(definitions);

        // ASSERT
    }

    #[test]
    #[should_panic(expected = "duplicate alias")]
    fn registry_rejects_duplicate_plural_aliases() {
        // ARRANGE
        let definitions = &DUPLICATE_PLURALS;

        // ACT
        let _registry = Registry::new(definitions);

        // ASSERT
    }

    #[test]
    #[should_panic(expected = "duplicate alias")]
    fn registry_rejects_duplicate_short_name_aliases() {
        // ARRANGE
        let definitions = &DUPLICATE_SHORT_NAMES;

        // ACT
        let _registry = Registry::new(definitions);

        // ASSERT
    }

    #[test]
    #[should_panic(expected = "duplicate alias")]
    fn registry_rejects_duplicate_aliases_within_a_definition() {
        // ARRANGE
        let definitions = &TIED_ALIAS;

        // ACT
        let _registry = Registry::new(definitions);

        // ASSERT
    }

    #[test]
    #[should_panic(expected = "duplicate alias")]
    fn registry_rejects_short_name_colliding_with_other_plural() {
        // ARRANGE
        let definitions = &SHORT_NAME_MATCHES_OTHER_PLURAL;

        // ACT
        let _registry = Registry::new(definitions);

        // ASSERT
    }
}
