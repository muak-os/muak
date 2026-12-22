#[cfg(test)]
mod tests {
    use reconcile_queue::{InsertOutcome, Queue, QueueError};

    #[test]
    fn insert_then_pop_returns_keys_fifo() {
        // ARRANGE
        let mut queue = Queue::new(4, 10, 100);

        // ACT
        let first = queue.insert("a", 0);
        let second = queue.insert("b", 0);

        // ASSERT
        assert_eq!(first, Ok(InsertOutcome::Inserted));
        assert_eq!(second, Ok(InsertOutcome::Inserted));
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.pop_ready(0), Some("a"));
        assert_eq!(queue.pop_ready(0), Some("b"));
        assert_eq!(queue.pop_ready(0), None);
    }

    #[test]
    fn insert_deduplicates_queued_and_in_flight_keys() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 100);

        // ACT
        let queued = queue.insert("a", 0);
        let duplicate_queued = queue.insert("a", 5);
        let popped = queue.pop_ready(0);
        let duplicate_in_flight = queue.insert("a", 10);
        let empty_pop = queue.pop_ready(10);
        let requeued = queue.requeue(&"a", 10);
        let duplicate_requeued = queue.insert("a", 12);
        let attempts_after_requeue = queue.attempts(&"a");
        let due_after_requeue = queue.next_due_ms(10);
        let requeued_pop = queue.pop_ready(20);

        // ASSERT
        assert_eq!(queued, Ok(InsertOutcome::Inserted));
        assert_eq!(duplicate_queued, Ok(InsertOutcome::Duplicate));
        assert_eq!(popped, Some("a"));
        assert_eq!(duplicate_in_flight, Ok(InsertOutcome::Duplicate));
        assert_eq!(empty_pop, None);
        assert_eq!(requeued, Ok(()));
        assert_eq!(duplicate_requeued, Ok(InsertOutcome::Duplicate));
        assert_eq!(attempts_after_requeue, Some(1));
        assert_eq!(due_after_requeue, Some(20));
        assert_eq!(requeued_pop, Some("a"));
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn delayed_key_waits_until_due() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 100);

        // ACT
        let inserted = queue.insert_after("a", 100, 50);
        let early = queue.pop_ready(149);
        let due = queue.next_due_ms(149);
        let popped = queue.pop_ready(150);

        // ASSERT
        assert_eq!(inserted, Ok(InsertOutcome::Inserted));
        assert_eq!(early, None);
        assert_eq!(due, Some(150));
        assert_eq!(popped, Some("a"));
    }

    #[test]
    fn ready_keys_pop_by_insertion_sequence() {
        // ARRANGE
        let mut queue = Queue::new(4, 10, 100);
        queue.insert_after("delayed", 0, 100).unwrap();
        queue.insert("immediate", 0).unwrap();
        queue.insert("later", 0).unwrap();

        // ACT
        let first = queue.pop_ready(0);
        let second = queue.pop_ready(0);
        let delayed = queue.pop_ready(100);

        // ASSERT
        assert_eq!(first, Some("immediate"));
        assert_eq!(second, Some("later"));
        assert_eq!(delayed, Some("delayed"));
    }

    #[test]
    fn delayed_keys_that_become_due_pop_by_insertion_sequence() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 100);
        queue.insert_after("first", 0, 100).unwrap();
        queue.insert_after("second", 0, 50).unwrap();

        // ACT
        let popped = queue.pop_ready(100);

        // ASSERT
        assert_eq!(popped, Some("first"));
        assert_eq!(queue.pop_ready(100), Some("second"));
    }

    #[test]
    fn requeue_backoff_grows_and_caps() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 35);
        queue.insert("a", 0).unwrap();
        queue.pop_ready(0).unwrap();

        // ACT
        let first = queue.requeue(&"a", 0);
        let first_attempts = queue.attempts(&"a");
        let first_due = queue.next_due_ms(0);
        let first_pop = queue.pop_ready(10);
        let second = queue.requeue(&"a", 10);
        let second_attempts = queue.attempts(&"a");
        let second_due = queue.next_due_ms(10);
        let second_pop = queue.pop_ready(30);
        let third = queue.requeue(&"a", 30);
        let third_attempts = queue.attempts(&"a");
        let third_due = queue.next_due_ms(30);
        let third_pop = queue.pop_ready(65);

        // ASSERT
        assert_eq!(first, Ok(()));
        assert_eq!(first_due, Some(10));
        assert_eq!(first_attempts, Some(1));
        assert_eq!(first_pop, Some("a"));
        assert_eq!(second, Ok(()));
        assert_eq!(second_due, Some(30));
        assert_eq!(second_attempts, Some(2));
        assert_eq!(second_pop, Some("a"));
        assert_eq!(third, Ok(()));
        assert_eq!(third_due, Some(65));
        assert_eq!(third_attempts, Some(3));
        assert_eq!(third_pop, Some("a"));
    }

    #[test]
    fn requeue_zero_base_and_saturation() {
        // ARRANGE
        let mut zero = Queue::new(2, 0, 100);
        zero.insert("a", 0).unwrap();
        zero.pop_ready(0).unwrap();
        let mut capped = Queue::new(2, u64::MAX, u64::MAX);
        capped.insert("b", 0).unwrap();
        capped.pop_ready(0).unwrap();

        // ACT
        let zero_requeue = zero.requeue(&"a", 5);
        let saturated_requeue = capped.requeue(&"b", u64::MAX - 1);

        // ASSERT
        assert_eq!(zero_requeue, Ok(()));
        assert_eq!(zero.pop_ready(5), Some("a"));
        assert_eq!(saturated_requeue, Ok(()));
        assert_eq!(capped.next_due_ms(u64::MAX - 1), Some(u64::MAX));
        assert_eq!(capped.pop_ready(u64::MAX - 1), None);
        assert_eq!(capped.pop_ready(u64::MAX), Some("b"));
    }

    #[test]
    fn requeue_rejects_unknown_and_queued_keys() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 100);
        queue.insert("a", 0).unwrap();

        // ACT
        let unknown = queue.requeue(&"missing", 0);
        let queued = queue.requeue(&"a", 0);
        queue.pop_ready(0).unwrap();
        let in_flight = queue.requeue(&"a", 0);
        let requeued = queue.requeue(&"a", 10);

        // ASSERT
        assert_eq!(unknown, Err(QueueError::Invalid));
        assert_eq!(queued, Err(QueueError::Invalid));
        assert_eq!(in_flight, Ok(()));
        assert_eq!(requeued, Err(QueueError::Invalid));
    }

    #[test]
    fn max_attempts_exhausts_requeue() {
        // ARRANGE
        let mut queue = Queue::new(2, 1, 10).with_max_attempts(2);
        queue.insert("a", 0).unwrap();
        queue.pop_ready(0).unwrap();
        queue.requeue(&"a", 0).unwrap();
        queue.pop_ready(1).unwrap();

        // ACT
        let second = queue.requeue(&"a", 1);
        let second_pop = queue.pop_ready(3);
        let exhausted = queue.requeue(&"a", 3);

        // ASSERT
        assert_eq!(second, Ok(()));
        assert_eq!(second_pop, Some("a"));
        assert_eq!(exhausted, Err(QueueError::Exhausted));
        assert_eq!(queue.attempts(&"a"), Some(2));
        assert_eq!(queue.done(&"a"), Ok(()));
        assert!(queue.is_empty());
    }

    #[test]
    fn zero_max_attempts_rejects_first_requeue() {
        // ARRANGE
        let mut queue = Queue::new(1, 1, 10).with_max_attempts(0);
        queue.insert("a", 0).unwrap();
        queue.pop_ready(0).unwrap();

        // ACT
        let result = queue.requeue(&"a", 0);

        // ASSERT
        assert_eq!(result, Err(QueueError::Exhausted));
        assert_eq!(queue.attempts(&"a"), Some(0));
        assert_eq!(queue.done(&"a"), Ok(()));
    }

    #[test]
    fn forget_resets_attempts() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 100);
        queue.insert("a", 0).unwrap();
        queue.pop_ready(0).unwrap();
        queue.requeue(&"a", 0).unwrap();
        queue.pop_ready(10).unwrap();

        // ACT
        let known = queue.forget(&"a");
        let unknown = queue.forget(&"missing");
        let requeue = queue.requeue(&"a", 10);

        // ASSERT
        assert_eq!(known, Ok(()));
        assert_eq!(unknown, Err(QueueError::Invalid));
        assert_eq!(queue.attempts(&"a"), Some(1));
        assert_eq!(requeue, Ok(()));
        assert_eq!(queue.next_due_ms(10), Some(20));
    }

    #[test]
    fn done_removes_in_flight_and_frees_capacity() {
        // ARRANGE
        let mut queue = Queue::new(1, 10, 100);
        queue.insert("a", 0).unwrap();
        queue.pop_ready(0).unwrap();

        // ACT
        let full_in_flight = queue.insert("b", 0);
        let unknown = queue.done(&"missing");
        let done = queue.done(&"a");
        let len_after_done = queue.len();
        let inserted = queue.insert("b", 0);
        let queued = queue.done(&"b");

        // ASSERT
        assert_eq!(full_in_flight, Err(QueueError::Full));
        assert_eq!(unknown, Err(QueueError::Invalid));
        assert_eq!(done, Ok(()));
        assert_eq!(len_after_done, 0);
        assert_eq!(inserted, Ok(InsertOutcome::Inserted));
        assert_eq!(queue.len(), 1);
        assert_eq!(queued, Err(QueueError::Invalid));
    }

    #[test]
    fn zero_capacity_rejects_inserts() {
        // ARRANGE
        let mut queue: Queue<&str> = Queue::new(0, 10, 100);

        // ACT
        let result = queue.insert("a", 0);

        // ASSERT
        assert_eq!(result, Err(QueueError::Full));
        assert_eq!(queue.next_due_ms(0), None);
        assert!(queue.is_empty());
    }

    #[test]
    fn next_due_ms_reports_ready_delayed_and_empty() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 100);
        let mut same_due = Queue::new(2, 10, 100);

        // ACT
        let empty = queue.next_due_ms(100);
        queue.insert_after("a", 100, 50).unwrap();
        queue.insert_after("b", 100, 200).unwrap();
        let earliest = queue.next_due_ms(140);
        let ready = queue.next_due_ms(200);
        let first = queue.pop_ready(200);
        let remaining = queue.next_due_ms(200);
        let early_second = queue.pop_ready(299);
        let second = queue.pop_ready(300);
        same_due.insert_after("x", 50, 50).unwrap();
        same_due.insert_after("y", 50, 50).unwrap();
        let first_same_due = same_due.pop_ready(100);
        let internal_ready_due = same_due.next_due_ms(100);
        let second_same_due = same_due.pop_ready(100);

        // ASSERT
        assert_eq!(empty, None);
        assert_eq!(earliest, Some(150));
        assert_eq!(ready, Some(200));
        assert_eq!(first, Some("a"));
        assert_eq!(remaining, Some(300));
        assert_eq!(early_second, None);
        assert_eq!(second, Some("b"));
        assert_eq!(first_same_due, Some("x"));
        assert_eq!(internal_ready_due, Some(100));
        assert_eq!(second_same_due, Some("y"));
    }

    #[test]
    fn immediate_requeue_goes_behind_ready_keys() {
        // ARRANGE
        let mut queue = Queue::new(2, 0, 0);
        queue.insert("a", 0).unwrap();
        queue.insert("b", 0).unwrap();
        queue.pop_ready(0).unwrap();

        // ACT
        queue.requeue(&"a", 0).unwrap();
        let first = queue.pop_ready(0);
        let second = queue.pop_ready(0);

        // ASSERT
        assert_eq!(first, Some("b"));
        assert_eq!(second, Some("a"));
    }

    #[test]
    fn insert_after_timestamp_saturates() {
        // ARRANGE
        let mut queue = Queue::new(1, 0, 0);

        // ACT
        queue.insert_after("a", u64::MAX, 50).unwrap();

        // ASSERT
        assert_eq!(queue.next_due_ms(u64::MAX), Some(u64::MAX));
        assert_eq!(queue.pop_ready(u64::MAX), Some("a"));
    }

    #[test]
    fn enqueue_retains_overflow_keys_and_refills_after_done() {
        // ARRANGE
        let mut queue = Queue::new(1, 10, 100);

        // ACT
        let first = queue.enqueue("a", 0);
        let second = queue.enqueue("b", 0);
        let duplicate = queue.enqueue("b", 0);
        let pending_before = queue.pending_len();
        let popped_a = queue.pop_ready(0);
        let while_full = queue.pop_ready(0);
        let done_a = queue.done(&"a");
        let popped_b = queue.pop_ready(0);
        let done_b = queue.done(&"b");

        // ASSERT
        assert_eq!(first, InsertOutcome::Inserted);
        assert_eq!(second, InsertOutcome::Pending);
        assert_eq!(duplicate, InsertOutcome::Duplicate);
        assert_eq!(pending_before, 1);
        assert_eq!(popped_a, Some("a"));
        assert_eq!(while_full, None);
        assert_eq!(done_a, Ok(()));
        assert_eq!(popped_b, Some("b"));
        assert_eq!(done_b, Ok(()));
        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);
    }

    #[test]
    fn reschedule_resets_attempts_and_keeps_overflow_pending() {
        // ARRANGE
        let mut queue = Queue::new(1, 10, 100);
        queue.enqueue("one", 0);
        queue.pop_ready(0).unwrap();
        queue.requeue(&"one", 0).unwrap();
        queue.pop_ready(10).unwrap();
        let overflow = queue.enqueue("two", 10);

        // ACT
        let rescheduled = queue.reschedule(&"one", 10, 250);
        let attempts = queue.attempts(&"one");
        let early = queue.pop_ready(259);
        let due = queue.pop_ready(260);
        let pending = queue.pending_len();
        queue.done(&"one").unwrap();
        let next = queue.pop_ready(260);

        // ASSERT
        assert_eq!(overflow, InsertOutcome::Pending);
        assert_eq!(rescheduled, Ok(()));
        assert_eq!(attempts, Some(0));
        assert_eq!(early, None);
        assert_eq!(due, Some("one"));
        assert_eq!(pending, 1);
        assert_eq!(next, Some("two"));
    }

    #[test]
    fn reschedule_rejects_unknown_and_non_in_flight_keys() {
        // ARRANGE
        let mut queue = Queue::new(2, 10, 100);
        queue.insert("a", 0).unwrap();

        // ACT
        let queued = queue.reschedule(&"a", 0, 50);
        let unknown = queue.reschedule(&"missing", 0, 50);
        queue.pop_ready(0).unwrap();
        let in_flight = queue.reschedule(&"a", 5, 50);
        let due = queue.next_due_ms(5);

        // ASSERT
        assert_eq!(queued, Err(QueueError::Invalid));
        assert_eq!(unknown, Err(QueueError::Invalid));
        assert_eq!(in_flight, Ok(()));
        assert_eq!(due, Some(55));
        assert_eq!(queue.pop_ready(54), None);
        assert_eq!(queue.pop_ready(55), Some("a"));
    }

    #[test]
    fn done_promotes_overflow_key_ready_for_non_zero_now() {
        // ARRANGE
        let mut queue = Queue::new(1, 10, 100);
        queue.enqueue("a", 0);
        queue.enqueue("b", 0);
        let first = queue.pop_ready(0);

        // ACT
        queue.done(&"a").unwrap();
        let due = queue.next_due_ms(50);
        let promoted = queue.pop_ready(50);

        // ASSERT
        assert_eq!(first, Some("a"));
        assert_eq!(due, Some(50));
        assert_eq!(promoted, Some("b"));
    }

    #[test]
    fn discard_pending_removes_only_overflow_keys() {
        // ARRANGE
        let mut queue = Queue::new(1, 10, 100);
        queue.enqueue("a", 0);
        queue.enqueue("b", 0);

        // ACT
        let removed = queue.discard_pending(&"b");
        let missing = queue.discard_pending(&"b");
        let pending = queue.pending_len();
        queue.pop_ready(0).unwrap();
        queue.done(&"a").unwrap();

        // ASSERT
        assert!(removed);
        assert!(!missing);
        assert_eq!(pending, 0);
        assert!(queue.is_empty());
        assert_eq!(queue.pop_ready(0), None);
    }
}
