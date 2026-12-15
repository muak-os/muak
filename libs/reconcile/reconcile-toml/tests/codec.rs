//! Codec integration tests.

#[cfg(test)]
mod tests {
    use core::any::{Any, TypeId};

    use reconcile_core::any::ErasedResource;
    use reconcile_core::definition::{Definition, ValidationContext, ValidationError};
    use reconcile_core::key::{ApiVersion, Kind, Name};
    use reconcile_core::meta::Meta;
    use reconcile_core::registry::Registry;
    use reconcile_core::text::{FieldPath, Reason};
    use reconcile_toml::codec::Codec;
    use reconcile_toml::errors::CodecError;
    use reconcile_toml::specs::{SpecDecoder, SpecError};

    const TEST_DEFINITION: Definition = Definition {
        api_version: ApiVersion::new("muak.dev/v1"),
        kind: Kind::new("Test"),
        plural: "tests",
        singular: "test",
        short_names: &["ts"],
        spec_type: TypeId::of::<TestSpec>(),
        status_type: TypeId::of::<()>(),
        make,
        spec_changed,
        set_spec,
        set_status,
        validate,
        print_columns: &[],
        status: false,
        deprecated: false,
    };

    static DEFINITIONS: [Definition; 1] = [TEST_DEFINITION];
    static TEST_DECODER: TestDecoder = TestDecoder;
    static DECODERS: [&dyn SpecDecoder; 1] = [&TEST_DECODER];

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct TestSpec {
        value: u32,
    }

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

    fn decode_field(key: &str, item: &toml::Value) -> Result<u32, SpecError> {
        if key != "value" {
            return Err(SpecError::new(key, "unknown field"));
        }

        let integer = item
            .as_integer()
            .ok_or_else(|| SpecError::new("value", "expected an integer"))?;

        u32::try_from(integer).map_err(|_error| SpecError::new("value", "out of range"))
    }

    fn decode_spec(table: &toml::Table) -> Result<TestSpec, SpecError> {
        let mut value = None;

        for (key, item) in table {
            value = Some(decode_field(key, item)?);
        }

        let value = value.ok_or_else(|| SpecError::new("value", "missing field"))?;

        Ok(TestSpec { value })
    }

    fn make(_meta: Meta, _spec: &(dyn Any + Send + Sync)) -> Option<Box<dyn ErasedResource>> {
        None
    }

    fn registry() -> Registry {
        Registry::new(&DEFINITIONS)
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
        spec: &(dyn Any + Send + Sync),
        _context: &ValidationContext,
    ) -> Result<(), ValidationError> {
        let Some(spec) = spec.downcast_ref::<TestSpec>() else {
            return Err(ValidationError::new(
                FieldPath::new("spec"),
                Reason::new("Missing"),
            ));
        };

        if spec.value == 0 {
            return Err(ValidationError::new(
                FieldPath::new("value"),
                Reason::new("Zero"),
            ));
        }

        Ok(())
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
            Some(&TestSpec { value: 7 })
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
        let CodecError::Invalid { field, reason, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "extra");
        assert_eq!(reason, "unknown field");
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
        let CodecError::Invalid { field, reason, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "value");
        assert_eq!(reason, "Zero");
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
        let CodecError::Invalid { field, reason, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "name");
        assert_eq!(reason, "expected a string");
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
        let CodecError::Invalid { field, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "name");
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
        let CodecError::Invalid { field, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "name");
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
        let CodecError::Invalid { field, reason, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "api_version");
        assert_eq!(reason, "expected a string");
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
        let CodecError::Invalid { field, reason, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "table");
        assert_eq!(reason, "expected a table");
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
        let CodecError::Invalid { field, reason, .. } = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(field, "table");
        assert_eq!(reason, "expected an array of tables");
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
