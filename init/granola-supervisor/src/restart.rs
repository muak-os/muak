//! Restart queue and exit classification.

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use crate::time::Time;

/// Delay before a failed service is attempted again.
pub const DELAY: Duration = Duration::from_secs(1);

const RESCHEDULE_DELAY: Duration = Duration::from_secs(1);

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGPIPE: i32 = 13;
const SIGTERM: i32 = 15;

/// Delayed restart queue ordered by due time.
#[derive(Debug, Default)]
pub struct Queue {
    pending: Vec<Scheduled>,
}

impl Queue {
    /// Creates an empty restart queue.
    #[must_use = "the queue owns pending restart schedules"]
    pub const fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    /// Schedules a service restart after the restart delay from `now`.
    pub fn schedule(&mut self, name: &str, now: Time) {
        self.pending.push(Scheduled {
            name: String::from(name),
            due_at: now.checked_add(DELAY).unwrap_or(now),
        });
    }

    /// Removes every pending restart for `name`.
    pub fn cancel(&mut self, name: &str) {
        self.pending.retain(|restart| restart.name != name);
    }

    /// Returns true when `name` has a pending restart.
    #[must_use = "callers need to know whether a service is already queued"]
    pub fn is_queued(&self, name: &str) -> bool {
        self.pending.iter().any(|restart| restart.name == name)
    }

    /// Removes and returns due restarts whose dependencies are ready.
    ///
    /// Restarts that are not due stay queued. Due restarts whose dependencies
    /// are not ready are rescheduled after the reschedule delay.
    pub fn take_due<F>(&mut self, now: Time, deps_ready: F) -> Vec<String>
    where
        F: Fn(&str) -> bool,
    {
        let prev = core::mem::take(&mut self.pending);
        let mut ready = Vec::new();

        for restart in prev {
            self.resolve_pending(restart, now, &deps_ready, &mut ready);
        }

        ready
    }

    /// Returns the earliest pending due time.
    #[must_use = "callers need the deadline to schedule the next wake"]
    pub fn next_due(&self) -> Option<Time> {
        self.pending.iter().map(|restart| restart.due_at).min()
    }

    fn resolve_pending<G>(
        &mut self,
        restart: Scheduled,
        now: Time,
        deps_ready: &G,
        ready: &mut Vec<String>,
    ) where
        G: Fn(&str) -> bool,
    {
        if now < restart.due_at {
            self.pending.push(restart);

            return;
        }

        if !deps_ready(&restart.name) {
            self.pending.push(Scheduled {
                name: restart.name,
                due_at: now.checked_add(RESCHEDULE_DELAY).unwrap_or(now),
            });

            return;
        }

        ready.push(restart.name);
    }
}

#[derive(Debug)]
struct Scheduled {
    name: String,
    due_at: Time,
}

