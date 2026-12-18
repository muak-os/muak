//! Overflow retention, capacity refill, and rescheduling helpers for [`Queue`].

use super::{InsertOutcome, Queue, QueueError, State};

pub(super) fn enqueue<K: Ord + Clone>(queue: &mut Queue<K>, key: K, now_ms: u64) -> InsertOutcome {
    if queue.records.contains_key(&key) || queue.pending.contains(&key) {
        return InsertOutcome::Duplicate;
    }
    if queue.records.len() >= queue.capacity {
        let _inserted = queue.pending.insert(key);
        return InsertOutcome::Pending;
    }
    insert_record(queue, key, now_ms, 0);
    promote_pending(queue, now_ms);

    InsertOutcome::Inserted
}

pub(super) fn reschedule<K: Ord + Clone>(
    queue: &mut Queue<K>,
    key: &K,
    now_ms: u64,
    delay_ms: u64,
) -> Result<(), QueueError> {
    let Some(record) = queue.records.get(key) else {
        return Err(QueueError::Invalid);
    };
    if !matches!(record.state, State::InFlight) {
        return Err(QueueError::Invalid);
    }
    let seq = queue.take_seq();
    let due_ms = now_ms.saturating_add(delay_ms);
    if let Some(record) = queue.records.get_mut(key) {
        record.attempts = 0;
        record.state = State::Delayed;
    }
    queue.delayed.insert((due_ms, seq, key.clone()));

    Ok(())
}

pub(super) fn discard_pending<K: Ord + Clone>(queue: &mut Queue<K>, key: &K) -> bool {
    queue.pending.remove(key)
}

pub(super) fn pending_len<K>(queue: &Queue<K>) -> usize {
    queue.pending.len()
}

pub(super) fn len<K>(queue: &Queue<K>) -> usize {
    queue.records.len().saturating_add(queue.pending.len())
}

pub(super) fn is_empty<K>(queue: &Queue<K>) -> bool {
    queue.records.is_empty() && queue.pending.is_empty()
}

pub(super) fn insert_record<K: Ord + Clone>(
    queue: &mut Queue<K>,
    key: K,
    now_ms: u64,
    delay_ms: u64,
) {
    let seq = queue.take_seq();
    let due_ms = now_ms.saturating_add(delay_ms);
    queue.records.insert(
        key.clone(),
        super::Record {
            attempts: 0,
            state: State::Delayed,
        },
    );
    queue.delayed.insert((due_ms, seq, key));
}

pub(super) fn promote_pending<K: Ord + Clone>(queue: &mut Queue<K>, now_ms: u64) {
    while promote_next_pending(queue, now_ms) {}
}

fn promote_next_pending<K: Ord + Clone>(queue: &mut Queue<K>, now_ms: u64) -> bool {
    if queue.records.len() >= queue.capacity {
        return false;
    }
    let Some(key) = queue.pending.iter().next().cloned() else {
        return false;
    };
    let _removed = queue.pending.remove(&key);
    insert_record(queue, key, now_ms, 0);

    true
}
