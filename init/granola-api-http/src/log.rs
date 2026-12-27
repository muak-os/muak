//! Log query and live follow HTTP handlers.

use api::error::ApiError;
use api_http::Body;
use granola_api::log::{Level, Stream};
use granola_api_io::{Entry, Source};
use hyper::body::Bytes;
use hyper::{Response, StatusCode};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc};

const FOLLOW_CHANNEL: usize = 128;

pub(crate) async fn list<R: Source>(
    reader: &R,
    raw_query: Option<&str>,
) -> Result<Response<Body>, ApiError> {
    let query = api_http::query::Query::parse(raw_query, &["service", "tail"])?;
    let service = query
        .get("service")
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let tail = parse_tail(query.get("tail"))?;
    let entries = reader
        .query(service, usize::try_from(tail).unwrap_or(usize::MAX))
        .await
        .into_iter()
        .map(entry)
        .collect();

    api_http::json_response(StatusCode::OK, &api::log::Entries { entries })
}

pub(crate) async fn follow<R: Source>(
    reader: &R,
    raw_query: Option<&str>,
) -> Result<Response<Body>, ApiError> {
    let query = api_http::query::Query::parse(raw_query, &["service"])?;
    let service = query
        .get("service")
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let Some(live) = reader.subscribe().await else {
        return Err(ApiError::internal("Failed to subscribe to log stream"));
    };

    let (lines_tx, lines_rx) = mpsc::channel(FOLLOW_CHANNEL);
    tokio::spawn(pump(live, service, lines_tx));

    Ok(api_http::ndjson_response(lines_rx))
}

pub(crate) fn entry(owned: Entry) -> api::log::Entry {
    api::log::Entry {
        timestamp: owned.timestamp_nanos,
        service: owned.service,
        stream: stream(owned.stream),
        message: owned.message,
        level: level(owned.level),
    }
}

async fn pump(
    mut subscriber: broadcast::Receiver<Entry>,
    service: Option<String>,
    lines_tx: mpsc::Sender<Bytes>,
) {
    loop {
        let owned = match subscriber.recv().await {
            Ok(owned) => owned,
            Err(RecvError::Lagged(count)) => {
                kmsg::warn!("Log follower lagged, skipped {count} entries");
                continue;
            }
            Err(RecvError::Closed) => break,
        };
        if service
            .as_deref()
            .is_some_and(|filter| owned.service != filter)
        {
            continue;
        }
        let Some(frame) = encode(owned) else {
            break;
        };

        if lines_tx.send(frame).await.is_err() {
            break;
        }
    }
}

fn encode(owned: Entry) -> Option<Bytes> {
    let response = match api_http::json_response(StatusCode::OK, &entry(owned)) {
        Ok(response) => response,
        Err(error) => {
            kmsg::error!("Failed to serialize log entry: {}", error.message());

            return None;
        }
    };
    let Body::Full(bytes) = response.into_body() else {
        return None;
    };
    let mut line = bytes.to_vec();
    line.push(b'\n');

    Some(Bytes::from(line))
}

fn parse_tail(raw: Option<&str>) -> Result<u32, ApiError> {
    match raw {
        Some(value) => value
            .parse::<u32>()
            .map_err(|error| ApiError::invalid_request(format!("invalid tail parameter: {error}"))),
        None => Ok(0),
    }
}

const fn stream(value: Stream) -> api::log::Stream {
    match value {
        Stream::Stdout => api::log::Stream::Stdout,
        Stream::Stderr => api::log::Stream::Stderr,
    }
}

const fn level(value: Level) -> api::log::Level {
    match value {
        Level::Error => api::log::Level::Error,
        Level::Warn => api::log::Level::Warn,
        Level::Info => api::log::Level::Info,
        Level::Debug => api::log::Level::Debug,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_maps_timestamp_stream_and_level() {
        // ARRANGE
        let owned = Entry {
            timestamp_nanos: 123,
            service: "svc".to_owned(),
            stream: Stream::Stderr,
            level: Level::Debug,
            message: "line".to_owned(),
        };

        // ACT
        let mapped = entry(owned);

        // ASSERT
        assert_eq!(
            mapped,
            api::log::Entry {
                timestamp: 123,
                service: "svc".to_owned(),
                stream: api::log::Stream::Stderr,
                message: "line".to_owned(),
                level: api::log::Level::Debug,
            }
        );
    }

    #[test]
    fn entry_maps_every_level_and_stream() {
        // ARRANGE
        let levels = [
            (Level::Error, api::log::Level::Error),
            (Level::Warn, api::log::Level::Warn),
            (Level::Info, api::log::Level::Info),
            (Level::Debug, api::log::Level::Debug),
        ];
        let streams = [
            (Stream::Stdout, api::log::Stream::Stdout),
            (Stream::Stderr, api::log::Stream::Stderr),
        ];

        // ACT
        for (source, expected) in levels {
            let owned = Entry {
                timestamp_nanos: 0,
                service: String::new(),
                stream: Stream::Stdout,
                level: source,
                message: String::new(),
            };
            // ASSERT
            assert_eq!(entry(owned).level, expected);
        }

        for (source, expected) in streams {
            let owned = Entry {
                timestamp_nanos: 0,
                service: String::new(),
                stream: source,
                level: Level::Info,
                message: String::new(),
            };
            // ASSERT
            assert_eq!(entry(owned).stream, expected);
        }
    }

    #[test]
    fn parse_tail_defaults_to_zero_and_rejects_invalid_values() {
        // ARRANGE
        let valid = "42";

        // ACT
        let missing = parse_tail(None);
        let parsed = parse_tail(Some(valid));
        let invalid = parse_tail(Some("-1"));
        let overflow = parse_tail(Some("4294967296"));

        // ASSERT
        assert_eq!(missing.unwrap(), 0);
        assert_eq!(parsed.unwrap(), 42);
        assert_eq!(
            invalid.unwrap_err().code(),
            api::error::Code::InvalidRequest
        );
        assert_eq!(
            overflow.unwrap_err().code(),
            api::error::Code::InvalidRequest
        );
    }
}
