//! NDJSON event stream forwarding.

use http_body_util::BodyExt as _;
use hyper::Response;
use hyper::body::{Bytes, Incoming};
use tokio::sync::mpsc;

use super::ClientError;
use crate::wire::WatchEventJson;

type Event = Result<WatchEventJson, ClientError>;

// Forwards every NDJSON line of a watch response to the channel.
pub(super) async fn forward(response: Response<Incoming>, sender: mpsc::Sender<Event>) {
    let mut body = response.into_body();
    let mut pending = Vec::new();

    while let Some(data) = next_data(&mut body, &sender).await {
        pending.extend_from_slice(&data);

        if !flush(&mut pending, &sender).await {
            return;
        }
    }
}

// Reads the next body chunk, forwarding a body failure to the channel.
async fn next_data(body: &mut Incoming, sender: &mpsc::Sender<Event>) -> Option<Bytes> {
    match body.frame().await? {
        Ok(frame) => frame.into_data().ok(),
        Err(error) => {
            let _outcome = sender.send(Err(ClientError::Http(error))).await;

            None
        }
    }
}

// Delivers every complete line held in `pending`.
async fn flush(pending: &mut Vec<u8>, sender: &mpsc::Sender<Event>) -> bool {
    while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
        let line: Vec<u8> = pending.drain(..=end).collect();
        if !deliver(sender, &line).await {
            return false;
        }
    }

    true
}

async fn deliver(sender: &mpsc::Sender<Event>, line: &[u8]) -> bool {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    if line.is_empty() {
        return true;
    }

    match serde_json::from_slice::<WatchEventJson>(line) {
        Ok(event) => sender.send(Ok(event)).await.is_ok(),
        Err(error) => {
            let _outcome = sender.send(Err(ClientError::Json(error))).await;

            false
        }
    }
}
