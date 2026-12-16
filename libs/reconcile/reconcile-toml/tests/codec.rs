//! Codec integration tests.

#[cfg(test)]
mod tests {
    use core::any::{Any, TypeId};

    use reconcile_core::definition::{
        Definition, ValidationContext, ValidationError, ValidationErrors,
    };
    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{ApiVersion, Kind, Name};
    use reconcile_core::meta::Meta;
    use reconcile_core::registry::Registry;
    use reconcile_core::resource::Resource;
    use reconcile_core::text::{FieldPath, Reason};
    use reconcile_toml::codec::Codec;
    use reconcile_toml::errors::CodecError;
    use reconcile_toml::specs::{SpecDecoder, SpecError};

    const TEST_DEFINITION: Definition = Definition::for_resource::<TestResource>(
        ApiVersion::new("muak.dev/v1"),
        Kind::new("Test"),
        "tests",
        "test",
        validate,
    )
    .with_short_names(&["ts"]);

    static DEFINITIONS: [Definition; 1] = [TEST_DEFINITION];
    static TEST_DECODER: TestDecoder = TestDecoder;
    static DECODERS: [&dyn SpecDecoder; 1] = [&TEST_DECODER];

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct TestSpec {
        value: u32,
        limit: u32,
    }

    #[derive(Clone)]
    struct TestResource {
        meta: Meta,
        spec: TestSpec,
        status: (),
    }

    impl Resource for TestResource {
        const KIND: Kind = Kind::new("Test");

        type Spec = TestSpec;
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

    impl_any_resource!(TestResource);

    struct TestDecoder;

    impl SpecDecoder for TestDecoder {
        fn decode(&self, table: &toml::Table) -> Result<Box<dyn Any + Send + Sync>, SpecError> {
            Ok(Box::new(decode_spec(table)?))
        }

        fn type_id(&self) -> TypeId {
            TypeId::of::<TestSpec>()
        }
    }

    fn codec() -> Codec {
        Codec::new(registry(), &DECODERS)
    }

    fn decode_field(field: &'static str, item: &toml::Value) -> Result<u32, SpecError> {
        let integer = item
            .as_integer()
            .ok_or_else(|| SpecError::new(field, "expected an integer"))?;

        u32::try_from(integer).map_err(|_error| SpecError::new(field, "out of range"))
    }

    fn decode_spec(table: &toml::Table) -> Result<TestSpec, SpecError> {
        let mut value = None;
        let mut limit = None;

        for (key, item) in table {
            match key.as_str() {
                "value" => value = Some(decode_field("value", item)?),
                "limit" => limit = Some(decode_field("limit", item)?),
                _ => return Err(SpecError::new(key, "unknown field")),
            }
        }

        let value = value.ok_or_else(|| SpecError::new("value", "missing field"))?;
        let limit = limit.unwrap_or(5);

        Ok(TestSpec { value, limit })
    }

    fn registry() -> Registry {
        Registry::new(&DEFINITIONS)
    }

    fn validate(
        spec: &(dyn Any + Send + Sync),
        _context: &ValidationContext,
    ) -> Result<(), ValidationErrors> {
        let Some(spec) = spec.downcast_ref::<TestSpec>() else {
            return Err(ValidationErrors::from(ValidationError::new(
                FieldPath::new("spec"),
                Reason::new("Missing"),
            )));
        };
        let mut errors = ValidationErrors::new();
        if spec.value == 0 {
            errors.push(ValidationError::new(
                FieldPath::new("value"),
                Reason::new("Zero"),
            ));
        }
        if spec.limit > 10 {
            errors.push(ValidationError::new(
                FieldPath::new("limit"),
                Reason::new("TooLarge"),
            ));
        }

        errors.finish()
    }

    fn single_invalid(error: CodecError) -> ValidationError {
        let CodecError::Invalid { errors, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(errors.len(), 1);
        errors.iter().next().expect("one error").clone()
    }

    #[test]
    fn parse_one_document() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "first"
value = 7
"#;

        // ACT
        let documents = codec().parse(source).expect("documents");

        // ASSERT
        assert_eq!(documents.len(), 1);
        let document = &documents[0];
        assert_eq!(document.api_version, ApiVersion::new("muak.dev/v1"));
        assert_eq!(document.kind, Kind::new("Test"));
        assert_eq!(document.name, Name::new("first").expect("name"));
        assert_eq!(
            document.spec.downcast_ref::<TestSpec>(),
            Some(&TestSpec { value: 7, limit: 5 })
        );
    }

    #[test]
    fn parse_two_documents() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "first"
value = 1

[[test]]
name = "second"
value = 2
"#;

        // ACT
        let documents = codec().parse(source).expect("documents");

        // ASSERT
        assert_eq!(documents.len(), 2);
        assert_eq!(documents[0].name, Name::new("first").expect("name"));
        assert_eq!(documents[1].name, Name::new("second").expect("name"));
    }

    #[test]
    fn plural_and_short_table_names_resolve() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[tests]]
name = "plural"
value = 1

[[ts]]
name = "short"
value = 2
"#;

        // ACT
        let documents = codec().parse(source).expect("documents");

        // ASSERT
        assert_eq!(documents.len(), 2);
        assert_eq!(documents[0].kind, Kind::new("Test"));
        assert_eq!(documents[1].kind, Kind::new("Test"));
    }

    #[test]
    fn duplicate_name_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "same"
value = 1

