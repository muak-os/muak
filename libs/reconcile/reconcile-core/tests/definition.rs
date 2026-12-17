//! Definition constructor and accessor tests.

#[cfg(test)]
mod tests {
    use core::any::{Any, TypeId};

    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::definition::{
        Cardinality, ColumnValue, Definition, PrintColumn, ValidationContext, ValidationError,
        ValidationErrors,
    };
    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{ApiVersion, Key, Kind, Name};
    use reconcile_core::meta::{Generation, Meta, Timestamp, Uid};
    use reconcile_core::resource::Resource;
    use reconcile_core::spec::{Conditioned, Spec};
    use reconcile_core::text::{FieldPath, Message, Reason};

    const API_VERSION: ApiVersion = ApiVersion::new("muak.dev/v1");
    const KIND: Kind = Kind::new("Probe");
    static COLUMNS: [PrintColumn; 1] = [PrintColumn::new("READY", ready)];
    static COMBINED_COLUMNS: [PrintColumn; 1] = [PrintColumn::new("COMBINED", combined)];

    #[derive(Clone, Debug, Default, PartialEq)]
    struct ProbeSpec {
        value: u32,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    struct ProbeStatus {
        conditions: Set,
    }

    impl Conditioned for ProbeStatus {
        fn conditions(&self) -> &Set {
            &self.conditions
        }

        fn conditions_mut(&mut self) -> &mut Set {
            &mut self.conditions
        }
    }

    #[derive(Clone)]
    struct ProbeResource {
        meta: Meta,
        spec: ProbeSpec,
        status: ProbeStatus,
    }

    impl Resource for ProbeResource {
        const KIND: Kind = KIND;

        type Spec = ProbeSpec;
        type Status = ProbeStatus;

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

    impl_any_resource!(ProbeResource);

    #[derive(Clone, Debug, PartialEq)]
    struct NoDefaultSpec {
        value: u32,
    }

    fn ready(_spec: &(dyn Any + Send + Sync), _status: &(dyn Any + Send + Sync)) -> ColumnValue {
        ColumnValue::Bool(true)
    }

    fn combined(spec: &(dyn Any + Send + Sync), status: &(dyn Any + Send + Sync)) -> ColumnValue {
        let spec = spec.downcast_ref::<ProbeSpec>().expect("probe spec");
        let status = status.downcast_ref::<ProbeStatus>().expect("probe status");

        let ready = u64::from(status.conditions.get(Type::READY).is_some());

        ColumnValue::Number(u64::from(spec.value).saturating_add(ready))
    }

    fn validate(
        spec: &(dyn Any + Send + Sync),
        _context: &ValidationContext,
    ) -> Result<(), ValidationErrors> {
        if spec.downcast_ref::<ProbeSpec>().is_none() {
            return Err(
                ValidationError::new(FieldPath::new("spec"), Reason::new("TypeMismatch")).into(),
            );
        }

        Ok(())
    }

    fn validate_every_field(
        spec: &(dyn Any + Send + Sync),
        _context: &ValidationContext,
    ) -> Result<(), ValidationErrors> {
        let Some(spec) = spec.downcast_ref::<ProbeSpec>() else {
            return Err(
                ValidationError::new(FieldPath::new("spec"), Reason::new("TypeMismatch")).into(),
            );
        };
        let mut errors = ValidationErrors::new();
        if spec.value == 0 {
            errors.push(ValidationError::new(
                FieldPath::new("spec.first"),
                Reason::new("First"),
            ));
            errors.push(ValidationError::new(
                FieldPath::new("spec.second"),
                Reason::new("Second"),
            ));
        }

        errors.finish()
    }

    fn requires_spec<T: Spec>(value: T) -> T {
        value
    }

    fn sample_meta() -> Meta {
        let key = Key::new(KIND, Name::new("sample").expect("name"));

        Meta::new(key, Uid::new(1), Timestamp::new(0))
    }

    fn ready_condition() -> Condition {
        Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new("Ready"),
            message: Message::new("ready"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(0),
        }
    }

    #[test]
    fn for_resource_derives_types_and_builds_resources() {
        // ARRANGE
        let definition = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        );
        let meta = sample_meta();

