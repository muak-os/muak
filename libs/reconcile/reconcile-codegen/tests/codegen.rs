//! Integration tests for definition code generation and selection.

mod common;

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::path::PathBuf;

    use super::common;

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn definition_source(body: &str) -> String {
        format!(
            "api_version = \"muak.dev/v1\"\n\n[[definition]]\napi_version = \"example.muak.dev/v1\"\nkind = \"Bad\"\nplural = \"bads\"\nsingular = \"bad\"\n\n{body}"
        )
    }

    fn temp_file(label: &str, content: &str) -> PathBuf {
        let index = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "reconcile-codegen-{label}-{}-{index}.toml",
            std::process::id()
        ));
        std::fs::write(&path, content).unwrap();

        path
    }

    #[test]
    fn generates_link_golden_output() {
        // ARRANGE
        let source = common::LINK_DEFINITION;

        // ACT
        let first = reconcile_codegen::generate(source, None).unwrap();
        let second = reconcile_codegen::generate(source, None).unwrap();

        // ASSERT
        assert_eq!(first, common::LINK_GENERATED);
        assert_eq!(second, first);
        assert!(first.contains("pub mod link {"));
        assert!(first.contains("pub const API_VERSION: &str = \"network.muak.dev/v1alpha1\";"));
        assert!(first.contains("pub const KIND: &str = \"Link\";"));
        assert!(first.contains("pub const PLURAL: &str = \"links\";"));
        assert!(first.contains("pub const SINGULAR: &str = \"link\";"));
        assert!(first.contains("pub const SHORT_NAMES: &[&str] = &[\"ln\"];"));
        assert!(first.contains("/// Generated wire types for the `link` resource."));
        assert!(first.contains("/// Resource kind name.\n    pub const KIND"));
        assert!(first.contains("/// Generated wire type `LinkSpec`."));
        assert!(first.contains("/// Schema property `\"type\"`."));
        assert!(first.contains("/// Generated wire enum `LinkSpecType`."));
        assert!(first.contains("/// Wire value `\"dummy\"`."));
        assert!(first.contains("#[serde(rename = \"dummy\")]"));
        assert!(first.contains("Dummy,"));
        assert!(first.contains("pub type_: LinkSpecType,"));
        assert!(first.contains("pub up: bool,"));
        assert!(first.contains("pub mtu: Option<i64>,"));
        assert!(first.contains("pub conditions: Vec<LinkCondition>,"));
        assert!(first.contains("pub ready: Option<bool>,"));
        assert!(first.contains("pub exists: Option<bool>,"));
        assert!(first.contains("pub admin: Option<bool>,"));
        assert!(first.contains("pub struct LinkCondition {"));
        assert!(first.contains("pub status: LinkConditionStatus,"));
        assert!(first.contains("#[serde(deny_unknown_fields)]"));
    }

    #[test]
    fn generates_widget_nested_defaults_and_extra_golden_output() {
        // ARRANGE
        let source = common::WIDGET_DEFINITION;

        // ACT
        let output = reconcile_codegen::generate(source, None).unwrap();

        // ASSERT
        assert_eq!(output, common::WIDGET_GENERATED);
        assert!(output.contains("pub extra: serde_json::Map<String, serde_json::Value>,"));
        assert!(output.contains("#[serde(flatten)]"));
        assert!(output.contains("pub struct WidgetSpecNested {"));
        assert!(output.contains("pub struct WidgetSpecItems {"));
        assert!(output.contains("/// Additional schema properties."));
        assert!(output.contains("/// Schema property `\"nested\"`."));
        assert!(output.contains("/// Generated wire enum `WidgetStatusState`."));
        assert!(output.contains("pub tags: Option<Vec<Vec<String>>>,"));
        assert!(output.contains("pub mode: WidgetSpecMode,"));
        assert!(output.contains("#[default]\n        Slow,"));
        assert!(output.contains("labels: Some(vec![String::from(\"x\")])"));
        assert!(output.contains("const fn default_widget_spec_nested_enabled() -> bool {"));
        assert!(output.contains("pub struct WidgetStatus {"));
        assert!(output.contains("pub enum WidgetStatusState {"));
        assert!(!output.contains("WidgetCondition"));
        assert!(!output.contains("conditions"));
    }

    #[test]
    fn selects_single_kind_by_kind_plural_singular_and_short_alias() {
        // ARRANGE
        let source = common::MULTI_DEFINITION;
        let aliases = ["Link", "links", "link", "ln"];

        // ACT
        let outputs: Vec<String> = aliases
            .iter()
            .map(|alias| reconcile_codegen::generate(source, Some(alias)).unwrap())
            .collect();
        let thing = reconcile_codegen::generate(source, Some("th")).unwrap();

        // ASSERT
        for output in &outputs {
            assert_eq!(output, &outputs[0]);
            assert!(output.contains("pub mod link {"));
            assert!(!output.contains("pub mod thing {"));
        }
        assert!(thing.contains("pub mod thing {"));
        assert!(!thing.contains("pub mod link {"));
    }

    #[test]
    fn generates_all_definitions_in_document_order_without_selector() {
        // ARRANGE
        let source = common::MULTI_DEFINITION;

        // ACT
        let output = reconcile_codegen::generate(source, None).unwrap();

        // ASSERT
        let link_index = output.find("pub mod link {").unwrap();
        let thing_index = output.find("pub mod thing {").unwrap();
        assert!(link_index < thing_index);
        assert!(output.contains("pub const KIND: &str = \"Link\";"));
        assert!(output.contains("pub const KIND: &str = \"Thing\";"));
        assert_eq!(output, reconcile_codegen::generate(source, None).unwrap());
    }

    #[test]
    fn reports_unknown_and_ambiguous_selectors() {
        // ARRANGE
        let source = common::MULTI_DEFINITION;
        let ambiguous_source = common::AMBIGUOUS_DEFINITION;

        // ACT
        let unknown = reconcile_codegen::generate(source, Some("vm")).unwrap_err();
        let ambiguous = reconcile_codegen::generate(ambiguous_source, Some("dup")).unwrap_err();

        // ASSERT
        assert_eq!(unknown.field, "selector");
        assert_eq!(unknown.path, "vm");
        assert!(unknown.message.contains("unknown kind selector `vm`"));
        assert_eq!(ambiguous.field, "selector");
        assert_eq!(ambiguous.path, "dup");
        assert!(ambiguous.message.contains("ambiguous kind selector `dup`"));
        assert!(ambiguous.message.contains("Alpha"));
        assert!(ambiguous.message.contains("Beta"));
    }

    #[test]
    fn rejects_non_string_enums_on_scalar_object_and_array() {
        // ARRANGE
        let scalar = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nproperties = { level = { type = \"integer\", enum = [1, 2] } }\n",
        );
        let object = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nproperties = { shape = { type = \"object\", enum = [{}] } }\n",
        );
        let array = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nproperties = { list = { type = \"array\", items = { type = \"string\" }, enum = [[\"a\"]] } }\n",
        );

        // ACT
        let scalar_error = reconcile_codegen::generate(&scalar, None).unwrap_err();
        let object_error = reconcile_codegen::generate(&object, None).unwrap_err();
        let array_error = reconcile_codegen::generate(&array, None).unwrap_err();

        // ASSERT
        for (error, path) in [
            (scalar_error, "properties.level"),
            (object_error, "properties.shape"),
            (array_error, "properties.list"),
        ] {
            assert_eq!(error.kind.as_deref(), Some("Bad"));
            assert_eq!(error.field, "spec_schema");
            assert_eq!(error.path, path);
            assert!(
                error
                    .message
                    .contains("enum is supported only on string schemas")
            );
        }
    }

    #[test]
    fn rejects_malformed_toml_and_invalid_definition_contexts() {
        // ARRANGE
        let malformed_source = "api_version = \n";
        let missing_plural = "api_version = \"muak.dev/v1\"\n\n[[definition]]\napi_version = \"example.muak.dev/v1\"\nkind = \"Bad\"\n";
        let unsupported_keyword = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nproperties = { name = { type = \"string\", pattern = \"x\" } }\n",
        );

        // ACT
        let malformed = reconcile_codegen::generate(malformed_source, None).unwrap_err();
        let missing = reconcile_codegen::generate(missing_plural, None).unwrap_err();
        let unsupported = reconcile_codegen::generate(&unsupported_keyword, None).unwrap_err();

        // ASSERT
        assert_eq!(malformed.kind, None);
        assert!(malformed.message.contains("TOML parse error"));
        assert_eq!(missing.kind, None);
        assert_eq!(missing.field, "definition[0] (Bad)");
        assert_eq!(missing.path, "plural");
        assert_eq!(missing.message, "missing field");
        assert_eq!(unsupported.field, "definition[0] (Bad)");
        assert_eq!(unsupported.path, "spec_schema.properties.name.pattern");
        assert!(
            unsupported
                .message
                .contains("unsupported schema keyword `pattern`")
        );
    }

    #[test]
    fn rejects_required_unknown_schema_extra_collision_and_duplicate_fields() {
        // ARRANGE
        let required_ghost = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nrequired = [\"ghost\"]\n",
        );
        let extra_collision = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nadditionalProperties = true\nproperties = { extra = { type = \"string\" } }\n",
        );
        let duplicate_field = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nproperties = { \"foo-bar\" = { type = \"string\" }, foo_bar = { type = \"string\" } }\n",
        );

        // ACT
        let ghost_error = reconcile_codegen::generate(&required_ghost, None).unwrap_err();
        let extra_error = reconcile_codegen::generate(&extra_collision, None).unwrap_err();
        let duplicate_error = reconcile_codegen::generate(&duplicate_field, None).unwrap_err();

        // ASSERT
        assert_eq!(ghost_error.kind.as_deref(), Some("Bad"));
        assert_eq!(ghost_error.field, "spec_schema");
        assert_eq!(ghost_error.path, "properties.ghost");
        assert!(
            ghost_error
                .message
                .contains("required property `ghost` has no schema")
        );
        assert_eq!(extra_error.kind.as_deref(), Some("Bad"));
        assert_eq!(extra_error.field, "spec_schema");
        assert!(
            extra_error
                .message
                .contains("collides with additionalProperties map field `extra`")
        );
        assert_eq!(duplicate_error.kind.as_deref(), Some("Bad"));
        assert_eq!(duplicate_error.field, "spec_schema");
        assert!(duplicate_error.message.contains("maps to duplicate field"));
    }

    #[test]
    fn generate_file_reads_definition_and_attaches_source_paths() {
        // ARRANGE
        let valid_path = temp_file("valid", common::LINK_DEFINITION);
        let malformed_path = temp_file("malformed", "api_version = \n");
        let missing_path = std::env::temp_dir().join(format!(
            "reconcile-codegen-missing-{}.toml",
            std::process::id()
        ));

        // ACT
        let from_file = reconcile_codegen::generate_file(&valid_path, Some("ln")).unwrap();
        let expected = reconcile_codegen::generate(common::LINK_DEFINITION, Some("ln")).unwrap();
        let malformed = reconcile_codegen::generate_file(&malformed_path, None).unwrap_err();
        let missing = reconcile_codegen::generate_file(&missing_path, None).unwrap_err();
        let valid_display = valid_path.display().to_string();
        let malformed_display = malformed_path.display().to_string();
        let missing_display = missing_path.display().to_string();
        let _removed_valid = std::fs::remove_file(&valid_path);
        let _removed_malformed = std::fs::remove_file(&malformed_path);

        // ASSERT
        assert_eq!(from_file, expected);
        assert!(!valid_path.exists());
        assert_eq!(malformed.file.as_deref(), Some(malformed_display.as_str()));
        assert!(malformed.message.contains("TOML parse error"));
        assert!(malformed.to_string().contains(&malformed_display));
        assert_eq!(missing.file.as_deref(), Some(missing_display.as_str()));
        assert!(missing.message.contains("failed to read definition file"));
        assert!(missing.to_string().contains(&missing_display));
        assert!(valid_display.contains("reconcile-codegen-valid-"));
    }

    #[test]
    fn rejects_colliding_default_function_names() {
        // ARRANGE
        let source = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nadditionalProperties = false\nproperties = { nested = { type = \"object\", additionalProperties = false, properties = { enabled = { type = \"boolean\", default = true } } }, nested_enabled = { type = \"boolean\", default = true } }\n",
        );

        // ACT
        let error = reconcile_codegen::generate(&source, None).unwrap_err();

        // ASSERT
        assert_eq!(error.kind.as_deref(), Some("Bad"));
        assert_eq!(error.field, "spec_schema");
        assert_eq!(error.path, "properties.nested_enabled");
        assert!(error.message.contains("property `nested_enabled`"));
        assert!(error.message.contains("default_bad_spec_nested_enabled"));
        assert!(
            error
                .message
                .contains("collides with another default function")
        );
    }

    #[test]
    fn generates_normalized_identifiers_golden_output() {
        // ARRANGE
        let source = common::NORMALIZED_DEFINITION;

        // ACT
        let output = reconcile_codegen::generate(source, None).unwrap();

        // ASSERT
        assert_eq!(output, common::NORMALIZED_GENERATED);
        assert!(output.contains(
            "#[serde(rename = \"camelCase\", default, skip_serializing_if = \"Option::is_none\")]\n        pub camel_case: Option<String>,"
        ));
        assert!(output.contains(
            "#[serde(rename = \"kebab-case\", default, skip_serializing_if = \"Option::is_none\")]\n        pub kebab_case: Option<i64>,"
        ));
        assert!(output.contains(
            "#[serde(rename = \"UPPER_NAME\", default, skip_serializing_if = \"Option::is_none\")]\n        pub upper_name: Option<bool>,"
        ));
        assert!(output.contains("pub enum ThingSpecType {"));
        assert!(
            output.contains(
                "#[serde(rename = \"fast-mode\")]\n        #[default]\n        FastMode,"
            )
        );
        assert!(output.contains("#[serde(rename = \"UPPER_VALUE\")]\n        UpperValue,"));
        assert!(!output.contains("pub camelCase:"));
        assert!(!output.contains("Fast-mode"));
    }

    #[test]
    fn renders_additional_property_object_defaults_with_json_values() {
        // ARRANGE
        let source = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nadditionalProperties = false\nproperties = { payload = { type = \"object\", additionalProperties = true, default = { flag = true, count = 3, names = [\"a\"], nested = { key = \"value\" } }, properties = { known = { type = \"string\" } } } }\n",
        );

        // ACT
        let output = reconcile_codegen::generate(&source, None).unwrap();

        // ASSERT
        assert!(output.contains("fn default_bad_spec_payload() -> BadSpecPayload {"));
        assert!(output.contains("known: None"));
        assert!(output.contains("extra: ["));
        assert!(
            output
                .contains("].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()")
        );
        assert!(output.contains("(String::from(\"flag\"), serde_json::Value::Bool(true))"));
        assert!(output.contains("(String::from(\"count\"), serde_json::Value::from(3i64))"));
        assert!(output.contains(
            "(String::from(\"names\"), serde_json::Value::Array(vec![serde_json::Value::String(String::from(\"a\"))]))"
        ));
        assert!(output.contains(
            "(String::from(\"nested\"), serde_json::Value::Object([(String::from(\"key\"), serde_json::Value::String(String::from(\"value\")))].into_iter().collect()))"
        ));
    }

    #[test]
    fn rejects_unknown_property_in_strict_object_default() {
        // ARRANGE
        let source = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nproperties = { payload = { type = \"object\", additionalProperties = false, default = { ghost = true }, properties = { known = { type = \"string\" } } } }\n",
        );

        // ACT
        let error = reconcile_codegen::generate(&source, None).unwrap_err();

        // ASSERT
        assert_eq!(error.kind, None);
        assert_eq!(error.field, "definition[0] (Bad)");
        assert_eq!(error.path, "spec_schema.properties.payload.default");
        assert!(error.message.contains("invalid default"));
        assert!(error.message.contains("ghost"));
        assert!(error.message.contains("unknown field"));
    }

    #[test]
    fn renders_nested_array_of_objects_default_expression() {
        // ARRANGE
        let source = definition_source(
            "[definition.spec_schema]\ntype = \"object\"\nadditionalProperties = false\nproperties = { servers = { type = \"array\", items = { type = \"object\", additionalProperties = false, required = [\"id\"], properties = { id = { type = \"integer\" } } }, default = [{ id = 1 }, { id = 2 }] } }\n",
        );

        // ACT
        let output = reconcile_codegen::generate(&source, None).unwrap();

        // ASSERT
        assert!(output.contains("pub struct BadSpecServers {"));
        assert!(output.contains("fn default_bad_spec_servers() -> Vec<BadSpecServers> {"));
        assert!(output.contains("vec![BadSpecServers { id: 1 }, BadSpecServers { id: 2 }]"));
    }
}
