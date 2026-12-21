//! Paged reconcile collection reads.

use core::time::Duration;

use api::error::ApiError;
use serde_json::Value;

use super::{Client, list_page};

const LIST_LIMIT: usize = 100;

#[derive(Debug)]
struct Page {
    items: Vec<Value>,
    continue_token: Option<String>,
}

pub(super) async fn list_all(
    client: &mut Client,
    api_version: &str,
    collection: &str,
    columns: bool,
    timeout: Duration,
) -> Result<Vec<Value>, ApiError> {
    let mut items = Vec::new();
    let mut continue_token: Option<String> = None;
    loop {
        let page = list_page(
            client,
            api_version,
            collection,
            LIST_LIMIT,
            columns,
            continue_token.as_deref(),
            timeout,
        )
        .await?;
        let page = parse_page(page)?;
        items.extend(page.items);
        let Some(next) = page.continue_token else {
            return Ok(items);
        };
        if continue_token.as_deref() == Some(next.as_str()) {
            return Err(invalid("repeated continue token"));
        }
        continue_token = Some(next);
    }
}

fn parse_page(value: Value) -> Result<Page, ApiError> {
    let Value::Object(mut object) = value else {
        return Err(invalid("expected a JSON object"));
    };
    let Some(Value::Array(items)) = object.remove("items") else {
        return Err(invalid("missing items array"));
    };
    let continue_token = match object.remove("continue") {
        None | Some(Value::Null) => None,
        Some(Value::String(token)) if token.is_empty() => None,
        Some(Value::String(token)) => Some(token),
        Some(_) => return Err(invalid("field `continue` must be a string or null")),
    };

    Ok(Page {
        items,
        continue_token,
    })
}

fn invalid(detail: &str) -> ApiError {
    ApiError::invalid_request(format!("invalid reconcile list response: {detail}"))
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use serde_json::json;

    use super::parse_page;

    #[test]
    fn parses_items_in_order_with_optional_continue() {
        // ARRANGE
        let first = json!({
            "items": [{"name": "a"}, {"name": "b"}],
            "resource_version": 2_u64,
            "continue": "next",
        });
        let last = json!({
            "items": [{"name": "c"}],
            "resource_version": 3_u64,
            "continue": null,
        });

        // ACT
        let first = parse_page(first).unwrap();
        let last = parse_page(last).unwrap();

        // ASSERT
        assert_eq!(first.items.len(), 2);
        assert_eq!(first.continue_token.as_deref(), Some("next"));
        assert_eq!(last.items.len(), 1);
        assert_eq!(last.continue_token, None);
    }

    #[test]
    fn rejects_malformed_pages() {
        // ARRANGE
        let cases = [
            json!([]),
            json!({"resource_version": 1_u64}),
            json!({"items": {}, "continue": null}),
            json!({"items": [], "continue": 7_u64}),
        ];

        // ACT
        let errors = cases
            .into_iter()
            .map(|value| parse_page(value).unwrap_err())
            .collect::<Vec<_>>();

        // ASSERT
        assert!(
            errors
                .iter()
                .all(|error| error.code() == Code::InvalidRequest)
        );
        assert!(
            errors
                .iter()
                .all(|error| error.message().contains("invalid reconcile list response"))
        );
    }
}
