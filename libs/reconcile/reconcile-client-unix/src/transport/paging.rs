//! Paged list requests and full snapshot listing.

use alloc::collections::BTreeMap;

use reconcile_client::wire::object::Resource;
use serde::Deserialize as _;
use serde_json::{Map, Value};

use super::{ApiClient, ListPage, ListSnapshot, raw, response};
use crate::error::ClientError;
use crate::path;

#[derive(serde::Deserialize)]
struct PageBody {
    items: Vec<Value>,
    resource_version: u64,
}

pub(super) async fn list_page(
    client: &mut ApiClient,
    api_version: &str,
    plural: &str,
    limit: usize,
    continue_token: Option<&str>,
    columns: bool,
) -> Result<ListPage, ClientError> {
    let target = path::list(api_version, plural, limit, continue_token, columns)?;
    let response = raw(client).request("GET", &target, None).await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    parse_page(&value)
}

pub(super) async fn list_all(
    client: &mut ApiClient,
    api_version: &str,
    plural: &str,
    columns: bool,
) -> Result<ListSnapshot, ClientError> {
    let mut items = BTreeMap::new();
    let mut token: Option<String> = None;
    let mut snapshot_version: Option<u64> = None;

    loop {
        let page = list_page(
            client,
            api_version,
            plural,
            path::LIST_LIMIT,
            token.as_deref(),
            columns,
        )
        .await?;
        snapshot_version = Some(match snapshot_version {
            Some(current) => current.min(page.resource_version),
            None => page.resource_version,
        });
        items.extend(
            page.items
                .into_iter()
                .map(|resource| (resource.key(), resource)),
        );
        let Some(next) = page.continue_token.filter(|next| !next.is_empty()) else {
            return Ok(ListSnapshot {
                items,
                resource_version: snapshot_version.unwrap_or(page.resource_version),
            });
        };
        if token.as_deref() == Some(next.as_str()) {
            return Err(ClientError::decode(
                "list pagination repeated continue token",
            ));
        }
        token = Some(next);
    }
}

fn parse_page(value: &Value) -> Result<ListPage, ClientError> {
    let object = value
        .as_object()
        .ok_or_else(|| ClientError::decode("list response must be a JSON object"))?;
    let continue_token = parse_continue(object)?;
    let body = PageBody::deserialize(value)
        .map_err(|error| ClientError::decode(format!("list response: {error}")))?;
    let items = body
        .items
        .into_iter()
        .map(Resource::parse)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ListPage {
        items,
        resource_version: body.resource_version,
        continue_token,
    })
}

fn parse_continue(object: &Map<String, Value>) -> Result<Option<String>, ClientError> {
    let Some(value) = object.get("continue") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    if let Some(token) = value.as_str() {
        return Ok(Some(token.to_owned()));
    }

    Err(ClientError::decode(
        "list response field `continue` must be a string or null",
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_page;

    #[test]
    fn parses_page_with_continue_token() {
        // ARRANGE
        let value = json!({
            "items": [{
                "api_version": "example.test/v1",
                "kind": "Widget",
                "name": "a",
                "uid": 1_u64,
                "generation": 1_u64,
                "resource_version": 2_u64,
                "observed_generation": 1_u64,
                "finalizers": [],
                "spec": {}
            }],
            "resource_version": 2_u64,
            "continue": "a"
        });

        // ACT
        let page = parse_page(&value).unwrap();

        // ASSERT
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name(), "a");
        assert_eq!(page.resource_version, 2);
        assert_eq!(page.continue_token.as_deref(), Some("a"));
    }

    #[test]
    fn rejects_missing_items_or_bad_continue() {
        // ARRANGE
        let missing = json!({"resource_version": 1_u64});
        let bad_continue = json!({
            "items": [],
            "resource_version": 1_u64,
            "continue": 5_u64
        });

        // ACT
        let missing_error = parse_page(&missing).unwrap_err();
        let continue_error = parse_page(&bad_continue).unwrap_err();

        // ASSERT
        assert!(missing_error.to_string().contains("items"));
        assert!(continue_error.to_string().contains("continue"));
    }
}
