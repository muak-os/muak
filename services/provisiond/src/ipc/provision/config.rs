//! HTTP handlers for configuration, history, snapshots, and rollback history.

use api::error::ApiError;
use api::provision::config::{Document, History, HistoryEntry, Rollback, RollbackEntry};
use api_http::Body;
use api_http::query::Query;
use hyper::{Response, StatusCode};
use tokio::task;

use crate::journal::{self, ChangeKind};
use crate::template;

pub(crate) fn get(installed: bool) -> Result<Response<Body>, ApiError> {
    if !installed {
        return Err(super::super::not_installed());
    }

    let config = config::system::try_config()
        .ok_or_else(|| ApiError::internal("Config is not initialized after installation"))?;
    let serialized = config::system::serialize(config)
        .map_err(|error| ApiError::internal(format!("Failed to serialize config: {error}")))?;

    api_http::json_response(StatusCode::OK, &Document { config: serialized })
}

pub(crate) async fn default() -> Result<Response<Body>, ApiError> {
    let config = template::generate()
        .await
        .map_err(|error| ApiError::internal(format!("{error:#}")))?;

    api_http::json_response(StatusCode::OK, &Document { config })
}

pub(crate) async fn history(query: &Query) -> Result<Response<Body>, ApiError> {
    let limit = parse_limit(query)?;
    let entries = load_entries(limit).await?;
    let entries = entries
        .into_iter()
        .map(|entry| HistoryEntry {
            timestamp: entry.timestamp(),
            update_id: entry.update_id().to_owned(),
            author: entry.author().to_owned(),
            change_kind: entry.kind().to_string(),
            reason: entry.reason().unwrap_or_default().to_owned(),
        })
        .collect();

    api_http::json_response(StatusCode::OK, &History { entries })
}

pub(crate) async fn snapshot(update_id: String) -> Result<Response<Body>, ApiError> {
    let result = task::spawn_blocking(move || journal::snapshot(&update_id)).await;

    snapshot_response(result)
}

pub(crate) async fn rollback(query: &Query) -> Result<Response<Body>, ApiError> {
    let limit = parse_limit(query)?;
    let entries = load_entries(limit)
        .await?
        .into_iter()
        .filter(|entry| entry.kind() == &ChangeKind::Rollback)
        .map(|entry| RollbackEntry {
            update_id: entry.update_id().to_owned(),
            failed_version: entry.failed_version().unwrap_or_default().to_owned(),
            reason: entry.reason().unwrap_or_default().to_owned(),
            rolled_back_at: entry.timestamp(),
        })
        .collect();

    api_http::json_response(StatusCode::OK, &Rollback { entries })
}

fn parse_limit(query: &Query) -> Result<usize, ApiError> {
    let limit = match query.get("limit") {
        None => 0,
        Some(raw) => raw
            .parse::<u32>()
            .map_err(|_error| ApiError::invalid_request(format!("Invalid limit: {raw}")))?,
    };
    let limit = usize::try_from(limit).unwrap_or(0);

    Ok(if limit == 0 { 100 } else { limit })
}

async fn load_entries(limit: usize) -> Result<Vec<journal::Entry>, ApiError> {
    task::spawn_blocking(move || journal::list(limit))
        .await
        .map_err(|error| ApiError::internal(format!("Task panicked: {error}")))?
        .map_err(|error| ApiError::internal(format!("{error:#}")))
}

fn snapshot_response(
    result: Result<Result<String, journal::SnapshotError>, task::JoinError>,
) -> Result<Response<Body>, ApiError> {
    let config = match result {
        Ok(Ok(config)) => config,
        Ok(Err(journal::SnapshotError::MissingEntry)) => {
            return Err(ApiError::not_found("Config snapshot not found"));
        }
        Ok(Err(journal::SnapshotError::Read(error))) => {
            return Err(ApiError::internal(format!("{error:#}")));
        }
        Err(error) => return Err(ApiError::internal(format!("Task panicked: {error}"))),
    };

    api_http::json_response(StatusCode::OK, &Document { config })
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn limit_defaults_to_one_hundred_for_zero_or_absent() {
        // ARRANGE
        let absent = Query::parse(None, &["limit"]).expect("absent query");
        let zero = Query::parse(Some("limit=0"), &["limit"]).expect("zero query");
        let five = Query::parse(Some("limit=5"), &["limit"]).expect("five query");
        let invalid = Query::parse(Some("limit=abc"), &["limit"]).expect("invalid query");

        // ACT
        let absent_limit = parse_limit(&absent);
        let zero_limit = parse_limit(&zero);
        let five_limit = parse_limit(&five);
        let invalid_limit = parse_limit(&invalid);

        // ASSERT
        assert_eq!(absent_limit, Ok(100));
        assert_eq!(zero_limit, Ok(100));
        assert_eq!(five_limit, Ok(5));
        assert_eq!(
            invalid_limit.err().map(|error| error.code()),
            Some(Code::InvalidRequest)
        );
    }

    #[test]
    fn snapshot_missing_entry_is_not_found_and_read_failure_is_internal() {
        // ARRANGE
        let missing: Result<Result<String, journal::SnapshotError>, task::JoinError> =
            Ok(Err(journal::SnapshotError::MissingEntry));
        let unreadable: Result<Result<String, journal::SnapshotError>, task::JoinError> = Ok(Err(
            journal::SnapshotError::Read(anyhow::anyhow!("permission denied")),
        ));

        // ACT
        let Err(missing_error) = snapshot_response(missing) else {
            panic!("missing snapshot must error");
        };
        let Err(read_error) = snapshot_response(unreadable) else {
            panic!("unreadable snapshot must error");
        };

        // ASSERT
        assert_eq!(missing_error.code(), Code::NotFound);
        assert_eq!(read_error.code(), Code::Internal);
        assert!(read_error.message().contains("permission denied"));
    }

    #[test]
    fn snapshot_success_returns_document() {
        // ARRANGE
        let result: Result<Result<String, journal::SnapshotError>, task::JoinError> =
            Ok(Ok("host = {}".to_owned()));

        // ACT
        let response = snapshot_response(result).expect("snapshot response");

        // ASSERT
        assert_eq!(response.status().as_u16(), 200);
    }

    #[test]
    fn config_get_requires_install_state_and_uses_initialized_config() {
        // ARRANGE
        let _initialized = config::init();

        // ACT
        let Err(missing) = get(false) else {
            panic!("uninstalled config must be rejected");
        };
        let installed = get(true).expect("initialized default config must be served");

        // ASSERT
        assert_eq!(missing.code(), Code::NotInstalled);
        assert_eq!(installed.status().as_u16(), 200);
    }
}
