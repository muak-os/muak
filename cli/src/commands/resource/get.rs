use anyhow::{Result, anyhow};
use reconcile_api_unix::client::Client;
use serde_json::Value;
use tui::console::Console;
use tui::style::Role;

use super::catalog::{self, Catalog, KindInfo};
use super::{error, render};

const PAGE_LIMIT: usize = 100;

/// Lists or fetches resources of one kind and renders them as a table.
///
/// # Errors
///
/// Returns catalog resolution, transport, API or response parsing errors.
pub(crate) async fn handle(
    client: &mut Client,
    resource: &str,
    name: Option<&str>,
    console: &Console,
) -> Result<()> {
    let catalog = Catalog::fetch(client).await?;
    let kind = catalog.resolve(resource)?;
    match name {
        Some(name) => single(client, kind, name, console).await,
        None => list(client, kind, console).await,
    }
}

async fn list(client: &mut Client, kind: &KindInfo, console: &Console) -> Result<()> {
    let items = fetch_pages(client, kind).await?;
    if items.is_empty() {
        console.line(Role::Warn, &format!("No {} found", kind.plural))?;
    } else {
        console.table(&render::resources_table(kind, &items))?;
    }

    Ok(())
}

async fn fetch_pages(client: &mut Client, kind: &KindInfo) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    let mut token: Option<String> = None;
    loop {
        let path = list_path(kind, token.as_deref())?;
        let response = client.request("GET", &path, None).await?;
        let value = error::success_json(&response)?;
        let page = value
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("invalid list response: missing items"))?;
        items.extend(page.iter().cloned());
        token = value
            .get("continue")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if token.is_none() {
            break;
        }
    }

    Ok(items)
}

fn list_path(kind: &KindInfo, token: Option<&str>) -> Result<String> {
    if let Some(token) = token {
        catalog::validate_continue_token(token)?;
    }
    let base = format!(
        "/apis/{}/{}?limit={PAGE_LIMIT}&columns=1",
        kind.api_version, kind.plural
    );

    match token {
        Some(token) => Ok(format!("{base}&continue={token}")),
        None => Ok(base),
    }
}

async fn single(client: &mut Client, kind: &KindInfo, name: &str, console: &Console) -> Result<()> {
    catalog::validate_name(name)?;
    let path = format!(
        "/apis/{}/{}/{}?columns=1",
        kind.api_version, kind.plural, name
    );
    let response = client.request("GET", &path, None).await?;
    let resource = error::success_json(&response)?;
    console.table(&render::resources_table(kind, &[resource]))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{KindInfo, list_path};

    fn kind() -> KindInfo {
        KindInfo {
            api_version: String::from("muak.dev/v1"),
            kind: String::from("Link"),
            plural: String::from("links"),
            singular: String::from("link"),
            short_names: Vec::new(),
            print_columns: Vec::new(),
        }
    }

    #[test]
    fn list_path_requests_the_page_limit_and_columns() {
        // ARRANGE
        let kind = kind();

        // ACT
        let first = list_path(&kind, None).unwrap();
        let next = list_path(&kind, Some("link099")).unwrap();

        // ASSERT
        assert_eq!(first, "/apis/muak.dev/v1/links?limit=100&columns=1");
        assert_eq!(
            next,
            "/apis/muak.dev/v1/links?limit=100&columns=1&continue=link099"
        );
    }

    #[test]
    fn list_path_rejects_unsafe_continue_tokens() {
        // ARRANGE
        let kind = kind();

        // ACT
        let error = list_path(&kind, Some("link&limit=1")).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("invalid continue token"));
    }
}
