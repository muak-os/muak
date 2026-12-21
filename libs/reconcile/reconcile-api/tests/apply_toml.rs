//! Content-type dispatch and TOML apply boundary tests.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_api::errors::ApiError;
    use reconcile_api::types::{Limits, ListQuery};
    use serde_json::json;

    use crate::common::{
        DEVICE_KIND, LINK_API, LINK_KIND, api, bad_message, expected, invalid_parts,
    };

    #[test]
    fn apply_accepts_only_toml_content_types() {
        // ARRANGE
        let api = api();
        let source = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"link0\"\ntype = \"dummy\"\n";

        // ACT
        let accepted = api
            .apply(Some("application/toml"), source.as_bytes())
            .unwrap();
        let parameters = api
            .apply(Some("Application/TOML; charset=utf-8"), source.as_bytes())
            .unwrap();
        let compact = api
            .apply(Some("application/toml;charset=utf-8"), source.as_bytes())
            .unwrap();
        let missing = bad_message(api.apply(None, source.as_bytes()).unwrap_err());
        let json_type = bad_message(
            api.apply(Some("application/json"), source.as_bytes())
                .unwrap_err(),
        );
        let text = bad_message(
            api.apply(Some("text/plain"), source.as_bytes())
                .unwrap_err(),
        );
        let empty = bad_message(api.apply(Some(""), source.as_bytes()).unwrap_err());

        // ASSERT
        assert_eq!(
            accepted["created"],
            json!([
                {"api_version": LINK_API, "kind": LINK_KIND, "name": "link0"}
            ])
        );
        assert_eq!(accepted["resource_version"], json!(1_u64));
        assert_eq!(
            parameters["updated"],
            json!([
                {"api_version": LINK_API, "kind": LINK_KIND, "name": "link0"}
            ])
        );
        assert_eq!(parameters["resource_version"], json!(1_u64));
        assert_eq!(compact["resource_version"], json!(1_u64));
        assert_eq!(missing, "missing content type: expected application/toml");
        assert_eq!(json_type, "unsupported content type: application/json");
        assert_eq!(text, "unsupported content type: text/plain");
        assert_eq!(empty, "unsupported content type: ");
    }

    #[test]
    fn apply_toml_creates_many_and_single_cardinality_resources() {
        // ARRANGE
        let api = api();
        let source = r#"
api_version = "network.reconcile.dev/v1alpha1"

[[links]]
name = "link0"
type = "dummy"
up = true
mtu = 1500

[device]
name = "dev0"
"#;

        // ACT
        let result = api
            .apply(Some("Application/TOML; charset=utf-8"), source.as_bytes())
            .unwrap();
        let link = api.get(LINK_API, "links", "link0", false).unwrap();
        let device = api.get(LINK_API, "devices", "dev0", false).unwrap();

        // ASSERT
        assert_eq!(
            result,
            json!({
                "created": [
                    {"api_version": LINK_API, "kind": DEVICE_KIND, "name": "dev0"},
                    {"api_version": LINK_API, "kind": LINK_KIND, "name": "link0"},
                ],
                "updated": [],
                "deleted": [],
                "resource_version": 2_u64,
            })
        );
        assert_eq!(
            link["spec"],
            json!({"type": "dummy", "up": true, "mtu": 1500_u64})
        );
        assert!(link["spec"].get("name").is_none());
        assert_eq!(link["status"], json!({}));
        assert_eq!(device["spec"], json!({"value": "off"}));
        assert!(device.get("status").is_none());
        assert_eq!(device["kind"], json!(DEVICE_KIND));
    }

    #[test]
    fn apply_toml_rejects_malformed_and_definition_documents_as_bad_request() {
        // ARRANGE
        let api = api();
        let missing_version = "[[links]]\nname = \"one\"\ntype = \"dummy\"\n";
        let wrong_shape = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[links]\nname = \"one\"\ntype = \"dummy\"\n";
        let wrong_single =
            "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[device]]\nname = \"dev0\"\n";
        let definition = r#"
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"
short_names = ["ln"]
status = true
conditions = true
cardinality = "many"

[name_schema]
type = "string"

[spec_schema]
type = "object"

[status_schema]
type = "object"
"#;

        // ACT
        let malformed = bad_message(
            api.apply(Some("application/toml"), b"not = toml")
                .unwrap_err(),
        );
        let missing = bad_message(
            api.apply(Some("application/toml"), missing_version.as_bytes())
                .unwrap_err(),
        );
        let shape = bad_message(
            api.apply(Some("application/toml"), wrong_shape.as_bytes())
                .unwrap_err(),
        );
        let single = bad_message(
            api.apply(Some("application/toml"), wrong_single.as_bytes())
                .unwrap_err(),
        );
        let definition_error = bad_message(
            api.apply(Some("application/toml"), definition.as_bytes())
                .unwrap_err(),
        );
        let utf8 = bad_message(
            api.apply(Some("application/toml"), &[0xff, 0xfe])
                .unwrap_err(),
        );

        // ASSERT
        assert!(malformed.contains("TOML parse error"));
        assert!(malformed.contains("not = toml"));
        assert!(missing.contains("api_version"));
        assert!(shape.contains("links"));
        assert!(shape.contains("expected an array of tables"));
        assert!(single.contains("device"));
        assert!(single.contains("expected a table"));
        assert_eq!(
            definition_error,
            "kind: definitions are not accepted in resource files; resource instances only"
        );
        assert_eq!(utf8, "TOML body is not valid UTF-8");
    }

    #[test]
    fn apply_toml_maps_unknown_kind_and_version_to_invalid() {
        // ARRANGE
        let api = api();
        let unknown_kind =
            "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[ghosts]]\nname = \"one\"\n";
        let unknown_version = "api_version = \"network.reconcile.dev/v9\"\n\n[[links]]\nname = \"one\"\ntype = \"dummy\"\n";

        // ACT
        let kind_error = invalid_parts(
            api.apply(Some("application/toml"), unknown_kind.as_bytes())
                .unwrap_err(),
        );
        let version_error = invalid_parts(
            api.apply(Some("application/toml"), unknown_version.as_bytes())
                .unwrap_err(),
        );

        // ASSERT
        assert_eq!(kind_error, (None, expected(&[("kind", "UnknownKind")])));
        assert_eq!(
            version_error,
            (None, expected(&[("api_version", "UnknownApiVersion")]))
        );
    }

    #[test]
    fn apply_toml_resolves_kind_and_version_before_base_name_validation() {
        // ARRANGE
        let api = api();
        let raw_name = "x".repeat(64);
        let unknown_kind =
            format!("api_version = \"{LINK_API}\"\n\n[[ghosts]]\nname = \"{raw_name}\"\n");
        let unknown_version = format!(
            "api_version = \"network.reconcile.dev/v2\"\n\n[[links]]\nname = \"{raw_name}\"\ntype = \"dummy\"\n"
        );

        // ACT
        let kind_error = invalid_parts(
            api.apply(Some("application/toml"), unknown_kind.as_bytes())
                .unwrap_err(),
        );
        let version_error = invalid_parts(
            api.apply(Some("application/toml"), unknown_version.as_bytes())
                .unwrap_err(),
        );

        // ASSERT
        assert_eq!(kind_error, (None, expected(&[("kind", "UnknownKind")])));
        assert_eq!(
            version_error,
            (None, expected(&[("api_version", "UnknownApiVersion")]))
        );
    }

    #[test]
    fn apply_toml_maps_name_duplicate_and_spec_errors_to_documented_invalid() {
        // ARRANGE
        let api = api();
        let bad_name = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"bad/name\"\ntype = \"dummy\"\n";
        let empty_base_name = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"\"\ntype = \"dummy\"\n";
        let long_schema_name = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"abcdefghijklmnop\"\ntype = \"dummy\"\n";
        let base_long_name = format!(
            "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"{}\"\ntype = \"dummy\"\n",
            "x".repeat(64)
        );
        let duplicate = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"dup\"\ntype = \"dummy\"\n\n[[links]]\nname = \"dup\"\ntype = \"dummy\"\n";
        let bad_spec = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"bad\"\ntype = \"dummy\"\nextra = true\n";
        let missing_type =
            "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"link0\"\n";

        // ACT
        let bad_name_error = invalid_parts(
            api.apply(Some("application/toml"), bad_name.as_bytes())
                .unwrap_err(),
        );
        let empty_base_error = invalid_parts(
            api.apply(Some("application/toml"), empty_base_name.as_bytes())
                .unwrap_err(),
        );
        let long_schema_error = invalid_parts(
            api.apply(Some("application/toml"), long_schema_name.as_bytes())
                .unwrap_err(),
        );
        let base_long_error = invalid_parts(
            api.apply(Some("application/toml"), base_long_name.as_bytes())
                .unwrap_err(),
        );
        let duplicate_error = invalid_parts(
            api.apply(Some("application/toml"), duplicate.as_bytes())
                .unwrap_err(),
        );
        let spec_error = invalid_parts(
            api.apply(Some("application/toml"), bad_spec.as_bytes())
                .unwrap_err(),
        );
        let missing_error = invalid_parts(
            api.apply(Some("application/toml"), missing_type.as_bytes())
                .unwrap_err(),
        );
        let listed = api.list(LINK_API, "links", ListQuery::default()).unwrap();

        // ASSERT
        assert_eq!(
            bad_name_error,
            (
                Some(String::from("Link bad/name")),
                expected(&[("name", "forbidden character")])
            )
        );
        assert_eq!(
            empty_base_error,
            (
                Some(String::from("Link ")),
                expected(&[("name", "name is empty")])
            )
        );
        assert_eq!(
            long_schema_error,
            (
                Some(String::from("Link abcdefghijklmnop")),
                expected(&[("name", "too long")])
            )
        );
        assert_eq!(
            base_long_error,
            (
                Some(format!("Link {}", "x".repeat(64))),
                expected(&[("name", "name is too long")])
            )
        );
        assert_eq!(
            duplicate_error,
            (
                Some(String::from("Link dup")),
                expected(&[("name", "Duplicate")])
            )
        );
        assert_eq!(
            spec_error,
            (
                Some(String::from("Link bad")),
                expected(&[("extra", "unknown field")])
            )
        );
        assert_eq!(
            missing_error,
            (
                Some(String::from("Link link0")),
                expected(&[("type", "missing field")])
            )
        );
        assert_eq!(listed["items"], json!([]));
    }

    #[test]
    fn apply_toml_rejects_duplicate_document_across_aliases() {
        // ARRANGE
        let api = api();
        let duplicate_aliases = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[links]]\nname = \"dup\"\ntype = \"dummy\"\n\n[[ln]]\nname = \"dup\"\ntype = \"dummy\"\n";

        // ACT
        let error = invalid_parts(
            api.apply(Some("application/toml"), duplicate_aliases.as_bytes())
                .unwrap_err(),
        );

        // ASSERT
        assert_eq!(
            error,
            (
                Some(String::from("Link dup")),
                expected(&[("name", "Duplicate")])
            )
        );
    }

    #[test]
    fn apply_toml_respects_the_body_limit() {
        // ARRANGE
        let api = api().with_limits(Limits {
            max_body_bytes: 16,
            max_list_limit: 10,
        });
        let source = "api_version = \"network.reconcile.dev/v1alpha1\"\n";

        // ACT
        let error = api
            .apply(Some("application/toml"), source.as_bytes())
            .unwrap_err();

        // ASSERT
        assert_eq!(error, ApiError::RequestTooLarge);
    }
}