[[test]]
name = "same"
value = 2
"#;

        // ACT
        let error = codec().parse(source).expect_err("duplicate");

        // ASSERT
        assert_eq!(
            error,
            CodecError::Duplicate {
                kind: Kind::new("Test"),
                name: Name::new("same").expect("name"),
            }
        );
    }

    #[test]
    fn duplicate_across_table_spellings_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "same"
value = 1

[[tests]]
name = "same"
value = 2
"#;

        // ACT
        let error = codec().parse(source).expect_err("duplicate");

        // ASSERT
        assert_eq!(
            error,
            CodecError::Duplicate {
                kind: Kind::new("Test"),
                name: Name::new("same").expect("name"),
            }
        );
    }

    #[test]
    fn unknown_table_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[missing]]
name = "first"
value = 1
"#;

        // ACT
        let error = codec().parse(source).expect_err("unknown table");

        // ASSERT
        assert_eq!(
            error,
            CodecError::UnknownTable {
                table: String::from("missing"),
            }
        );
    }

    #[test]
    fn unknown_field_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "first"
value = 1
extra = true
"#;

        // ACT
        let error = codec().parse(source).expect_err("unknown field");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "extra");
        assert_eq!(error.reason.as_str(), "unknown field");
    }

    #[test]
    fn invalid_spec_fails_validation() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "first"
value = 0
"#;

        // ACT
        let error = codec().parse(source).expect_err("invalid spec");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "value");
        assert_eq!(error.reason.as_str(), "Zero");
    }

    #[test]
    fn invalid_spec_reports_every_failure() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "first"
value = 0
limit = 11
"#;

        // ACT
        let error = codec().parse(source).expect_err("invalid spec");

        // ASSERT
        let CodecError::Invalid { document, errors } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert!(document.contains("Test"));
        assert!(document.contains("first"));
        assert_eq!(errors.len(), 2);
        let rendered: Vec<_> = errors
            .iter()
            .map(|error| (error.field.as_str(), error.reason.as_str()))
            .collect();
        assert_eq!(rendered, vec![("value", "Zero"), ("limit", "TooLarge")]);
    }

    #[test]
    fn missing_name_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
value = 1
"#;

        // ACT
        let error = codec().parse(source).expect_err("missing name");

        // ASSERT
        assert_eq!(
            error,
            CodecError::MissingField {
                document: String::from("test"),
                field: "name",
            }
        );
    }

    #[test]
    fn non_string_name_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = 7
value = 1
"#;

        // ACT
        let error = codec().parse(source).expect_err("non string name");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "name");
        assert_eq!(error.reason.as_str(), "expected a string");
    }

    #[test]
    fn empty_name_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = ""
value = 1
"#;

        // ACT
        let error = codec().parse(source).expect_err("empty name");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "name");
    }

    #[test]
    fn overlong_name_fails() {
        // ARRANGE
        let name = "a".repeat(64);
        let source = format!(
            r#"
api_version = "muak.dev/v1"

[[test]]
name = "{name}"
value = 1
"#
        );

        // ACT
        let error = codec().parse(&source).expect_err("overlong name");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "name");
    }

    #[test]
    fn non_string_api_version_fails() {
        // ARRANGE
        let source = r#"
api_version = 7

[[test]]
name = "first"
value = 1
"#;

        // ACT
        let error = codec().parse(source).expect_err("non string api version");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "api_version");
        assert_eq!(error.reason.as_str(), "expected a string");
    }

    #[test]
    fn missing_api_version_fails() {
        // ARRANGE
        let source = r#"
[[test]]
name = "first"
value = 1
"#;

        // ACT
        let error = codec().parse(source).expect_err("missing api version");

        // ASSERT
        assert_eq!(error, CodecError::MissingApiVersion);
    }

    #[test]
    fn wrong_api_version_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v2"

[[test]]
name = "first"
value = 1
"#;

        // ACT
        let error = codec().parse(source).expect_err("wrong api version");

        // ASSERT
        assert_eq!(
            error,
            CodecError::UnknownVersion {
                table: String::from("test"),
                api_version: String::from("muak.dev/v2"),
            }
        );
    }

    #[test]
    fn syntax_error_fails() {
        // ARRANGE
        let source = "api_version = ";

        // ACT
        let error = codec().parse(source).expect_err("syntax error");

        // ASSERT
        let CodecError::Parse { message } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert!(message.contains("line"));
    }

    #[test]
    fn non_table_entry_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

test = [1]
"#;

        // ACT
        let error = codec().parse(source).expect_err("non table entry");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "table");
        assert_eq!(error.reason.as_str(), "expected a table");
    }

    #[test]
    fn non_array_table_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[test]
name = "a"
"#;

        // ACT
        let error = codec().parse(source).expect_err("non array table");

        // ASSERT
        let error = single_invalid(error);
        assert_eq!(error.field.as_str(), "table");
        assert_eq!(error.reason.as_str(), "expected an array of tables");
    }

    #[test]
    fn missing_decoder_fails() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "first"
value = 1
"#;
        let codec = Codec::new(registry(), &[]);

        // ACT
        let error = codec.parse(source).expect_err("missing decoder");

        // ASSERT
        assert_eq!(
            error,
            CodecError::NoDecoder {
                kind: Kind::new("Test"),
            }
        );
    }

    #[test]
    fn invalid_error_carries_document_identity() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[test]]
name = "first"
value = 0
"#;

        // ACT
        let error = codec().parse(source).expect_err("invalid spec");

        // ASSERT
        let CodecError::Invalid { document, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert!(document.contains("Test"));
        assert!(document.contains("first"));
    }
}