        // ACT
        let made = definition
            .make(meta, &ProbeSpec { value: 7 })
            .expect("resource");
        let wrong = definition.make(sample_meta(), &0_u32);

        // ASSERT
        assert_eq!(definition.spec_type(), TypeId::of::<ProbeSpec>());
        assert_eq!(definition.status_type(), TypeId::of::<ProbeStatus>());
        let resource = made
            .as_any()
            .downcast_ref::<ProbeResource>()
            .expect("probe");
        assert_eq!(resource.spec(), &ProbeSpec { value: 7 });
        assert_eq!(resource.status(), &ProbeStatus::default());
        assert!(wrong.is_none());
    }

    #[test]
    fn for_resource_hooks_read_and_write_the_resource() {
        // ARRANGE
        let definition = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        );
        let spec = ProbeSpec { value: 7 };
        let mut resource = definition.make(sample_meta(), &spec).expect("resource");
        let context = ValidationContext::new(Name::new("sample").expect("name"));
        let mut conditions = Set::default();
        conditions
            .set(ready_condition(), Timestamp::new(10))
            .expect("condition");
        let status = ProbeStatus { conditions };

        // ACT
        let same = definition.spec_changed(resource.as_ref(), &spec);
        let changed = definition.spec_changed(resource.as_ref(), &ProbeSpec { value: 8 });
        let replaced_spec = definition.set_spec(resource.as_mut(), &ProbeSpec { value: 8 });
        let wrong_spec = definition.set_spec(resource.as_mut(), &0_u32);
        let replaced_status = definition.set_status(resource.as_mut(), &status);
        let wrong_status = definition.set_status(resource.as_mut(), &0_u32);
        let validated = definition.validate(&ProbeSpec { value: 8 }, &context);

        // ASSERT
        assert_eq!(same, Some(false));
        assert_eq!(changed, Some(true));
        assert_eq!(replaced_spec, Some(()));
        assert_eq!(wrong_spec, None);
        assert_eq!(replaced_status, Some(()));
        assert_eq!(wrong_status, None);
        assert_eq!(validated, Ok(()));
        let stored = resource
            .as_any()
            .downcast_ref::<ProbeResource>()
            .expect("probe");
        assert_eq!(stored.spec(), &ProbeSpec { value: 8 });
        assert_eq!(stored.status(), &status);
    }

    #[test]
    fn status_changed_hook_compares_statuses() {
        // ARRANGE
        let definition = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        );
        let resource = definition
            .make(sample_meta(), &ProbeSpec { value: 7 })
            .expect("resource");
        let equal = ProbeStatus::default();
        let mut conditions = Set::default();
        conditions
            .set(ready_condition(), Timestamp::new(10))
            .expect("condition");
        let different = ProbeStatus { conditions };
        let wrong = 0_u32;

        // ACT
        let same = definition.status_changed(resource.as_ref(), &equal);
        let changed = definition.status_changed(resource.as_ref(), &different);
        let mismatched = definition.status_changed(resource.as_ref(), &wrong);

