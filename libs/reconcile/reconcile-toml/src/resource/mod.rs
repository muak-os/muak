//! Server-side resource instance document parsing.

mod entry;

use reconcile_core::meta::{Cardinality, ResourceDocument};
use reconcile_core::registry::Registry;
use reconcile_core::text::Reason;
use serde_json::{Map, Value};

use crate::convert::parse_value;
use crate::failure::{CodecError, ResourceFileError};

const MANIFEST_API_VERSION: &str = "muak.dev/v1";
const DEFINITION_MESSAGE: &str =
    "definitions are not accepted in resource files; resource instances only";
const EXTENSION_MESSAGE: &str =
    "extension metadata is not accepted in resource files; resource instances only";

pub(super) fn parse_file(
    source: &str,
    registry: &Registry,
) -> Result<Vec<ResourceDocument>, ResourceFileError> {
    let Value::Object(root) = parse_value(source)? else {
        return Err(CodecError::at("", "resource document must be a table").into());
    };
    let api_version = required_string(&root, "api_version")?.to_owned();
    reject_manifest(&root, &api_version, registry)?;
    let version_known = registry
        .definitions()
        .iter()
        .any(|definition| definition.api_version == api_version);
    if !version_known {
        return Err(ResourceFileError::invalid(
            None,
            "api_version",
            Reason::new("UnknownApiVersion"),
        ));
    }
    let mut documents = Vec::new();
    for (key, raw) in root {
        if key == "api_version" {
            continue;
        }
        let Some(definition) = registry.by_collection(&api_version, &key) else {
            return Err(ResourceFileError::invalid(
                None,
                "kind",
                Reason::new("UnknownKind"),
            ));
        };
        match definition.cardinality() {
            Cardinality::Many => entry::parse_many(raw, &key, definition, &mut documents)?,
            Cardinality::Single => entry::parse_single(raw, &key, definition, &mut documents)?,
        }
    }

    Ok(documents)
}

fn reject_manifest(
    root: &Map<String, Value>,
    api_version: &str,
    registry: &Registry,
) -> Result<(), ResourceFileError> {
    for (key, value) in root {
        if key == "api_version" || registry.by_collection(api_version, key).is_some() {
            continue;
        }
        let message = match key.as_str() {
            "definition" if value.is_array() || value.is_object() => DEFINITION_MESSAGE,
            "controller" | "executor" if value.is_object() => EXTENSION_MESSAGE,
            "name" if api_version == MANIFEST_API_VERSION && value.is_string() => EXTENSION_MESSAGE,
            _ => continue,
        };
        return Err(CodecError::at(key, message).into());
    }

    Ok(())
}

fn required_string<'a>(root: &'a Map<String, Value>, field: &str) -> Result<&'a str, CodecError> {
    let Some(raw) = root.get(field) else {
        return Err(CodecError::at(field, "missing field"));
    };
    let Some(text) = raw.as_str() else {
        return Err(CodecError::at(field, "expected a string"));
    };

    Ok(text)
}

#[cfg(test)]
mod tests {
    use reconcile_core::definition::Definition;
    use reconcile_core::registry::Registry;
    use serde_json::json;

    use crate::failure::{CodecError, ResourceFileError};
    use crate::parse_resource_file;

    fn registry() -> Registry {
        let document = json!({
            "api_version": "muak.dev/v1",
            "definition": [
                {
                    "api_version": "network.muak.dev/v1alpha1",
                    "kind": "Link",
                    "plural": "links",
                    "singular": "link",
                    "short_names": ["ln"],
                    "cardinality": "many",
                    "spec_schema": {"type": "object"}
                },
                {
                    "api_version": "network.muak.dev/v1alpha1",
                    "kind": "Device",
                    "plural": "devices",
                    "singular": "device",
                    "short_names": ["dev"],
                    "cardinality": "single",
                    "spec_schema": {"type": "object"}
                },
                {
                    "api_version": "other.muak.dev/v1",
                    "kind": "Widget",
                    "plural": "widgets",
                    "singular": "widget",
                    "spec_schema": {"type": "object"}
                }
            ]
        });
        let definitions = Definition::parse_document(&document).unwrap();

        Registry::from_definitions(definitions).unwrap()
    }

