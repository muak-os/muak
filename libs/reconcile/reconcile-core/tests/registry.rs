//! Registry lookup tests.

#[cfg(test)]
mod tests {
    use core::any::{Any, TypeId};

    use reconcile_core::any::ErasedResource;
    use reconcile_core::definition::{
        ColumnValue, Definition, PrintColumn, ValidationContext, ValidationError,
    };
    use reconcile_core::key::{ApiVersion, Kind};
    use reconcile_core::meta::Meta;
    use reconcile_core::registry::Registry;
    use reconcile_core::text::{FieldPath, Reason};

    static DEFINITIONS: [Definition; 1] = [Definition {
        api_version: ApiVersion::new("muak/v1"),
        kind: Kind::new("Link"),
        plural: "links",
        singular: "link",
        short_names: &["ln"],
        spec_type: TypeId::of::<()>(),
        status_type: TypeId::of::<()>(),
        make,
        spec_changed,
        set_spec,
        set_status,
        validate,
        print_columns: &[PrintColumn::new("READY", ready)],
        status: true,
        deprecated: false,
    }];

    fn ready(_resource: &dyn Any) -> ColumnValue {
        ColumnValue::Bool(true)
    }

    fn make(_meta: Meta, _spec: &(dyn Any + Send + Sync)) -> Option<Box<dyn ErasedResource>> {
        None
    }

    fn spec_changed(
        _resource: &dyn ErasedResource,
        _spec: &(dyn Any + Send + Sync),
    ) -> Option<bool> {
        None
    }

    fn set_spec(_resource: &mut dyn ErasedResource, _spec: &(dyn Any + Send + Sync)) -> Option<()> {
        None
    }

    fn set_status(
        _resource: &mut dyn ErasedResource,
        _status: &(dyn Any + Send + Sync),
    ) -> Option<()> {
        None
    }

    fn validate(
        _spec: &(dyn Any + Send + Sync),
        context: &ValidationContext,
    ) -> Result<(), ValidationError> {
        if context.name.as_str() == "invalid" {
            return Err(ValidationError::new(
                FieldPath::new("spec"),
                Reason::new("Invalid"),
            ));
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
        assert_eq!(by_kind.map(|definition| definition.kind), Some(kind));
        assert_eq!(by_plural.map(|definition| definition.kind), Some(kind));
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
        assert_eq!(by_plural.map(|definition| definition.kind), Some(kind));
        assert_eq!(by_singular.map(|definition| definition.kind), Some(kind));
        assert_eq!(by_short.map(|definition| definition.kind), Some(kind));
    }

    #[test]
    fn lookup_by_name_returns_the_first_match() {
        // ARRANGE
        static TIED: [Definition; 2] = [
            Definition {
                api_version: ApiVersion::new("muak/v1"),
                kind: Kind::new("Link"),
                plural: "links",
                singular: "link",
                short_names: &[],
                spec_type: TypeId::of::<()>(),
                status_type: TypeId::of::<()>(),
                make,
                spec_changed,
                set_spec,
                set_status,
                validate,
                print_columns: &[],
                status: false,
                deprecated: false,
            },
            Definition {
                api_version: ApiVersion::new("muak/v1"),
                kind: Kind::new("Tie"),
                plural: "links",
                singular: "link",
                short_names: &[],
                spec_type: TypeId::of::<()>(),
                status_type: TypeId::of::<()>(),
                make,
                spec_changed,
                set_spec,
                set_status,
                validate,
                print_columns: &[],
                status: false,
                deprecated: false,
            },
        ];
        let registry = Registry::new(&TIED);

        // ACT
        let by_plural = registry.by_name("links");
        let by_singular = registry.by_name("link");

        // ASSERT
        assert_eq!(
            by_plural.map(|definition| definition.kind),
            Some(Kind::new("Link"))
        );
        assert_eq!(
            by_singular.map(|definition| definition.kind),
            Some(Kind::new("Link"))
        );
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
}
