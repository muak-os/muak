//! In-memory log ring storage and query semantics.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;

use granola_api::log::{Entry, Level, Stream};

/// Maximum number of entries kept per service.
pub const MAX_ENTRIES_PER_SERVICE: usize = 2000;

/// Per-service ring buffers with merged query semantics.
#[derive(Debug, Default)]
pub struct Store {
    entries: BTreeMap<String, VecDeque<StoredEntry>>,
}

impl Store {
    /// Creates an empty log store.
    #[must_use = "the store owns the captured log entries"]
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Appends one owned log line to the service ring, evicting the oldest entry.
    pub fn append(
        &mut self,
        timestamp_nanos: u64,
        service: &str,
        stream: Stream,
        level: Level,
        message: String,
    ) {
        let stored = StoredEntry {
            timestamp_nanos,
            stream,
            level,
            message,
        };
        if let Some(ring) = self.entries.get_mut(service) {
            push_ring(ring, stored);

            return;
        }

        let mut ring = VecDeque::with_capacity(MAX_ENTRIES_PER_SERVICE);
        push_ring(&mut ring, stored);
        self.entries.insert(String::from(service), ring);
    }

    /// Queries stored entries, optionally filtered by service and limited to a tail.
    ///
    /// An empty service name behaves like no filter. A tail of zero returns every
    /// matching entry; a non-zero tail returns only the last entries.
    #[must_use = "the queried entries are the caller's result"]
    pub fn query<'a>(&'a self, service: Option<&str>, tail: usize) -> Vec<Entry<'a>> {
        match service {
            Some(name) if !name.is_empty() => self.query_service(name, tail),
            _ => self.query_all(tail),
        }
    }

    fn query_service<'a>(&'a self, name: &str, tail: usize) -> Vec<Entry<'a>> {
        let Some((service, ring)) = self.entries.get_key_value(name) else {
            return Vec::new();
        };

        if tail == 0 {
            return ring
                .iter()
                .map(|stored| view(service.as_str(), stored))
                .collect();
        }

        ring.iter()
            .rev()
            .take(tail)
            .rev()
            .map(|stored| view(service.as_str(), stored))
            .collect()
    }

    fn query_all(&self, tail: usize) -> Vec<Entry<'_>> {
        let mut all = Vec::new();
        for (service, ring) in &self.entries {
            extend_with_ring(&mut all, service.as_str(), ring);
        }
        all.sort_by_key(|entry| entry.timestamp_nanos);

        if tail == 0 {
            return all;
        }

        let skip = all.len().saturating_sub(tail);

        all.into_iter().skip(skip).collect()
    }
}

#[derive(Debug)]
struct StoredEntry {
    timestamp_nanos: u64,
    stream: Stream,
    level: Level,
    message: String,
}

fn extend_with_ring<'a>(
    all: &mut Vec<Entry<'a>>,
    service: &'a str,
    ring: &'a VecDeque<StoredEntry>,
) {
    for stored in ring {
        all.push(view(service, stored));
    }
}

fn push_ring(ring: &mut VecDeque<StoredEntry>, stored: StoredEntry) {
    if ring.len() >= MAX_ENTRIES_PER_SERVICE {
        ring.pop_front();
    }
    ring.push_back(stored);
}

