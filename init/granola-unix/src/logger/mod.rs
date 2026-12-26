//! Log capture actor and read-side log source implementation.

pub(crate) mod sources;

use std::time::Instant;

use granola_api::log::{Level, Stream};
use granola_api_io::Entry;
use granola_supervisor::log::Store;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::LogReader;

// Size of the broadcast channel for live followers.
const BROADCAST_CAPACITY: usize = 256;

// Commands sent to the log actor.
pub(crate) enum LogCommand {
    Append(Entry),
    Query {
        service: Option<String>,
        tail: usize,
        reply: oneshot::Sender<Vec<Entry>>,
    },
    Subscribe {
        reply: oneshot::Sender<broadcast::Receiver<Entry>>,
    },
}

/// Provides log appending capabilities to services.
#[derive(Clone)]
pub(crate) struct LogWriter {
    tx: mpsc::UnboundedSender<LogCommand>,
    epoch: Instant,
}

impl LogWriter {
    /// Sends a log entry to the actor.
    pub(crate) fn append(&self, service: &str, stream: Stream, level: Level, message: String) {
        let entry = Entry {
            timestamp_nanos: u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX),
            service: service.to_owned(),
            stream,
            level,
            message,
        };
        drop(self.tx.send(LogCommand::Append(entry)));
    }
}

/// The log storage actor. Owns all log data, no shared mutable state.
pub(crate) struct LogActor {
    rx: mpsc::UnboundedReceiver<LogCommand>,
    store: Store,
    broadcast_tx: broadcast::Sender<Entry>,
}

impl LogActor {
    /// Runs the actor loop until all senders are dropped.
    pub(crate) async fn run(mut self) {
        while let Some(cmd) = self.rx.recv().await {
            self.handle(cmd);
        }
    }

    fn handle(&mut self, cmd: LogCommand) {
        match cmd {
            LogCommand::Append(entry) => self.handle_append(entry),
            LogCommand::Query {
                service,
                tail,
                reply,
            } => {
                drop(reply.send(self.query(service.as_deref(), tail)));
            }
            LogCommand::Subscribe { reply } => {
                drop(reply.send(self.broadcast_tx.subscribe()));
            }
        }
    }

    fn handle_append(&mut self, entry: Entry) {
        let Entry {
            timestamp_nanos,
            service,
            stream,
            level,
            message,
        } = entry;
        let live = Entry {
            timestamp_nanos,
            service: service.clone(),
            stream,
            level,
            message: message.clone(),
        };
        drop(self.broadcast_tx.send(live));

        self.store
            .append(timestamp_nanos, &service, stream, level, message);
    }

    fn query(&self, service: Option<&str>, tail: usize) -> Vec<Entry> {
        self.store
            .query(service, tail)
            .into_iter()
            .map(Entry::from_api)
            .collect()
    }
}

