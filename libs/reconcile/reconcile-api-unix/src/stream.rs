//! Watch stream driver for NDJSON responses.

use core::convert::Infallible;
use core::pin::Pin;
use core::time::Duration;

use http_body_util::StreamBody;
use hyper::Response;
use hyper::body::{Bytes, Frame};
use reconcile_api::api::{WatchFeed, WatchPolicy, WatchPoll};
use reconcile_api::wire;
use reconcile_store::store::Store;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, Sleep, interval, sleep};
use tokio_stream::wrappers::ReceiverStream;

use super::http::{ResponseBody, WatchBody, ndjson_response};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const MIN_HEARTBEAT: Duration = Duration::from_millis(1);
const CHANNEL_CAPACITY: usize = 16;

enum Pump {
    Continue { sent: bool },
    Stop,
}

pub(crate) fn open<S: Store + Send + 'static>(
    feed: WatchFeed<S>,
    policy: WatchPolicy,
) -> Response<ResponseBody> {
    let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
    tokio::spawn(drive(feed, tx, policy));
    let body: WatchBody = StreamBody::new(ReceiverStream::new(rx));

    ndjson_response(body)
}

async fn drive<S: Store + Send + 'static>(
    mut feed: WatchFeed<S>,
    tx: mpsc::Sender<Result<Frame<Bytes>, Infallible>>,
    policy: WatchPolicy,
) {
    let beat = policy.heartbeat.max(MIN_HEARTBEAT);
    let heartbeat = sleep(beat);
    tokio::pin!(heartbeat);
    let lifetime = sleep(policy.max_lifetime);
    tokio::pin!(lifetime);
    let mut ticker = interval(POLL_INTERVAL);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            () = tx.closed() => return,
            () = &mut lifetime => {
                let bookmark = wire::bookmark_event(feed.last_version());
                let _: bool = send_value(&tx, &bookmark).await;
                return;
            }
            () = &mut heartbeat => {
                let bookmark = wire::bookmark_event(feed.last_version());
                if !send_value(&tx, &bookmark).await {
                    return;
                }
                reset(&mut heartbeat, beat);
            }
            _ = ticker.tick() => {
                let sent = match pump(&mut feed, &tx).await {
                    Pump::Continue { sent } => sent,
                    Pump::Stop => return,
                };
                if sent {
                    reset(&mut heartbeat, beat);
                }
            }
        }
    }
}

fn reset(heartbeat: &mut Pin<&mut Sleep>, duration: Duration) {
    let deadline = Instant::now()
        .checked_add(duration)
        .unwrap_or_else(Instant::now);
    heartbeat.as_mut().reset(deadline);
}

async fn pump<S: Store + Send + 'static>(
    feed: &mut WatchFeed<S>,
    tx: &mpsc::Sender<Result<Frame<Bytes>, Infallible>>,
) -> Pump {
    let mut sent = false;
    loop {
        let value = match feed.poll() {
            WatchPoll::Empty => return Pump::Continue { sent },
            WatchPoll::Ended => return Pump::Stop,
            WatchPoll::Event(value) => value,
        };
        let resync = value.get("type").and_then(Value::as_str) == Some("resync");
        if !send_value(tx, &value).await {
            return Pump::Stop;
        }
        sent = true;
        if resync {
            return Pump::Stop;
        }
    }
}

async fn send_value(tx: &mpsc::Sender<Result<Frame<Bytes>, Infallible>>, value: &Value) -> bool {
    let mut line = value.to_string();
    line.push('\n');

    tx.send(Ok(Frame::data(Bytes::from(line)))).await.is_ok()
}