/// Returns true when an exit is clean and must not be restarted.
#[must_use = "callers must decide whether to restart the service"]
pub const fn is_clean(exit_code: Option<i32>, signal: Option<i32>) -> bool {
    matches!(exit_code, Some(0_i32)) || matches!(signal, Some(SIGHUP | SIGINT | SIGPIPE | SIGTERM))
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn exit_code_zero_is_clean() {
        // ARRANGE
        let exit_code = Some(0_i32);

        // ACT
        let clean = is_clean(exit_code, None);

        // ASSERT
        assert!(clean);
    }

    #[test]
    fn termination_signal_numbers_match_linux() {
        // ARRANGE
        let linux_numbers = [1_i32, 2_i32, 13_i32, 15_i32];

        // ACT
        let constants = [SIGHUP, SIGINT, SIGPIPE, SIGTERM];

        // ASSERT
        assert_eq!(constants, linux_numbers);
    }

    #[test]
    fn termination_signals_are_clean() {
        // ARRANGE
        let linux_numbers = [1_i32, 2_i32, 13_i32, 15_i32];

        // ACT
        let clean = linux_numbers.map(|signal| is_clean(None, Some(signal)));

        // ASSERT
        assert_eq!(clean, [true; 4]);
    }

    #[test]
    fn exit_code_one_is_unclean() {
        // ARRANGE
        let exit_code = Some(1_i32);

        // ACT
        let clean = is_clean(exit_code, None);

        // ASSERT
        assert!(!clean);
    }

    #[test]
    fn sigkill_is_unclean() {
        // ARRANGE
        let signal = Some(9_i32);

        // ACT
        let clean = is_clean(None, signal);

        // ASSERT
        assert!(!clean);
    }

    #[test]
    fn sigsegv_is_unclean() {
        // ARRANGE
        let signal = Some(11_i32);

        // ACT
        let clean = is_clean(None, signal);

        // ASSERT
        assert!(!clean);
    }

    #[test]
    fn missing_exit_cause_is_unclean() {
        // ARRANGE
        let exit_code = None;
        let signal = None;

        // ACT
        let clean = is_clean(exit_code, signal);

        // ASSERT
        assert!(!clean);
    }

    #[test]
    fn schedule_adds_to_pending_queue() {
        // ARRANGE
        let now = Time::from_millis(100);
        let mut queue = Queue::new();

        // ACT
        queue.schedule("test-svc", now);

        // ASSERT
        assert_eq!(queue.pending.len(), 1);
        assert_eq!(
            queue.pending.first().map(|entry| entry.name.as_str()),
            Some("test-svc")
        );
        assert_eq!(
            queue.pending.first().map(|entry| entry.due_at),
            Some(Time::from_millis(1_100))
        );
    }

    #[test]
    fn schedule_marks_service_as_queued() {
        // ARRANGE
        let now = Time::from_millis(100);
        let mut queue = Queue::new();

        // ACT
        queue.schedule("test-svc", now);

        // ASSERT
        assert!(queue.is_queued("test-svc"));
        assert!(!queue.is_queued("other"));
    }

    #[test]
    fn cancel_removes_only_the_named_service() {
        // ARRANGE
        let now = Time::from_millis(100);
        let mut queue = Queue::new();
        queue.schedule("test-svc", now);
        queue.schedule("other", now);

        // ACT
        queue.cancel("test-svc");

        // ASSERT
        assert!(!queue.is_queued("test-svc"));
        assert!(queue.is_queued("other"));
    }

    #[test]
    fn take_due_empty_queue_returns_empty() {
        // ARRANGE
        let mut queue = Queue::new();

        // ACT
        let due = queue.take_due(Time::ZERO, |_| true);

        // ASSERT
        assert_eq!(due, Vec::<String>::new());
    }

    #[test]
    fn take_due_not_yet_due_stays_pending() {
        // ARRANGE
        let now = Time::from_millis(100);
        let mut queue = Queue::new();
        queue.schedule("test-svc", now);

        // ACT
        let due = queue.take_due(now, |_| true);

        // ASSERT
        assert_eq!(due, Vec::<String>::new());
        assert_eq!(queue.pending.len(), 1);
    }

    #[test]
    fn take_due_elapsed_with_deps_ready_returns_name() {
        // ARRANGE
        let now = Time::from_millis(1_000);
        let mut queue = Queue::new();
        queue.pending.push(Scheduled {
            name: String::from("test-svc"),
            due_at: Time::from_millis(999),
        });

        // ACT
        let due = queue.take_due(now, |_| true);

        // ASSERT
        assert_eq!(due, vec![String::from("test-svc")]);
        assert!(queue.pending.is_empty());
    }

    #[test]
    fn take_due_elapsed_but_deps_not_ready_re_queues() {
        // ARRANGE
        let now = Time::from_millis(1_000);
        let mut queue = Queue::new();
        queue.pending.push(Scheduled {
            name: String::from("test-svc"),
            due_at: Time::from_millis(999),
        });

        // ACT
        let due = queue.take_due(now, |_| false);

        // ASSERT
        assert_eq!(due, Vec::<String>::new());
        assert_eq!(queue.pending.len(), 1);
        assert_eq!(
            queue.pending.first().map(|entry| entry.due_at),
            Some(Time::from_millis(2_000))
        );
    }

    #[test]
    fn next_due_empty_queue_returns_none() {
        // ARRANGE
        let queue = Queue::new();

        // ACT
        let next = queue.next_due();

        // ASSERT
        assert!(next.is_none());
    }

    #[test]
    fn next_due_returns_the_earliest_deadline() {
        // ARRANGE
        let mut queue = Queue::new();
        let earliest = Time::from_millis(1_001);
        let latest = Time::from_millis(6_000);
        queue.pending.push(Scheduled {
            name: String::from("late"),
            due_at: latest,
        });
        queue.pending.push(Scheduled {
            name: String::from("early"),
            due_at: earliest,
        });

        // ACT
        let next = queue.next_due();

        // ASSERT
        assert_eq!(next, Some(earliest));
    }

    #[test]
    fn next_due_follows_a_dependency_reschedule() {
        // ARRANGE
        let now = Time::from_millis(1_000);
        let due = Time::from_millis(999);
        let mut queue = Queue::new();
        queue.pending.push(Scheduled {
            name: String::from("test-svc"),
            due_at: due,
        });
        queue.take_due(now, |_| false);

        // ACT
        let next = queue.next_due();

        // ASSERT
        assert!(
            next.is_some_and(|deadline| deadline > due),
            "a dependency reschedule must move the next wake into the future"
        );
    }
}