/// Creates the log writer, reader, and actor.
pub(crate) fn create() -> (LogWriter, LogReader, LogActor) {
    let (tx, rx) = mpsc::unbounded_channel();
    let epoch = Instant::now();

    let writer = LogWriter {
        tx: tx.clone(),
        epoch,
    };
    let reader = LogReader { tx };
    let actor = LogActor {
        rx,
        store: Store::new(),
        broadcast_tx: broadcast::channel(BROADCAST_CAPACITY).0,
    };

    (writer, reader, actor)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use granola_api_io::Source as _;
    use granola_supervisor::log::MAX_ENTRIES_PER_SERVICE;
    use tokio::sync::broadcast::error::RecvError;

    use super::*;

    // Appends a stdout info message for the `svc` test service.
    fn append_message(writer: &LogWriter, message: String) {
        writer.append("svc", Stream::Stdout, Level::Info, message);
    }

    // Appends a stdout info message for an arbitrary test service.
    fn append_entry(writer: &LogWriter, service: &str, message: String) {
        writer.append(service, Stream::Stdout, Level::Info, message);
    }

    // Fills the ring buffer of service `svc` with `count + 1` messages.
    fn fill_ring(writer: &LogWriter, count: usize) {
        for number in 0..=count {
            writer.append("svc", Stream::Stdout, Level::Info, format!("msg{number}"));
        }
    }

    #[tokio::test]
    async fn append_and_query_single_service() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());

        // ACT
        writer.append("svc", Stream::Stdout, Level::Info, "hello".to_owned());
        writer.append("svc", Stream::Stdout, Level::Info, "world".to_owned());

        // ASSERT
        let entries = reader.query(Some("svc".to_owned()), 0).await;
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("hello")
        );
        assert_eq!(
            entries.get(1).map(|entry| entry.message.as_str()),
            Some("world")
        );
    }

    #[tokio::test]
    async fn query_service_with_tail_returns_last_n() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());
        (0..5_u32).for_each(|number| append_message(&writer, format!("msg{number}")));

        // ACT
        let entries = reader.query(Some("svc".to_owned()), 3).await;

        // ASSERT
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("msg2")
        );
        assert_eq!(
            entries.get(1).map(|entry| entry.message.as_str()),
            Some("msg3")
        );
        assert_eq!(
            entries.get(2).map(|entry| entry.message.as_str()),
            Some("msg4")
        );
    }

    #[tokio::test]
    async fn query_unknown_service_returns_empty() {
        // ARRANGE
        let (_writer, reader, actor) = create();
        tokio::spawn(actor.run());

        // ACT
        let entries = reader.query(Some("no-such-svc".to_owned()), 0).await;

        // ASSERT
        assert_eq!(entries.len(), 0);
    }

    #[tokio::test]
    async fn query_none_service_returns_all_sorted_by_timestamp() {
        // ARRANGE
        let (writer, reader, actor) = create();
        let handle = tokio::spawn(actor.run());

        writer.append("svc-b", Stream::Stdout, Level::Info, "from-b".to_owned());
        writer.append("svc-a", Stream::Stdout, Level::Info, "from-a".to_owned());

        tokio::task::yield_now().await;

        // ACT
        let entries = reader.query(None, 0).await;
        drop(handle);

        // ASSERT
        assert_eq!(entries.len(), 2);
        let timestamps: Vec<u64> = entries.iter().map(|entry| entry.timestamp_nanos).collect();
        let sorted = timestamps.is_sorted();
        assert!(sorted, "timestamps should be sorted: {timestamps:?}");
    }

    #[tokio::test]
    async fn query_all_with_tail_returns_last_n_across_services() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());

        (0..4_u32).for_each(|number| append_entry(&writer, "svc-a", format!("a{number}")));
        (0..4_u32).for_each(|number| append_entry(&writer, "svc-b", format!("b{number}")));
        tokio::task::yield_now().await;

        // ACT
        let entries = reader.query(None, 3).await;

        // ASSERT
        assert_eq!(entries.len(), 3);
    }

    #[tokio::test]
    async fn query_empty_string_service_returns_all() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());
        writer.append("svc", Stream::Stdout, Level::Info, "msg".to_owned());
        tokio::task::yield_now().await;

        // ACT
        let entries = reader.query(Some(String::new()), 0).await;

        // ASSERT
        assert_eq!(entries.len(), 1);
    }

    #[tokio::test]
    async fn ring_buffer_evicts_oldest_entry_at_capacity() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());

        fill_ring(&writer, MAX_ENTRIES_PER_SERVICE);
        tokio::task::yield_now().await;

        // ACT
        let entries = reader.query(Some("svc".to_owned()), 0).await;

        // ASSERT
        assert_eq!(entries.len(), MAX_ENTRIES_PER_SERVICE);
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("msg1")
        );
        assert_eq!(
            entries.last().map(|entry| entry.message.as_str()),
            Some(format!("msg{MAX_ENTRIES_PER_SERVICE}").as_str())
        );
    }

    #[tokio::test]
    async fn actor_exits_when_all_senders_dropped() {
        // ARRANGE
        let (writer, reader, actor) = create();
        let handle = tokio::spawn(actor.run());

        // ACT
        drop(writer);
        drop(reader);

        // ASSERT
        tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("actor did not exit within timeout")
            .expect("actor task panicked");
    }

    #[tokio::test]
    async fn subscribe_receives_live_entries() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());

        // ACT
        let mut rx = reader.subscribe().await.expect("subscribe failed");
        writer.append("svc", Stream::Stderr, Level::Error, "live-msg".to_owned());

        // ASSERT
        let entry = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("timed out waiting for broadcast entry")
            .expect("broadcast channel closed");
        assert_eq!(entry.message, "live-msg");
        assert_eq!(entry.stream, Stream::Stderr);
        assert_eq!(entry.level, Level::Error);
        assert_eq!(entry.service, "svc");
    }

    #[tokio::test]
    async fn broadcast_reports_lag_when_receiver_falls_behind() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());
        let mut rx = reader.subscribe().await.expect("subscribe failed");
        let count = BROADCAST_CAPACITY + 9;
        fill_ring(&writer, count - 1);
        let stored = reader.query(Some("svc".to_owned()), 0).await;
        assert_eq!(stored.len(), count);

        // ACT
        let result = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("timed out waiting for lagged receiver");

        // ASSERT
        assert!(
            matches!(result, Err(RecvError::Lagged(_))),
            "expected lag error, got {result:?}"
        );
    }

    #[tokio::test]
    async fn broadcast_closes_when_actor_exits() {
        // ARRANGE
        let (writer, reader, actor) = create();
        let handle = tokio::spawn(actor.run());
        let mut rx = reader.subscribe().await.expect("subscribe failed");
        drop(writer);
        drop(reader);

        // ACT
        let result = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("timed out waiting for closed broadcast");

        // ASSERT
        assert!(matches!(result, Err(RecvError::Closed)));
        handle.await.expect("actor task");
    }

    #[tokio::test]
    async fn subscribe_returns_none_when_actor_is_gone() {
        // ARRANGE
        let (_writer, reader, actor) = create();
        drop(actor);

        // ACT
        let subscription = reader.subscribe().await;

        // ASSERT
        assert!(subscription.is_none());
    }

    #[tokio::test]
    async fn log_entry_stream_field_preserved() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());

        // ACT
        writer.append("svc", Stream::Stdout, Level::Info, "out".to_owned());
        writer.append("svc", Stream::Stderr, Level::Error, "err".to_owned());

        let entries = reader.query(Some("svc".to_owned()), 0).await;

        // ASSERT
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries.first().map(|entry| entry.stream),
            Some(Stream::Stdout)
        );
        assert_eq!(
            entries.get(1).map(|entry| entry.stream),
            Some(Stream::Stderr)
        );
    }

    #[tokio::test]
    async fn query_all_tail_larger_than_total_returns_all() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());
        append_message(&writer, "a".to_owned());
        append_message(&writer, "b".to_owned());

        // ACT
        let result = reader.query(None, 100).await;

        // ASSERT
        assert_eq!(result.len(), 2);
    }

    #[tokio::test]
    async fn query_service_tail_larger_than_ring_returns_all() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());
        append_message(&writer, "a".to_owned());
        append_message(&writer, "b".to_owned());

        // ACT
        let result = reader.query(Some("svc".to_owned()), 50).await;

        // ASSERT
        assert_eq!(result.len(), 2);
    }

    #[tokio::test]
    async fn append_preserves_log_level() {
        // ARRANGE
        let (writer, reader, actor) = create();
        tokio::spawn(actor.run());
        // ACT
        writer.append("svc", Stream::Stdout, Level::Debug, "dbg".to_owned());
        writer.append("svc", Stream::Stdout, Level::Warn, "wrn".to_owned());
        writer.append("svc", Stream::Stderr, Level::Error, "err".to_owned());
        let entries = reader.query(Some("svc".to_owned()), 0).await;
        // ASSERT
        assert_eq!(entries.len(), 3);
        assert_eq!(entries.first().map(|entry| entry.level), Some(Level::Debug));
        assert_eq!(entries.get(1).map(|entry| entry.level), Some(Level::Warn));
        assert_eq!(entries.get(2).map(|entry| entry.level), Some(Level::Error));
    }
}
