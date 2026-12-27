//! NDJSON progress streaming helpers built on channels and concrete bodies.

use core::future::Future;

use anyhow::Result as AnyhowResult;
use api_http::body::Body;
use hyper::Response;
use hyper::body::Bytes;
use serde::Serialize;
use tokio::sync::mpsc;

/// Runs a task that emits progress events and terminates with one completion event.
pub(crate) fn stream<T, R, F, Fut, C>(task: F, on_complete: C) -> Response<Body>
where
    T: Serialize + Send + 'static,
    R: Send + 'static,
    F: FnOnce(mpsc::Sender<T>) -> Fut + Send + 'static,
    Fut: Future<Output = AnyhowResult<R>> + Send + 'static,
    C: FnOnce(AnyhowResult<R>) -> T + Send + 'static,
{
    let (event_tx, event_rx) = mpsc::channel::<T>(32);
    let (line_tx, line_rx) = mpsc::channel::<Bytes>(32);

    tokio::spawn(async move {
        let pump = tokio::spawn(pump(event_rx, line_tx));
        let result = task(event_tx.clone()).await;
        let terminal = on_complete(result);
        let _sent = event_tx.send(terminal).await;
        drop(event_tx);
        let _joined = pump.await;
    });

    api_http::ndjson::response(line_rx)
}

/// Returns a stream that emits one pre-serialized event and then ends.
pub(crate) fn single<T: Serialize>(event: &T) -> Response<Body> {
    let (line_tx, line_rx) = mpsc::channel::<Bytes>(1);
    if let Some(line) = encode(event) {
        let _sent = line_tx.try_send(line);
    }

    api_http::ndjson::response(line_rx)
}

/// Sends a progress event via `tx`, ignoring a dropped receiver.
pub(crate) async fn send_progress<T: Send>(tx: &mpsc::Sender<T>, msg: T) {
    let _sent = tx.send(msg).await;
}

async fn pump<T: Serialize>(mut events: mpsc::Receiver<T>, lines: mpsc::Sender<Bytes>) {
    while let Some(event) = events.recv().await {
        let Some(line) = encode(&event) else {
            break;
        };

        if lines.send(line).await.is_err() {
            break;
        }
    }
}