const fn view<'a>(service: &'a str, stored: &'a StoredEntry) -> Entry<'a> {
    Entry {
        timestamp_nanos: stored.timestamp_nanos,
        service,
        stream: stored.stream,
        level: stored.level,
        message: stored.message.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;
    use alloc::{format, vec};

    use super::*;

    fn append_entry(
        store: &mut Store,
        service: &str,
        stream: Stream,
        level: Level,
        message: &str,
        timestamp_nanos: u64,
    ) {
        store.append(
            timestamp_nanos,
            service,
            stream,
            level,
            String::from(message),
        );
    }

    fn append_message(store: &mut Store, message: String, timestamp_nanos: u64) {
        store.append(timestamp_nanos, "svc", Stream::Stdout, Level::Info, message);
    }

    #[test]
    fn append_and_query_single_service() {
        // ARRANGE
        let mut store = Store::new();

        // ACT
        append_message(&mut store, String::from("hello"), 1);
        append_message(&mut store, String::from("world"), 2);
        let entries = store.query(Some("svc"), 0);

        // ASSERT
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.first().map(|entry| entry.message), Some("hello"));
        assert_eq!(entries.get(1).map(|entry| entry.message), Some("world"));
    }

    #[test]
    fn query_service_with_tail_returns_last_n() {
        // ARRANGE
        let mut store = Store::new();
        for number in 0..5_u32 {
            append_message(&mut store, format!("msg{number}"), u64::from(number));
        }

        // ACT
        let entries = store.query(Some("svc"), 3);

        // ASSERT
        assert_eq!(entries.len(), 3);
        assert_eq!(entries.first().map(|entry| entry.message), Some("msg2"));
        assert_eq!(entries.get(1).map(|entry| entry.message), Some("msg3"));
        assert_eq!(entries.get(2).map(|entry| entry.message), Some("msg4"));
    }

    #[test]
    fn query_unknown_service_returns_empty() {
        // ARRANGE
        let store = Store::new();

        // ACT
        let entries = store.query(Some("no-such-svc"), 0);

        // ASSERT
        assert_eq!(entries.len(), 0);
    }

    #[test]
    fn query_none_service_returns_all_sorted_by_timestamp() {
        // ARRANGE
        let mut store = Store::new();
        append_entry(
            &mut store,
            "svc-b",
            Stream::Stdout,
            Level::Info,
            "from-b",
            20,
        );
        append_entry(
            &mut store,
            "svc-a",
            Stream::Stdout,
            Level::Info,
            "from-a",
            10,
        );

        // ACT
        let entries = store.query(None, 0);

        // ASSERT
        assert_eq!(entries.len(), 2);
        let timestamps = entries
            .iter()
            .map(|entry| entry.timestamp_nanos)
            .collect::<Vec<_>>();
        assert_eq!(timestamps, vec![10, 20]);
        assert_eq!(entries.first().map(|entry| entry.message), Some("from-a"));
    }

    #[test]
    fn query_all_with_tail_returns_last_n_across_services() {
        // ARRANGE
        let mut store = Store::new();
        for number in 0..4_u32 {
            append_entry(
                &mut store,
                "svc-a",
                Stream::Stdout,
                Level::Info,
                &format!("a{number}"),
                u64::from(number),
            );
        }
        for number in 0..4_u32 {
            append_entry(
                &mut store,
                "svc-b",
                Stream::Stdout,
                Level::Info,
                &format!("b{number}"),
                u64::from(number) + 10,
            );
        }

        // ACT
        let entries = store.query(None, 3);

        // ASSERT
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.message)
                .collect::<Vec<_>>(),
            vec!["b1", "b2", "b3"]
        );
    }

    #[test]
    fn query_empty_string_service_returns_all() {
        // ARRANGE
        let mut store = Store::new();
        append_message(&mut store, String::from("msg"), 1);

        // ACT
        let entries = store.query(Some(""), 0);

        // ASSERT
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn ring_buffer_evicts_oldest_entry_at_capacity() {
        // ARRANGE
        let mut store = Store::new();
        for number in 0..=MAX_ENTRIES_PER_SERVICE {
            let timestamp = u64::try_from(number).expect("entry count fits in u64");
            append_message(&mut store, format!("msg{number}"), timestamp);
        }

        // ACT
        let entries = store.query(Some("svc"), 0);

        // ASSERT
        assert_eq!(entries.len(), MAX_ENTRIES_PER_SERVICE);
        assert_eq!(entries.first().map(|entry| entry.message), Some("msg1"));
        assert_eq!(
            entries.last().map(|entry| entry.message),
            Some(format!("msg{MAX_ENTRIES_PER_SERVICE}").as_str())
        );
    }

    #[test]
    fn log_entry_stream_field_preserved() {
        // ARRANGE
        let mut store = Store::new();

        // ACT
        append_entry(&mut store, "svc", Stream::Stdout, Level::Info, "out", 1);
        append_entry(&mut store, "svc", Stream::Stderr, Level::Error, "err", 2);
        let entries = store.query(Some("svc"), 0);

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

    #[test]
    fn query_all_tail_larger_than_total_returns_all() {
        // ARRANGE
        let mut store = Store::new();
        append_message(&mut store, String::from("a"), 1);
        append_message(&mut store, String::from("b"), 2);

        // ACT
        let result = store.query(None, 100);

        // ASSERT
        assert_eq!(result.len(), 2);
    }

    #[test]
    fn query_service_tail_larger_than_ring_returns_all() {
        // ARRANGE
        let mut store = Store::new();
        append_message(&mut store, String::from("a"), 1);
        append_message(&mut store, String::from("b"), 2);

        // ACT
        let result = store.query(Some("svc"), 50);

        // ASSERT
        assert_eq!(result.len(), 2);
    }

    #[test]
    fn append_preserves_log_level() {
        // ARRANGE
        let mut store = Store::new();

        // ACT
        append_entry(&mut store, "svc", Stream::Stdout, Level::Debug, "dbg", 1);
        append_entry(&mut store, "svc", Stream::Stdout, Level::Warn, "wrn", 2);
        append_entry(&mut store, "svc", Stream::Stderr, Level::Error, "err", 3);
        let entries = store.query(Some("svc"), 0);

        // ASSERT
        assert_eq!(entries.len(), 3);
        assert_eq!(entries.first().map(|entry| entry.level), Some(Level::Debug));
        assert_eq!(entries.get(1).map(|entry| entry.level), Some(Level::Warn));
        assert_eq!(entries.get(2).map(|entry| entry.level), Some(Level::Error));
    }
}
