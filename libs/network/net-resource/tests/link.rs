//! Cross-crate TOML codec and memory store tests for the link kind.

#[cfg(test)]
mod tests {
    use net_resource::{DECODERS, LINK, LinkSpec, LinkStatus, LinkType};
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::definition::{Definition, ValidationErrors};
    use reconcile_core::key::{ApiVersion, Key, Kind, Name};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::registry::Registry;
    use reconcile_core::text::{Message, Reason};
    use reconcile_store::document::Document;
    use reconcile_store::errors::StoreError;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{Precondition, Store as _};
    use reconcile_store::updates::StatusUpdate;
    use reconcile_toml::codec::Codec;
    use reconcile_toml::errors::CodecError;

    static DEFINITIONS: [Definition; 1] = [LINK];

    fn codec() -> Codec {
        Codec::new(Registry::new(&DEFINITIONS), &DECODERS)
    }

    fn spec(mtu: Option<u32>) -> LinkSpec {
        LinkSpec {
            type_: LinkType::Dummy,
            up: true,
            mtu,
        }
    }

    fn condition() -> Condition {
        Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new("Ready"),
            message: Message::new("link is ready"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(5),
        }
    }

    fn rendered(errors: &ValidationErrors) -> Vec<(String, String)> {
        errors
            .iter()
            .map(|error| {
                (
                    error.field.as_str().to_owned(),
                    error.reason.as_str().to_owned(),
                )
            })
            .collect()
    }

    fn invalid_parts(error: CodecError) -> (String, Vec<(String, String)>) {
        let CodecError::Invalid { document, errors } = error else {
            panic!("unexpected error: {error:?}");
        };

        (document, rendered(&errors))
    }

    #[test]
    fn toml_codec_parses_link_document() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
type = "dummy"
up = true
mtu = 1500
"#;

        // ACT
        let documents = codec().parse(source).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 1);
        let document = &documents[0];
        assert_eq!(document.api_version, ApiVersion::new("muak.dev/v1"));
        assert_eq!(document.kind, Kind::new("Link"));
        assert_eq!(document.name, Name::new("muak-dummy0").unwrap());
        assert_eq!(
            document.spec.downcast_ref::<LinkSpec>(),
            Some(&spec(Some(1500)))
        );
    }

    #[test]
    fn toml_codec_applies_defaults() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
type = "dummy"
"#;

        // ACT
        let documents = codec().parse(source).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 1);
        assert_eq!(
            documents[0].spec.downcast_ref::<LinkSpec>(),
            Some(&LinkSpec {
                type_: LinkType::Dummy,
                up: false,
                mtu: None,
            })
        );
    }

    #[test]
    fn toml_codec_rejects_invalid_mtu() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
type = "dummy"
mtu = 100
"#;

        // ACT
        let error = codec().parse(source).expect_err("invalid mtu");

        // ASSERT
        assert_eq!(
            invalid_parts(error),
            (
                String::from("Link muak-dummy0"),
                vec![(String::from("mtu"), String::from("OutOfRange"))]
            )
        );
    }

    #[test]
    fn toml_codec_rejects_invalid_name() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "eth/0"
type = "dummy"
"#;

        // ACT
        let error = codec().parse(source).expect_err("invalid name");

        // ASSERT
        assert_eq!(
            invalid_parts(error),
            (
                String::from("Link eth/0"),
                vec![(String::from("name"), String::from("InvalidInterfaceName"))]
            )
        );
    }

    #[test]
    fn toml_codec_rejects_unsupported_type() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"

[[link]]
name = "eth0"
type = "ethernet"
"#;

        // ACT
        let error = codec().parse(source).expect_err("unsupported type");

        // ASSERT
        assert_eq!(
            invalid_parts(error),
            (
                String::from("Link eth0"),
                vec![(String::from("type"), String::from("unsupported type"))]
            )
        );
    }

    #[test]
    fn link_round_trips_through_memory_store() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);
        let mut store = MemoryStore::new(registry);
        let api_version = ApiVersion::new("muak.dev/v1");
        let kind = Kind::new("Link");
        let name = Name::new("muak-dummy0").unwrap();
        let key = Key::new(kind, name);
        let document = Document::new(api_version, kind, name, spec(Some(1500)));
        let mut conditions = Set::default();
        conditions.set(condition(), Timestamp::new(5)).unwrap();
        let status = LinkStatus {
            ready: true,
            admin: true,
            mtu: Some(1500),
            conditions,
        };

        // ACT
        let applied = store.apply(&[document], Timestamp::new(5)).unwrap();
        let created = store.get(&key).unwrap().unwrap();
        let version = store
            .update_status(
                &key,
                StatusUpdate::new(Generation::new(1), status.clone()),
                Precondition::default(),
                Timestamp::new(6),
            )
            .unwrap();
        let updated = store.get(&key).unwrap().unwrap();

        // ASSERT
        assert_eq!(applied.created, vec![key]);
        assert_eq!(
            created.spec().downcast_ref::<LinkSpec>(),
            Some(&spec(Some(1500)))
        );
        assert_eq!(
            created.status().downcast_ref::<LinkStatus>(),
            Some(&LinkStatus::default())
        );
        assert_eq!(updated.status().downcast_ref::<LinkStatus>(), Some(&status));
        assert_eq!(updated.meta().resource_version, version);
        assert_eq!(updated.meta().observed_generation, Generation::new(1));
    }

    #[test]
    fn memory_store_rejects_invalid_link_spec() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);
        let mut store = MemoryStore::new(registry);
        let document = Document::new(
            ApiVersion::new("muak.dev/v1"),
            Kind::new("Link"),
            Name::new("eth/0").unwrap(),
            spec(Some(100)),
        );

        // ACT
        let error = store
            .apply(&[document], Timestamp::new(5))
            .expect_err("invalid spec");

        // ASSERT
        let StoreError::Invalid(errors) = error else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(
            rendered(&errors),
            vec![
                (String::from("name"), String::from("InvalidInterfaceName")),
                (String::from("mtu"), String::from("OutOfRange")),
            ]
        );
    }
}