fn encode<T: Serialize>(event: &T) -> Option<Bytes> {
    match serde_json::to_vec(event) {
        Ok(mut bytes) => {
            bytes.push(b'\n');

            Some(Bytes::from(bytes))
        }
        Err(error) => {
            kmsg::error!("Failed to serialize progress event: {error}");

            None
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::sync::Arc;
    use core::future::Ready;
    use core::time::Duration;
    use std::sync::Mutex;

    use api::error::ApiError;
    use api::provision::install::Event;
    use api::provision::update::PrepareEvent;
    use api::route::Method;
    use hyper::Request;
    use hyper::body::Incoming;
    use hyper::header::CONTENT_TYPE;
    use serde::de::DeserializeOwned;
    use tokio::net::UnixStream;
    use tokio::sync::mpsc;

    use super::*;

    #[test]
    fn encode_appends_newline_and_compact_json() {
        // ARRANGE
        let event = Event::Message {
            message: "working".to_owned(),
        };

        // ACT
        let encoded = encode(&event).expect("encodes event");

        // ASSERT
        assert_eq!(
            String::from_utf8(encoded.to_vec()).expect("utf8"),
            "{\"type\":\"message\",\"message\":\"working\"}\n"
        );
    }

    #[tokio::test]
    async fn pump_forwards_events_in_order() {
        // ARRANGE
        let (event_tx, event_rx) = mpsc::channel(4);
        let (line_tx, mut line_rx) = mpsc::channel(4);
        let pump_task = tokio::spawn(pump(event_rx, line_tx));

        // ACT
        event_tx
            .send(Event::Message {
                message: "one".to_owned(),
            })
            .await
            .expect("send one");
        event_tx
            .send(Event::Failed {
                error: ApiError::internal("boom"),
            })
            .await
            .expect("send failed");
        drop(event_tx);
        let first = line_rx.recv().await.expect("first line");
        let second = line_rx.recv().await.expect("second line");
        let end = line_rx.recv().await;
        pump_task.await.expect("pump task");

        // ASSERT
        assert_eq!(
            first.as_ref(),
            b"{\"type\":\"message\",\"message\":\"one\"}\n"
        );
        assert_eq!(
            second.as_ref(),
            b"{\"type\":\"failed\",\"error\":{\"code\":\"internal\",\"message\":\"boom\"}}\n"
        );
        assert!(end.is_none());
    }

    #[tokio::test]
    async fn send_progress_does_not_panic_on_closed_receiver() {
        // ARRANGE
        let (tx, rx) = mpsc::channel::<u32>(4);
        drop(rx);

        // ACT
        send_progress(&tx, 1_u32).await;

        // ASSERT
        assert!(tx.is_closed());
    }

    #[test]
    fn single_emits_one_event_response() {
        // ARRANGE / ACT
        let response = single(&PrepareEvent::Prepared {
            update_id: "update-1".to_owned(),
        });

        // ASSERT
        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(
            response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/x-ndjson")
        );
        assert!(matches!(response.into_body(), Body::Lines(_)));
    }

    fn one_response_handler(
        response: Response<Body>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        let slot = Arc::new(Mutex::new(Some(response)));

        move |_request: Request<Incoming>| {
            let response = slot.lock().expect("lock").take().expect("one request");

            core::future::ready(Ok(response))
        }
    }

    async fn collect_ndjson<T>(response: Response<Body>) -> Vec<T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let handler = one_response_handler(response);
        let server = tokio::spawn(async move {
            let _served = api_http::server::serve_connection(server_stream, handler).await;
        });
        let mut client = api_http::client::handshake(client_stream, Duration::from_secs(1))
            .await
            .expect("client handshake");
        let request = api_http::client::empty_request(Method::Get, "/v1/stream").expect("request");
        let response = client.send(request).await.expect("stream response");
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");
        let first = lines.next::<T>().await.expect("decode first");
        let second = lines.next::<T>().await.expect("decode second");
        let end = lines.next::<T>().await.expect("decode end");
        server.abort();

        first.into_iter().chain(second).chain(end).collect()
    }

    async fn send_installing(tx: mpsc::Sender<Event>) -> AnyhowResult<()> {
        send_progress(
            &tx,
            Event::Message {
                message: "installing".to_owned(),
            },
        )
        .await;

        Ok(())
    }

    async fn fail_installing(tx: mpsc::Sender<Event>) -> AnyhowResult<()> {
        send_progress(
            &tx,
            Event::Message {
                message: "installing".to_owned(),
            },
        )
        .await;

        Err(anyhow::anyhow!("disk failure"))
    }

    fn install_terminal(result: AnyhowResult<()>) -> Event {
        match result {
            Ok(()) => Event::Completed {
                ca_pem: "ca".to_owned(),
                client_cert_pem: "cert".to_owned(),
                server_name: "muak".to_owned(),
            },
            Err(error) => Event::Failed {
                error: ApiError::internal(format!("{error:#}")),
            },
        }
    }

    #[tokio::test]
    async fn stream_emits_progress_then_completed_terminal_event() {
        // ARRANGE
        let response = stream(send_installing, install_terminal);

        // ACT
        let events: Vec<Event> = collect_ndjson(response).await;

        // ASSERT
        assert_eq!(
            events,
            [
                Event::Message {
                    message: "installing".to_owned(),
                },
                Event::Completed {
                    ca_pem: "ca".to_owned(),
                    client_cert_pem: "cert".to_owned(),
                    server_name: "muak".to_owned(),
                },
            ]
        );
    }

    #[tokio::test]
    async fn stream_emits_progress_then_failed_terminal_event() {
        // ARRANGE
        let response = stream(fail_installing, install_terminal);

        // ACT
        let events: Vec<Event> = collect_ndjson(response).await;

        // ASSERT
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], Event::Message { .. }));
        assert!(matches!(
            &events[1],
            Event::Failed { error } if error.message().contains("disk failure")
        ));
    }

    async fn single_round_trip(event: PrepareEvent) -> Vec<PrepareEvent> {
        let response = single(&event);

        collect_ndjson(response).await
    }

    #[tokio::test]
    async fn single_emits_each_prepare_terminal_event() {
        // ARRANGE
        let prepared = PrepareEvent::Prepared {
            update_id: "update-1".to_owned(),
        };
        let current = PrepareEvent::AlreadyCurrent {
            message: "up to date".to_owned(),
        };
        let failed = PrepareEvent::Failed {
            error: ApiError::internal("prepare failed"),
        };

        // ACT
        let prepared_events = single_round_trip(prepared.clone()).await;
        let current_events = single_round_trip(current.clone()).await;
        let failed_events = single_round_trip(failed.clone()).await;

        // ASSERT
        assert_eq!(prepared_events, [prepared]);
        assert_eq!(current_events, [current]);
        assert_eq!(failed_events, [failed]);
    }
}
