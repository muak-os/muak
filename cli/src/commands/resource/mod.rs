//! Resource commands routed through `apid` to the reconciled gRPC service.

pub(crate) mod apply;
pub(crate) mod delete;
pub(crate) mod describe;
pub(crate) mod get;
mod render;
mod view;
pub(crate) mod watch;

use anyhow::{Context as _, Result};
use reconcile_client::catalog::{Catalog, ResolvedKind};
use reconcile_client::error::ResolveError;
use serde_json::Value;
use tonic::transport::Channel;

use crate::client::reconcile_service::GetCatalogRequest;
use crate::client::reconcile_service::reconcile_service_client::ReconcileServiceClient;

/// Resolves a collection alias to a kind through the server catalog.
///
/// # Errors
///
/// Returns transport, catalog decoding or unknown resource errors.
pub(crate) async fn resolve(
    client: &mut ReconcileServiceClient<Channel>,
    alias: &str,
) -> Result<ResolvedKind> {
    let response = client.get_catalog(GetCatalogRequest {}).await?;
    resolve_from_catalog(&response.into_inner().catalog_json, alias)
}

fn resolve_from_catalog(catalog_json: &str, alias: &str) -> Result<ResolvedKind> {
    let value: Value = serde_json::from_str(catalog_json).context("invalid catalog JSON")?;
    let catalog = Catalog::parse(&value)?;
    let kind = catalog
        .resolve_alias(alias)
        .ok_or_else(|| ResolveError::UnknownAlias(alias.to_owned()))?;

    Ok(kind.clone())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::resolve_from_catalog;

    const FORBIDDEN_KINDS: [&str; 3] = ["network", "net-controller", "net-resource"];

    fn strip_comments(manifest: &str) -> String {
        manifest
            .lines()
            .map(|line| line.split_once('#').map_or(line, |(code, _)| code))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn dependency_table_kind(header: &str) -> Option<&str> {
        let inner = header.strip_prefix('[')?.strip_suffix(']')?.trim();
        let (section, name) = inner.split_once('.')?;
        if matches!(
            section.trim(),
            "dependencies" | "dev-dependencies" | "build-dependencies"
        ) {
            return Some(name.trim().trim_matches('"'));
        }

        None
    }

    fn has_kind_dependency(manifest: &str) -> bool {
        let mut dependency_section = false;

        manifest
            .lines()
            .any(|line| line_has_forbidden_dependency(line, &mut dependency_section))
    }

    fn line_has_forbidden_dependency(line: &str, dependency_section: &mut bool) -> bool {
        let trimmed = line.trim();
        if let Some(kind) = dependency_table_kind(trimmed) {
            *dependency_section = true;

            return FORBIDDEN_KINDS.contains(&kind);
        }
        *dependency_section = *dependency_section && !trimmed.starts_with('[');
        line_has_kind_dependency(trimmed, &FORBIDDEN_KINDS)
            || (*dependency_section && package_line_matches(trimmed, &FORBIDDEN_KINDS))
    }

    fn line_has_kind_dependency(line: &str, kinds: &[&str]) -> bool {
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        let key = key.trim().trim_matches('"');
        if kinds.contains(&key) {
            return true;
        }
        let compact = value.replace([' ', '\t'], "");

        kinds
            .iter()
            .any(|kind| compact.contains(&format!("package=\"{kind}\"")))
    }

    fn package_line_matches(line: &str, kinds: &[&str]) -> bool {
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        if key.trim() != "package" {
            return false;
        }
        let package = value.trim().trim_matches('"');

        kinds.contains(&package)
    }

    fn catalog_json() -> String {
        json!({
            "kinds": [{
                "api_version": "network.muak.dev/v1alpha1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "short_names": ["ln"],
                "status": true,
                "conditions": true,
                "cardinality": "many",
                "print_columns": ["Ready", "Admin"],
            }],
        })
        .to_string()
    }

    #[test]
    fn manifest_has_no_direct_kind_crate_dependency() {
        // ARRANGE
        let manifest = strip_comments(include_str!("../../../Cargo.toml"));

        // ACT
        let has_kind_dependency = has_kind_dependency(&manifest);

        // ASSERT
        assert!(!has_kind_dependency);
    }

    #[test]
    fn kind_dependency_detection_handles_comments_and_renames() {
        // ARRANGE
        let commented = strip_comments(
            "# net-resource = { workspace = true }\nreconciled = { workspace = true }\n",
        );
        let renamed = strip_comments("links = { package = \"net-resource\", workspace = true }\n");
        let controller_renamed =
            strip_comments("controller = { package = \"net-controller\", workspace = true }\n");
        let direct = strip_comments("net-controller = { workspace = true }\n");
        let network = strip_comments("network = { workspace = true }\n");

        // ACT
        let commented_has = has_kind_dependency(&commented);
        let renamed_has = has_kind_dependency(&renamed);
        let controller_renamed_has = has_kind_dependency(&controller_renamed);
        let direct_has = has_kind_dependency(&direct);
        let network_has = has_kind_dependency(&network);

        // ASSERT
        assert!(!commented_has);
        assert!(renamed_has);
        assert!(controller_renamed_has);
        assert!(direct_has);
        assert!(network_has);
    }

    #[test]
    fn table_style_kind_dependencies_are_detected() {
        // ARRANGE
        let direct_tables = [
            strip_comments("[dependencies.network]\nversion = \"1\"\n"),
            strip_comments("[dev-dependencies.net-controller]\nversion = \"1\"\n"),
            strip_comments("[build-dependencies.net-resource]\nversion = \"1\"\n"),
        ];
        let renamed_table = strip_comments("[dependencies.links]\npackage = \"net-resource\"\n");
        let commented_table =
            strip_comments("[dependencies.links]\n# package = \"net-resource\"\n");
        let unrelated_table = strip_comments("[dependencies.reconciled]\nversion = \"1\"\n");

        // ACT
        let direct_results = direct_tables.map(|table| has_kind_dependency(&table));
        let renamed_has = has_kind_dependency(&renamed_table);
        let commented_has = has_kind_dependency(&commented_table);
        let unrelated_has = has_kind_dependency(&unrelated_table);

        // ASSERT
        assert_eq!(direct_results, [true, true, true]);
        assert!(renamed_has);
        assert!(!commented_has);
        assert!(!unrelated_has);
    }

    #[test]
    fn resolves_plural_singular_and_short_aliases() {
        // ARRANGE
        let catalog = catalog_json();

        // ACT
        let plural = resolve_from_catalog(&catalog, "links").unwrap();
        let singular = resolve_from_catalog(&catalog, "link").unwrap();
        let short = resolve_from_catalog(&catalog, "ln").unwrap();

        // ASSERT
        assert_eq!(plural.kind, "Link");
        assert_eq!(plural.plural, "links");
        assert_eq!(plural.api_version, "network.muak.dev/v1alpha1");
        assert_eq!(singular.kind, plural.kind);
        assert_eq!(short.kind, plural.kind);
    }

    #[test]
    fn unknown_alias_reports_the_wire_error_message() {
        // ARRANGE
        let catalog = catalog_json();

        // ACT
        let error = resolve_from_catalog(&catalog, "widgets").unwrap_err();

        // ASSERT
        assert_eq!(error.to_string(), "unknown resource 'widgets'");
    }

    #[test]
    fn malformed_catalog_reports_a_decode_error() {
        // ARRANGE
        let catalog = "{\"kinds\":[{\"api_version\":\"v1\"}]}";

        // ACT
        let error = resolve_from_catalog(catalog, "links").unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("malformed catalog"), "{error}");
    }
}
