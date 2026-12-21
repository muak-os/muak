//! Watch stream driver with heartbeat, lifetime, and disconnect handling.

use core::time::Duration;

use hyper::Response;
use hyper::body::{Bytes, Frame};
use reconcile_api::events::{WatchFeed, WatchPoll};
use reconcile_api::types::WatchPolicy;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use crate::response::{self, Body, Item};

const CHANNEL_CAPACITY: usize = 64;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

enum Flow {
    Continue,
    Stop,
    Expired,
}

trait Source {
    fn last_version(&self) -> u64;
    fn poll(&mut self) -> WatchPoll;
}

impl Source for WatchFeed {
    fn last_version(&self) -> u64 {
        WatchFeed::last_version(self).get()
    }

    fn poll(&mut self) -> WatchPoll {
        WatchFeed::poll(self)
    }
}

/// Starts a bounded watch stream driver and returns its NDJSON response.
pub(crate) fn respond(feed: WatchFeed, policy: WatchPolicy) -> Response<Body> {
    let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    tokio::spawn(drive(feed, policy, sender));

    response::stream(receiver)
}

async fn drive<S: Source>(mut feed: S, policy: WatchPolicy, sender: mpsc::Sender<Item>) {
    let started = Instant::now();
    let deadline = started.checked_add(policy.max_lifetime).unwrap_or(started);
    let mut last_sent = started;
    let mut latest = feed.last_version();

    loop {
        if sender.is_closed() {
            return;
        }
        if Instant::now() >= deadline {
            finish(&sender, latest);

            return;
        }
        let (flow, next) = match feed.poll() {
            WatchPoll::Event(value) => {
                let flow = send_event(&sender, value, &mut last_sent, deadline).await;
                (flow, feed.last_version())
            }
            WatchPoll::Ended => (Flow::Stop, latest),
            WatchPoll::Empty => {
                let version = feed.last_version();
                let flow = idle(policy, &sender, version, &mut last_sent, deadline).await;
                (flow, version)
            }
        };
        match flow {
            Flow::Continue => latest = next,
            Flow::Stop => return,
            Flow::Expired => {
                finish(&sender, latest);

                return;
            }
        }
    }
}

async fn send_event(
    sender: &mpsc::Sender<Item>,
    value: serde_json::Value,
    last_sent: &mut Instant,
    deadline: Instant,
) -> Flow {
    let resync = value.get("type").and_then(serde_json::Value::as_str) == Some("resync");

    match send_until(sender, Ok(line(&value)), deadline).await {
        Flow::Continue => {
            *last_sent = Instant::now();
            if resync { Flow::Stop } else { Flow::Continue }
        }
        Flow::Stop => Flow::Stop,
        Flow::Expired => Flow::Expired,
    }
}

async fn idle(
    policy: WatchPolicy,
    sender: &mpsc::Sender<Item>,
    version: u64,
    last_sent: &mut Instant,
    deadline: Instant,
) -> Flow {
    let now = Instant::now();
    let until_lifetime = deadline.saturating_duration_since(now);
    if until_lifetime.is_zero() {
        return Flow::Expired;
    }
    let since_last = now.duration_since(*last_sent);
    if !policy.heartbeat.is_zero() && since_last >= policy.heartbeat {
        return match send_until(sender, Ok(bookmark(version)), deadline).await {
            Flow::Continue => {
                *last_sent = Instant::now();

                Flow::Continue
            }
            Flow::Stop => Flow::Stop,
            Flow::Expired => Flow::Expired,
        };
    }
    let wait = wait_duration(policy, since_last, until_lifetime);
    if wait.is_zero() {
        return Flow::Continue;
    }

    tokio::select! {
        () = tokio::time::sleep(wait) => Flow::Continue,
        () = sender.closed() => Flow::Stop,
    }
}

async fn send_until(sender: &mpsc::Sender<Item>, item: Item, deadline: Instant) -> Flow {
    match timeout_at(deadline, sender.send(item)).await {
        Ok(Ok(())) => Flow::Continue,
        Ok(Err(_closed)) => Flow::Stop,
        Err(_elapsed) => Flow::Expired,
    }
}

fn finish(sender: &mpsc::Sender<Item>, version: u64) {
    let _result = sender.try_send(Ok(bookmark(version)));
}

fn wait_duration(policy: WatchPolicy, since_last: Duration, until_lifetime: Duration) -> Duration {
    let until_heartbeat = if policy.heartbeat.is_zero() {
        POLL_INTERVAL
    } else {
        policy.heartbeat.saturating_sub(since_last)
    };

    until_heartbeat.min(until_lifetime).min(POLL_INTERVAL)
}

fn line(value: &serde_json::Value) -> Frame<Bytes> {
    let mut text = value.to_string();
    text.push('\n');

    Frame::data(Bytes::from(text))
}

fn bookmark(version: u64) -> Frame<Bytes> {
    Frame::data(Bytes::from(format!(
        "{{\"type\":\"bookmark\",\"resource_version\":{version}}}\n"
    )))
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::time::Duration;

    use reconcile_api::events::WatchPoll;
    use reconcile_api::types::WatchPolicy;
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::{Source, drive};

    struct Scripted<'a> {
        version: u64,
        polls: &'a Cell<usize>,
        dropped: &'a Cell<bool>,
    }

    impl Source for Scripted<'_> {
        fn last_version(&self) -> u64 {
            self.version
        }

        fn poll(&mut self) -> WatchPoll {
            let count = self.polls.get();
            self.polls.set(count.saturating_add(1));

            WatchPoll::Event(json!({"type": "added", "resource_version": self.version}))
        }
    }

    impl Drop for Scripted<'_> {
        fn drop(&mut self) {
            self.dropped.set(true);
        }
    }

    #[tokio::test]
    async fn deadline_stops_driver_when_channel_is_full() {
        // ARRANGE
        let polls = Cell::new(0);
        let dropped = Cell::new(false);
        let source = Scripted {
            version: 7,
            polls: &polls,
            dropped: &dropped,
        };
        let policy = WatchPolicy {
            heartbeat: Duration::from_secs(30),
            max_lifetime: Duration::from_millis(20),
        };
        let (sender, receiver) = mpsc::channel(1);

        // ACT
        let result =
            tokio::time::timeout(Duration::from_secs(5), drive(source, policy, sender)).await;

        // ASSERT
        result.unwrap();
        assert!(dropped.get());
        assert_eq!(polls.get(), 2);
        assert_eq!(receiver.len(), 1);
    }
}
