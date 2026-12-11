//! Link TOML codec tests.

#[cfg(test)]
mod tests {
    use net_resource::codec::DECODERS;
    use net_resource::definition::{DEFINITIONS, LINK};
    use net_resource::model::{LinkKind, LinkSpec};
    use reconcile_core::registry::Registry;
    use reconcile_toml::codec::Codec;
    use reconcile_toml::errors::CodecError;

    fn codec() -> Codec {
        Codec::new(Registry::new(DEFINITIONS), &DECODERS)
    }

    #[test]
    fn parses_a_link_document() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
kind = "dummy"
up = true
mtu = 1500
"#;
        let expected = LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu: Some(1500),
        };

        // ACT
        let documents = codec().parse(source).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].kind, LINK.kind);
        assert_eq!(documents[0].name.as_str(), "muak-dummy0");
        assert_eq!(
            documents[0].spec.downcast_ref::<LinkSpec>(),
            Some(&expected)
        );
    }

    #[test]
    fn invalid_mtu_fails_through_the_codec() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
kind = "dummy"
mtu = 575
"#;

        // ACT
        let result = codec().parse(source);

        // ASSERT
        let Err(CodecError::Invalid { field, reason, .. }) = result else {
            panic!("expected an invalid document");
        };
        assert_eq!(field, "mtu");
        assert_eq!(reason, "OutOfRange");
    }

    #[test]
    fn unsupported_kind_fails_through_the_codec() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
kind = "ethernet"
"#;

        // ACT
        let result = codec().parse(source);

        // ASSERT
        let Err(CodecError::Invalid { field, .. }) = result else {
            panic!("expected an invalid document");
        };
        assert_eq!(field, "spec");
    }

    #[test]
    fn missing_kind_fails_through_the_codec() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
up = true
"#;

        // ACT
        let result = codec().parse(source);

        // ASSERT
        let Err(CodecError::Invalid { field, reason, .. }) = result else {
            panic!("expected an invalid document");
        };
        assert_eq!(field, "spec");
        assert!(reason.contains("missing field `kind`"), "{reason}");
    }

    #[test]
    fn unknown_field_fails_through_the_codec() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
kind = "dummy"
speed = 1000
"#;

        // ACT
        let result = codec().parse(source);

        // ASSERT
        let Err(CodecError::Invalid { field, .. }) = result else {
            panic!("expected an invalid document");
        };
        assert_eq!(field, "spec");
    }

    #[test]
    fn plural_and_short_names_resolve() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[links]]
name = "muak-dummy0"
kind = "dummy"

[[ln]]
name = "muak-dummy1"
kind = "dummy"
"#;

        // ACT
        let documents = codec().parse(source).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 2);
        assert_eq!(documents[0].kind, LINK.kind);
        assert_eq!(documents[1].kind, LINK.kind);
    }
}
