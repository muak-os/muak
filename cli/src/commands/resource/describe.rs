use anyhow::{Result, anyhow};
use reconcile_api_unix::client::Client;
use serde_json::Value;
use tui::console::Console;
use tui::style::Role;

use super::catalog::{self, Catalog, KindInfo};
use super::{error, render};

/// Describes one resource with its metadata, spec, status and conditions.
///
/// # Errors
///
/// Returns catalog resolution, transport, API or response formatting errors.
pub(crate) async fn handle(
    client: &mut Client,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let catalog = Catalog::fetch(client).await?;
    let kind = catalog.resolve(resource)?;
    catalog::validate_name(name)?;
    let path = format!("/apis/{}/{}/{}", kind.api_version, kind.plural, name);
    let response = client.request("GET", &path, None).await?;
    let value = error::success_json(&response)?;
    print_metadata(&value, console)?;
    let spec = value
        .get("spec")
        .ok_or_else(|| anyhow!("invalid resource response: missing spec"))?;
    print_section("Spec", spec, console)?;
    let status = value.get("status");
    if kind.status
        && let Some(status) = status
    {
        print_section("Status", status, console)?;
    }
    print_conditions(kind, status, console)?;

    Ok(())
}

fn metadata_rows(value: &Value) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        ("NAME", render::field_text(value, "name")),
        ("KIND", render::field_text(value, "kind")),
        ("API_VERSION", render::field_text(value, "api_version")),
        ("UID", render::field_text(value, "uid")),
        ("GENERATION", render::field_text(value, "generation")),
        (
            "RESOURCE_VERSION",
            render::field_text(value, "resource_version"),
        ),
        (
            "OBSERVED_GENERATION",
            render::field_text(value, "observed_generation"),
        ),
        ("CREATED_AT", render::field_text(value, "created_at")),
        ("UPDATED_AT", render::field_text(value, "updated_at")),
    ];
    if value
        .get("deletion_timestamp")
        .is_some_and(|timestamp| !timestamp.is_null())
    {
        rows.push((
            "DELETION_TIMESTAMP",
            render::field_text(value, "deletion_timestamp"),
        ));
    }
    rows.push(("FINALIZERS", finalizers_text(value)));

    rows
}

fn finalizers_text(value: &Value) -> String {
    let joined = value
        .get("finalizers")
        .and_then(Value::as_array)
        .map_or_default(|finalizers| {
            finalizers
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        });

    if joined.is_empty() {
        String::from("-")
    } else {
        joined
    }
}

fn print_metadata(value: &Value, console: &Console) -> Result<()> {
    let rows = metadata_rows(value);
    console.table(&render::fields_table(&rows))?;

    Ok(())
}

fn print_section(heading: &str, value: &Value, console: &Console) -> Result<()> {
    console.line(Role::Muted, heading)?;
    let pretty = serde_json::to_string_pretty(value)?;
    console.write(&format!("{pretty}\n"))?;

    Ok(())
}

fn print_conditions(kind: &KindInfo, status: Option<&Value>, console: &Console) -> Result<()> {
    let conditions = condition_list(kind, status);
    let Some(conditions) = conditions.filter(|conditions| !conditions.is_empty()) else {
        console.line(Role::Warn, "No conditions")?;

        return Ok(());
    };
    console.line(Role::Muted, "Conditions")?;
    console.table(&render::conditions_table(conditions))?;

    Ok(())
}

fn condition_list<'a>(kind: &KindInfo, status: Option<&'a Value>) -> Option<&'a [Value]> {
    if !kind.conditions {
        return None;
    }

    status
        .and_then(|status| status.get("conditions"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{condition_list, metadata_rows};
    use crate::commands::resource::catalog::{Catalog, KindInfo};

    fn kind(conditions: bool) -> KindInfo {
        let catalog = Catalog::from_json(&json!({
            "kinds": [{
                "api_version": "muak.dev/v1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "short_names": ["ln"],
                "status": true,
                "conditions": conditions,
                "print_columns": ["Ready"],
            }],
        }))
        .unwrap();

        catalog.resolve("links").unwrap().clone()
    }

    #[test]
    fn metadata_rows_include_core_fields_and_optional_deletion_timestamp() {
        // ARRANGE
        let active = json!({
            "name": "muak-dummy0",
            "kind": "Link",
            "api_version": "muak.dev/v1",
            "uid": 7_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 1_u64,
            "created_at": 10_u64,
            "updated_at": 11_u64,
            "deletion_timestamp": null,
            "finalizers": ["muak.dev/link"],
        });
        let deleting = json!({
            "name": "muak-dummy0",
            "deletion_timestamp": 12_u64,
            "finalizers": [],
        });

        // ACT
        let active_rows = metadata_rows(&active);
        let deleting_rows = metadata_rows(&deleting);

        // ASSERT
        assert_eq!(active_rows[0], ("NAME", String::from("muak-dummy0")));
        assert!(active_rows.iter().all(|row| row.0 != "DELETION_TIMESTAMP"));
        assert_eq!(
            active_rows.last(),
            Some(&("FINALIZERS", String::from("muak.dev/link")))
        );
        assert!(
            deleting_rows
                .iter()
                .any(|row| row.0 == "DELETION_TIMESTAMP" && row.1 == "12")
        );
        assert_eq!(
            deleting_rows.last(),
            Some(&("FINALIZERS", String::from("-")))
        );
    }

    #[test]
    fn conditions_are_only_read_for_condition_capable_kinds() {
        // ARRANGE
        let status = json!({
            "conditions": [{ "type": "Ready", "status": "True" }],
        });

        // ACT
        let capable = condition_list(&kind(true), Some(&status));
        let not_capable = condition_list(&kind(false), Some(&status));
        let missing = condition_list(&kind(true), None);

        // ASSERT
        assert_eq!(capable.map(<[Value]>::len), Some(1));
        assert!(not_capable.is_none());
        assert!(missing.is_none());
    }
}
