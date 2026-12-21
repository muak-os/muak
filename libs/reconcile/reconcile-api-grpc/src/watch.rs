//! Watch stream driver mirroring the HTTP transport watch semantics: heartbeat, lifetime, and disconnect handling.

use core::time::Duration;

use reconcile_api::events::{WatchFeed, WatchPoll};
use reconcile_api::types::WatchPolicy;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};
use tonic::Status;

use crate::proto::reconcile::WatchResourcesResponse;

const CHANNEL_CAPACITY: usize = 64;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

type Item = Result<WatchResourcesResponse, Status>;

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

/// Starts a bounded watch stream driver and returns its receiver.
pub(crate) fn start(feed: WatchFeed, policy: WatchPolicy) -> mpsc::Receiver<Item> {
    let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    tokio::spawn(drive(feed, policy, sender));

    receiver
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
    value: Value,
    last_sent: &mut Instant,
    deadline: Instant,
) -> Flow {
    let resync = value.get("type").and_then(Value::as_str) == Some("resync");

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

fn line(value: &Value) -> WatchResourcesResponse {
    WatchResourcesResponse {
        line_json: value.to_string(),
    }
}

fn bookmark(version: u64) -> WatchResourcesResponse {
    WatchResourcesResponse {
        line_json: format!("{{\"type\":\"bookmark\",\"resource_version\":{version}}}"),
    }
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
        script: &'a [WatchPoll],
        dropped: &'a Cell<bool>,
    }

    impl Source for Scripted<'_> {
        fn last_version(&self) -> u64 {
            self.version
        }

        fn poll(&mut self) -> WatchPoll {
            let index = self.polls.get();
            self.polls.set(index.saturating_add(1));

            match self.script.get(index) {
                Some(poll) => poll.clone(),
                None => WatchPoll::Empty,
            }
        }
    }

    impl Drop for Scripted<'_> {
        fn drop(&mut self) {
            self.dropped.set(true);
        }
    }

    async fn collect_lines(receiver: &mut mpsc::Receiver<super::Item>) -> Vec<String> {
        let mut lines = Vec::new();
        while let Some(item) = receiver.recv().await {
            lines.push(item.unwrap().line_json);
        }

        lines
    }

    fn policy(heartbeat_ms: u64, lifetime_ms: u64) -> WatchPolicy {
        WatchPolicy {
            heartbeat: Duration::from_millis(heartbeat_ms),
            max_lifetime: Duration::from_millis(lifetime_ms),
        }
    }

    #[tokio::test]
    async fn streams_events_bookmarks_and_stops_on_resync() {
        // ARRANGE
        let polls = Cell::new(0);
        let dropped = Cell::new(false);
        let script = [
            WatchPoll::Event(json!({"type": "added", "resource_version": 2_u64})),
            WatchPoll::Event(json!({"type": "modified", "resource_version": 3_u64})),
            WatchPoll::Event(json!({"type": "bookmark", "resource_version": 3_u64})),
            WatchPoll::Event(json!({"type": "resync"})),
        ];
        let source = Scripted {
            version: 2,
            polls: &polls,
            script: &script,
            dropped: &dropped,
        };
        let (sender, mut receiver) = mpsc::channel(8);

        // ACT
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            drive(source, policy(30_000, 60_000), sender),
        )
        .await;
        let lines = collect_lines(&mut receiver).await;

        // ASSERT
        result.unwrap();
        assert!(dropped.get());
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains("\"added\""));
        assert!(lines[1].contains("\"modified\""));
        assert!(lines[2].contains("\"bookmark\""));
        assert_eq!(lines[3], "{\"type\":\"resync\"}");
    }

    #[tokio::test]
    async fn emits_idle_bookmark_and_stops_at_lifetime() {
        // ARRANGE
        let polls = Cell::new(0);
        let dropped = Cell::new(false);
        let script: [WatchPoll; 0] = [];
        let source = Scripted {
            version: 5,
            polls: &polls,
            script: &script,
            dropped: &dropped,
        };
        let (sender, mut receiver) = mpsc::channel(8);

        // ACT
        let result =
            tokio::time::timeout(Duration::from_secs(2), drive(source, policy(5, 40), sender))
                .await;
        let lines = collect_lines(&mut receiver).await;

        // ASSERT
        result.unwrap();
        assert!(dropped.get());
        assert_ne!(lines.len(), 0);
        assert!(lines.iter().all(|line| line.contains("\"bookmark\"")));
        assert!(
            lines
                .iter()
                .any(|line| line.contains("\"resource_version\":5"))
        );
    }

    #[tokio::test]
    async fn stops_when_the_receiver_is_dropped() {
        // ARRANGE
        let polls = Cell::new(0);
        let dropped = Cell::new(false);
        let script = [WatchPoll::Event(
            json!({"type": "added", "resource_version": 1_u64}),
        )];
        let source = Scripted {
            version: 1,
            polls: &polls,
            script: &script,
            dropped: &dropped,
        };
        let (sender, receiver) = mpsc::channel(1);
        drop(receiver);

        // ACT
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            drive(source, policy(30_000, 60_000), sender),
        )
        .await;

        // ASSERT
        result.unwrap();
        assert!(dropped.get());
    }
}
