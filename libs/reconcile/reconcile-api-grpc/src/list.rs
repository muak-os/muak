//! Paged list streaming for the gRPC service.

use alloc::sync::Arc;
use core::cmp::min;

use reconcile_api::api::Api;
use reconcile_api::types::ListQuery;
use serde_json::Value;
use tokio::sync::mpsc;
use tonic::Status;

use super::error;
use crate::proto::reconcile::{ListResourcesRequest, ListResourcesResponse};

const PAGE_LIMIT: usize = 100;

/// Streams every list page of one collection into `sender`.
pub(crate) async fn drive(
    api: Arc<Api>,
    request: ListResourcesRequest,
    sender: mpsc::Sender<Result<ListResourcesResponse, Status>>,
) {
    let limit = min(PAGE_LIMIT, api.limits().max_list_limit.max(1));
    let mut continue_token: Option<String> = None;

    loop {
        let query = ListQuery {
            limit: Some(limit),
            continue_token: continue_token.clone(),
            columns: true,
        };
        let page = match api.list(&request.api_version, &request.collection, query) {
            Ok(page) => page,
            Err(error) => {
                let _sent = sender.send(Err(error::map(&error))).await;

                return;
            }
        };
        let (response, next) = match parse_page(&page) {
            Ok(page) => page,
            Err(status) => {
                let _sent = sender.send(Err(status)).await;

                return;
            }
        };
        if sender.send(Ok(response)).await.is_err() {
            return;
        }
        match next {
            None => return,
            Some(next) if Some(&next) == continue_token.as_ref() => {
                let status = Status::internal("list continuation token repeated");
                let _sent = sender.send(Err(status)).await;

                return;
            }
            Some(next) => continue_token = Some(next),
        }
    }
}

fn parse_page(value: &Value) -> Result<(ListResourcesResponse, Option<String>), Status> {
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("list response items"))?;
    let resource_version = value
        .get("resource_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| malformed("list response resource_version"))?;
    let resources_json = items.iter().map(Value::to_string).collect();
    let continue_token = match value.get("continue") {
        Some(token) => Some(
            token
                .as_str()
                .ok_or_else(|| malformed("list response continue"))?
                .to_owned(),
        ),
        None => None,
    };

    Ok((
        ListResourcesResponse {
            resources_json,
            resource_version,
        },
        continue_token,
    ))
}

fn malformed(field: &str) -> Status {
    Status::internal(format!("malformed {field}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_page;

    #[test]
    fn parses_items_version_and_continuation() {
        // ARRANGE
        let value = json!({
            "items": [{"name": "a"}, {"name": "b"}],
            "resource_version": 9_u64,
            "continue": "b"
        });

        // ACT
        let (response, token) = parse_page(&value).unwrap();

        // ASSERT
        assert_eq!(response.resources_json.len(), 2);
        assert!(response.resources_json[0].contains("\"a\""));
        assert!(response.resources_json[1].contains("\"b\""));
        assert_eq!(response.resource_version, 9);
        assert_eq!(token.as_deref(), Some("b"));
    }

    #[test]
    fn parses_an_empty_page_without_continuation() {
        // ARRANGE
        let value = json!({"items": [], "resource_version": 4_u64});

        // ACT
        let (response, token) = parse_page(&value).unwrap();

        // ASSERT
        assert_eq!(response.resources_json.len(), 0);
        assert_eq!(response.resource_version, 4);
        assert!(token.is_none());
    }

    #[test]
    fn rejects_malformed_pages() {
        // ARRANGE
        let missing_items = json!({"resource_version": 4_u64});
        let wrong_continue = json!({"items": [], "resource_version": 4_u64, "continue": 7_u64});

        // ACT
        let items = parse_page(&missing_items);
        let token = parse_page(&wrong_continue);

        // ASSERT
        assert_eq!(items.unwrap_err().code(), tonic::Code::Internal);
        assert_eq!(token.unwrap_err().code(), tonic::Code::Internal);
    }
}