    fn alias_registry() -> Registry {
        let document = json!({
            "api_version": "muak.dev/v1",
            "definition": [{
                "api_version": "alias.muak.dev/v1",
                "kind": "Manifest",
                "plural": "definition",
                "singular": "controller",
                "short_names": ["executor"],
                "cardinality": "many",
                "spec_schema": {"type": "object"}
            }]
        });
        let definitions = Definition::parse_document(&document).unwrap();

        Registry::from_definitions(definitions).unwrap()
    }

    fn bad_request(error: ResourceFileError) -> CodecError {
        match error {
            ResourceFileError::BadRequest(error) => error,
            other @ ResourceFileError::Invalid { .. } => {
                panic!("expected bad request, got {other:?}")
            }
        }
    }

    fn invalid_single(error: ResourceFileError) -> (Option<String>, String, String) {
        match error {
            ResourceFileError::Invalid { document, errors } => {
                let mut errors = errors.iter();
                let error = errors.next().expect("expected one validation error");
                assert!(errors.next().is_none());
                (
                    document,
                    String::from(error.field.as_str()),
                    String::from(error.reason.as_str()),
                )
            }
            other @ ResourceFileError::BadRequest(_) => {
                panic!("expected invalid failure, got {other:?}")
            }
        }
    }

    #[test]
    fn parses_many_entries_in_source_order_and_excludes_name_from_spec() {
        // ARRANGE
        let source = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "first"
type = "dummy"
up = true
mtu = 1500

[[links]]
name = "second"
type = "dummy"
tags = ["a", "b"]

[links.limits]
mtu = 1500
ports = [80, 443]

[[links.rules]]
name = "rule-one"
values = [1, 2]

[[links.rules]]
name = "rule-two"
values = []
"#;

        // ACT
        let documents = parse_resource_file(source, &registry()).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 2);
        assert_eq!(documents[0].api_version, "network.muak.dev/v1alpha1");
        assert_eq!(documents[0].kind, "Link");
        assert_eq!(documents[0].name.as_str(), "first");
        assert!(documents[0].spec.get("name").is_none());
        assert_eq!(
            documents[0]
                .spec
                .get("mtu")
                .and_then(serde_json::Value::as_i64),
            Some(1500)
        );
        assert_eq!(documents[1].name.as_str(), "second");
        assert!(documents[1].spec.get("name").is_none());
        assert_eq!(
            documents[1]
                .spec
                .get("limits")
                .and_then(|limits| limits.get("ports"))
                .and_then(serde_json::Value::as_array)
                .map(Vec::len),
            Some(2)
        );
        let rules = documents[1]
            .spec
            .get("rules")
            .and_then(serde_json::Value::as_array)
            .unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(
            rules[0].get("name").and_then(serde_json::Value::as_str),
            Some("rule-one")
        );
        assert_eq!(
            rules[1]
                .get("values")
                .and_then(serde_json::Value::as_array)
                .map(Vec::len),
            Some(0)
        );
    }

    #[test]
    fn parses_single_cardinality_and_rejects_wrong_shapes() {
        // ARRANGE
        let single = "api_version = \"network.muak.dev/v1alpha1\"\n\n[devices]\nname = \"dev0\"\nmtu = 1500\n";
        let many_as_table =
            "api_version = \"network.muak.dev/v1alpha1\"\n\n[links]\nname = \"one\"\n";
        let single_as_array =
            "api_version = \"network.muak.dev/v1alpha1\"\n\n[[devices]]\nname = \"one\"\n";
        let many_non_table = "api_version = \"network.muak.dev/v1alpha1\"\n\nlinks = [1]\n";

        // ACT
        let documents = parse_resource_file(single, &registry()).unwrap();
        let table_error = bad_request(parse_resource_file(many_as_table, &registry()).unwrap_err());
        let array_error =
            bad_request(parse_resource_file(single_as_array, &registry()).unwrap_err());
        let entry_error =
            bad_request(parse_resource_file(many_non_table, &registry()).unwrap_err());

        // ASSERT
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].kind, "Device");
        assert_eq!(documents[0].name.as_str(), "dev0");
        assert_eq!(table_error.context, "links");
        assert!(table_error.message.contains("expected an array of tables"));
        assert_eq!(array_error.context, "devices");
        assert!(array_error.message.contains("expected a table"));
        assert_eq!(entry_error.context, "links[0]");
        assert!(
            entry_error
                .message
                .contains("resource entry must be a table")
        );
    }

    #[test]
    fn resolves_plural_singular_and_short_names() {
        // ARRANGE
        let registry = registry();
        let aliases = ["links", "link", "ln"];

        // ACT
        let results: Vec<(String, String)> = aliases
            .iter()
            .map(|alias| {
                let source = format!(
                    "api_version = \"network.muak.dev/v1alpha1\"\n\n[[{alias}]]\nname = \"one\"\n"
                );
                let documents = parse_resource_file(&source, &registry).unwrap();
                (documents[0].api_version.clone(), documents[0].kind.clone())
            })
            .collect();
        let single = parse_resource_file(
            "api_version = \"network.muak.dev/v1alpha1\"\n\n[dev]\nname = \"dev0\"\n",
            &registry,
        )
        .unwrap();

        // ASSERT
        assert_eq!(
            results,
            vec![
                (
                    String::from("network.muak.dev/v1alpha1"),
                    String::from("Link")
                ),
                (
                    String::from("network.muak.dev/v1alpha1"),
                    String::from("Link")
                ),
                (
                    String::from("network.muak.dev/v1alpha1"),
                    String::from("Link")
                ),
            ]
        );
        assert_eq!(single[0].kind, "Device");
        assert_eq!(single[0].name.as_str(), "dev0");
    }

    #[test]
    fn processes_top_level_tables_in_byte_lexicographic_order() {
        // ARRANGE
        let source = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "zeta"

[[links]]
name = "alpha"

[devices]
name = "device-a"
"#;

        // ACT
        let documents = parse_resource_file(source, &registry()).unwrap();
        let identities: Vec<(&str, &str)> = documents
            .iter()
            .map(|document| (document.kind.as_str(), document.name.as_str()))
            .collect();

        // ASSERT
        assert_eq!(
            identities,
            vec![("Device", "device-a"), ("Link", "zeta"), ("Link", "alpha")]
        );
    }

    #[test]
    fn rejects_missing_malformed_and_unknown_documents() {
        // ARRANGE
        let missing_version = "[[links]]\nname = \"one\"\n";
        let malformed = "api_version = \n";
        let unknown_version =
            "api_version = \"unknown.muak.dev/v1\"\n\n[[links]]\nname = \"one\"\n";
        let unknown_table =
            "api_version = \"network.muak.dev/v1alpha1\"\n\n[[widgets]]\nname = \"one\"\n";
        let wrong_version_table =
            "api_version = \"other.muak.dev/v1\"\n\n[[links]]\nname = \"one\"\n";

        // ACT
        let missing = bad_request(parse_resource_file(missing_version, &registry()).unwrap_err());
        let malformed_error = bad_request(parse_resource_file(malformed, &registry()).unwrap_err());
        let version =
            invalid_single(parse_resource_file(unknown_version, &registry()).unwrap_err());
        let table = invalid_single(parse_resource_file(unknown_table, &registry()).unwrap_err());
        let mismatch =
            invalid_single(parse_resource_file(wrong_version_table, &registry()).unwrap_err());

        // ASSERT
        assert_eq!(missing.context, "api_version");
        assert_eq!(missing.message, "missing field");
        assert_eq!(malformed_error.context, "");
        assert!(malformed_error.message.contains("TOML parse error"));
        assert_eq!(
            version,
            (
                None,
                String::from("api_version"),
                String::from("UnknownApiVersion")
            )
        );
        assert_eq!(
            table,
            (None, String::from("kind"), String::from("UnknownKind"))
        );
        assert_eq!(
            mismatch,
            (None, String::from("kind"), String::from("UnknownKind"))
        );
    }

    #[test]
    fn rejects_duplicate_documents_with_document_context() {
        // ARRANGE
        let source = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "dup"

[[link]]
name = "dup"
"#;

        // ACT
        let error = parse_resource_file(source, &registry()).unwrap_err();
        let rendered = format!("{error}");
        let classified = invalid_single(error);

        // ASSERT
        assert_eq!(
            classified,
            (
                Some(String::from("Link dup")),
                String::from("name"),
                String::from("Duplicate")
            )
        );
        assert_eq!(rendered, "Link dup: name: Duplicate");
    }

    #[test]
    fn rejects_definition_and_extension_documents() {
        // ARRANGE
        let definition = r#"
api_version = "muak.dev/v1"

[[definition]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"

[definition.spec_schema]
type = "object"
"#;
        let definition_table = "api_version = \"muak.dev/v1\"\n\n[definition]\nkind = \"Link\"\n";
        let extension = r#"
api_version = "muak.dev/v1"
name = "network"

[controller]
name = "network-controller"
binary = "/sbin/network-controller"
service = "network-controller.service"
kinds = ["network.muak.dev/v1alpha1/Link"]

[executor]
name = "network-executor"
binary = "/sbin/network-executor"
service = "network-executor.service"
kinds = ["network.muak.dev/v1alpha1/Link"]
"#;
        let named = "api_version = \"muak.dev/v1\"\nname = \"network\"\n";

        // ACT
        let definition_error =
            bad_request(parse_resource_file(definition, &registry()).unwrap_err());
        let table_error =
            bad_request(parse_resource_file(definition_table, &registry()).unwrap_err());
        let extension_error = bad_request(parse_resource_file(extension, &registry()).unwrap_err());
        let name_error = bad_request(parse_resource_file(named, &registry()).unwrap_err());
        let executor_error = bad_request(
            parse_resource_file(
                "api_version = \"muak.dev/v1\"\n[executor]\nname = \"e\"\n",
                &registry(),
            )
            .unwrap_err(),
        );

        // ASSERT
        assert_eq!(definition_error.context, "definition");
        assert!(definition_error.message.contains("resource instances only"));
        assert_eq!(table_error.context, "definition");
        assert!(table_error.message.contains("resource instances only"));
        assert_eq!(extension_error.context, "controller");
        assert!(extension_error.message.contains("resource instances only"));
        assert_eq!(name_error.context, "name");
        assert!(name_error.message.contains("resource instances only"));
        assert_eq!(executor_error.context, "executor");
        assert!(executor_error.message.contains("resource instances only"));
    }

    #[test]
    fn rejects_only_manifest_shaped_unresolved_tables() {
        // ARRANGE
        let scalar_controller = "api_version = \"network.muak.dev/v1alpha1\"\ncontroller = 1\n";
        let scalar_definition = "api_version = \"network.muak.dev/v1alpha1\"\ndefinition = 1\n";
        let named = "api_version = \"network.muak.dev/v1alpha1\"\nname = \"one\"\n";

        // ACT
        let controller_error =
            invalid_single(parse_resource_file(scalar_controller, &registry()).unwrap_err());
        let definition_error =
            invalid_single(parse_resource_file(scalar_definition, &registry()).unwrap_err());
        let name_error = invalid_single(parse_resource_file(named, &registry()).unwrap_err());

        // ASSERT
        assert_eq!(
            controller_error,
            (None, String::from("kind"), String::from("UnknownKind"))
        );
        assert_eq!(
            definition_error,
            (None, String::from("kind"), String::from("UnknownKind"))
        );
        assert_eq!(
            name_error,
            (None, String::from("kind"), String::from("UnknownKind"))
        );
    }

    #[test]
    fn accepts_zero_document_files_and_empty_arrays() {
        // ARRANGE
        let version_only = "api_version = \"network.muak.dev/v1alpha1\"\n";
        let empty_array = "api_version = \"network.muak.dev/v1alpha1\"\nlinks = []\n";

        // ACT
        let no_tables = parse_resource_file(version_only, &registry()).unwrap();
        let no_entries = parse_resource_file(empty_array, &registry()).unwrap();

        // ASSERT
        assert_eq!(no_tables.len(), 0);
        assert_eq!(no_entries.len(), 0);
    }

    #[test]
    fn accepts_inline_array_of_tables_and_inline_single_table() {
        // ARRANGE
        let many = "api_version = \"network.muak.dev/v1alpha1\"\nlinks = [{ name = \"one\" }, { name = \"two\" }]\n";
        let single = "api_version = \"network.muak.dev/v1alpha1\"\ndevices = { name = \"dev0\" }\n";

        // ACT
        let documents = parse_resource_file(many, &registry()).unwrap();
        let singleton = parse_resource_file(single, &registry()).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 2);
        assert_eq!(documents[0].name.as_str(), "one");
        assert_eq!(documents[1].name.as_str(), "two");
        assert_eq!(singleton.len(), 1);
        assert_eq!(singleton[0].kind, "Device");
        assert_eq!(singleton[0].name.as_str(), "dev0");
    }

    #[test]
    fn accepts_resource_aliases_named_like_manifest_tables() {
        // ARRANGE
        let registry = alias_registry();
        let aliases = ["definition", "controller", "executor"];

        // ACT
        let results: Vec<String> = aliases
            .iter()
            .map(|alias| {
                let source =
                    format!("api_version = \"alias.muak.dev/v1\"\n\n[[{alias}]]\nname = \"one\"\n");
                parse_resource_file(&source, &registry).unwrap()[0]
                    .kind
                    .clone()
            })
            .collect();

        // ASSERT
        assert_eq!(
            results,
            vec![
                String::from("Manifest"),
                String::from("Manifest"),
                String::from("Manifest"),
            ]
        );
    }

    #[test]
    fn validates_entry_name_requirements_and_limits() {
        // ARRANGE
        let missing =
            "api_version = \"network.muak.dev/v1alpha1\"\n\n[[links]]\ntype = \"dummy\"\n";
        let non_string = "api_version = \"network.muak.dev/v1alpha1\"\n\n[[links]]\nname = 7\n";
        let empty = "api_version = \"network.muak.dev/v1alpha1\"\n\n[[links]]\nname = \"\"\n";
        let too_long = format!(
            "api_version = \"network.muak.dev/v1alpha1\"\n\n[[links]]\nname = \"{}\"\n",
            "a".repeat(64)
        );
        let boundary = format!(
            "api_version = \"network.muak.dev/v1alpha1\"\n\n[[links]]\nname = \"{}\"\n",
            "a".repeat(63)
        );

        // ACT
        let missing_error = bad_request(parse_resource_file(missing, &registry()).unwrap_err());
        let non_string_error =
            bad_request(parse_resource_file(non_string, &registry()).unwrap_err());
        let empty_error = invalid_single(parse_resource_file(empty, &registry()).unwrap_err());
        let long_error = invalid_single(parse_resource_file(&too_long, &registry()).unwrap_err());
        let accepted = parse_resource_file(&boundary, &registry()).unwrap();

        // ASSERT
        assert_eq!(missing_error.context, "links[0].name");
        assert_eq!(missing_error.message, "missing field");
        assert_eq!(non_string_error.context, "links[0].name");
        assert_eq!(non_string_error.message, "expected a string");
        assert_eq!(
            empty_error,
            (
                Some(String::from("Link ")),
                String::from("name"),
                String::from("name is empty")
            )
        );
        assert_eq!(
            long_error,
            (
                Some(format!("Link {}", "a".repeat(64))),
                String::from("name"),
                String::from("name is too long")
            )
        );
        assert_eq!(accepted[0].name.as_str().len(), 63);
    }

    #[test]
    fn rejects_unsupported_toml_values_with_context() {
        // ARRANGE
        let datetime = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "one"
created = 1979-05-27T07:32:00Z
"#;
        let date_only = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "one"
created = 1979-05-27
"#;
        let time_only = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "one"
created = 07:32:00
"#;
        let nonfinite = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "one"
ratio = inf
"#;
        let out_of_range = r#"
api_version = "network.muak.dev/v1alpha1"

[[links]]
name = "one"
big = 9223372036854775808
"#;

        // ACT
        let datetime_error = bad_request(parse_resource_file(datetime, &registry()).unwrap_err());
        let date_error = bad_request(parse_resource_file(date_only, &registry()).unwrap_err());
        let time_error = bad_request(parse_resource_file(time_only, &registry()).unwrap_err());
        let nonfinite_error = bad_request(parse_resource_file(nonfinite, &registry()).unwrap_err());
        let range_error = bad_request(parse_resource_file(out_of_range, &registry()).unwrap_err());

        // ASSERT
        assert_eq!(datetime_error.context, "links[0].created");
        assert!(datetime_error.message.contains("datetime"));
        assert_eq!(date_error.context, "links[0].created");
        assert!(date_error.message.contains("datetime"));
        assert_eq!(time_error.context, "links[0].created");
        assert!(time_error.message.contains("datetime"));
        assert_eq!(nonfinite_error.context, "links[0].ratio");
        assert!(nonfinite_error.message.contains("non-finite"));
        assert_eq!(range_error.context, "");
        assert!(range_error.message.contains("TOML parse error"));
        assert!(range_error.message.contains("line"));
    }
}