        // ASSERT
        assert_eq!(same, Some(false));
        assert_eq!(changed, Some(true));
        assert_eq!(mismatched, None);
    }

    #[test]
    fn conditions_hook_reads_conditioned_statuses_only() {
        // ARRANGE
        let definition = Definition::for_conditioned::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        );
        let plain = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        );
        let mut conditions = Set::default();
        conditions
            .set(ready_condition(), Timestamp::new(10))
            .expect("condition");
        let status = ProbeStatus { conditions };
        let other = 0_u32;

        // ACT
        let set = definition.conditions(&status);
        let plain_set = plain.conditions(&status);
        let wrong = definition.conditions(&other);

        // ASSERT
        assert_eq!(definition.spec_type(), TypeId::of::<ProbeSpec>());
        assert_eq!(definition.status_type(), TypeId::of::<ProbeStatus>());
        assert_eq!(set.map(Set::len), Some(1));
        assert_eq!(
            set.and_then(|set| set.get(Type::READY))
                .map(|condition| condition.status),
            Some(State::True)
        );
        assert!(plain_set.is_none());
        assert!(wrong.is_none());
    }

    #[test]
    fn setters_configure_the_definition_metadata() {
        // ARRANGE
        let base = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        );

        // ACT
        let definition = base
            .with_short_names(&["pb"])
            .with_columns(&COLUMNS)
            .with_status()
            .with_deprecated();

        // ASSERT
        assert_eq!(definition.short_names().len(), 1);
        assert_eq!(definition.short_names()[0], "pb");
        assert_eq!(definition.print_columns().len(), 1);
        assert!(definition.status());
        assert!(definition.deprecated());
    }

    #[test]
    fn print_column_reads_spec_and_status() {
        // ARRANGE
        let definition = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        )
        .with_columns(&COMBINED_COLUMNS);
        let spec = ProbeSpec { value: 4 };
        let mut conditions = Set::default();
        conditions
            .set(ready_condition(), Timestamp::new(10))
            .expect("condition");
        let status = ProbeStatus { conditions };
        let column = &definition.print_columns()[0];

        // ACT
        let value = (column.value)(&spec, &status);

        // ASSERT
        assert_eq!(column.name, "COMBINED");
        assert_eq!(value, ColumnValue::Number(5));
    }

    #[test]
    fn cardinality_defaults_to_many_and_builder_sets_single() {
        // ARRANGE
        let base = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate,
        );

        // ACT
        let single = base.with_cardinality(Cardinality::Single);

        // ASSERT
        assert_eq!(base.cardinality(), Cardinality::Many);
        assert_eq!(single.cardinality(), Cardinality::Single);
    }

    #[test]
    fn validator_reports_every_failure_in_order() {
        // ARRANGE
        let context = ValidationContext::new(Name::new("sample").expect("name"));
        let spec = ProbeSpec { value: 0 };

        // ACT
        let errors = validate_every_field(&spec, &context).expect_err("failures");

        // ASSERT
        assert_eq!(errors.len(), 2);
        let rendered: Vec<_> = errors
            .iter()
            .map(|error| (error.field.as_str(), error.reason.as_str()))
            .collect();
        assert_eq!(
            rendered,
            vec![("spec.first", "First"), ("spec.second", "Second")]
        );
    }

    #[test]
    fn definition_validate_surfaces_every_failure() {
        // ARRANGE
        let definition = Definition::for_resource::<ProbeResource>(
            API_VERSION,
            KIND,
            "probes",
            "probe",
            validate_every_field,
        );
        let context = ValidationContext::new(Name::new("sample").expect("name"));

        // ACT
        let errors = definition
            .validate(&ProbeSpec { value: 0 }, &context)
            .expect_err("failures");
        let accepted = definition.validate(&ProbeSpec { value: 7 }, &context);

        // ASSERT
        assert_eq!(errors.len(), 2);
        assert_eq!(
            errors.iter().next().map(|error| error.field.as_str()),
            Some("spec.first")
        );
        assert_eq!(
            errors.iter().nth(1).map(|error| error.field.as_str()),
            Some("spec.second")
        );
        assert_eq!(accepted, Ok(()));
    }

    #[test]
    fn finish_returns_ok_when_empty_and_err_otherwise() {
        // ARRANGE
        let empty = ValidationErrors::new();
        let mut errors = ValidationErrors::new();
        let first = ValidationError::new(FieldPath::new("spec.first"), Reason::new("First"));

        // ACT
        errors.push(first.clone());
        let finished_empty = empty.finish();
        let finished = errors.finish();

        // ASSERT
        assert!(ValidationErrors::new().is_empty());
        assert_eq!(finished_empty, Ok(()));
        assert_eq!(finished, Err(ValidationErrors::from(first)));
    }

    #[test]
    fn display_lists_every_failure() {
        // ARRANGE
        let mut errors = ValidationErrors::new();
        errors.push(ValidationError::new(
            FieldPath::new("spec.first"),
            Reason::new("First"),
        ));
        errors.push(ValidationError::new(
            FieldPath::new("spec.second"),
            Reason::new("Second"),
        ));

        // ACT
        let rendered = errors.to_string();

        // ASSERT
        assert_eq!(rendered, "spec.first: First, spec.second: Second");
    }

    #[test]
    fn spec_without_default_still_satisfies_spec_bound() {
        // ARRANGE
        let spec = NoDefaultSpec { value: 7 };

        // ACT
        let accepted = requires_spec(spec.clone());

        // ASSERT
        assert_eq!(accepted, spec);
    }
}
