use core::time::Duration;
use std::time::Instant;

use granola_api::service::Status;

use super::service::Instance;

const DELAY: Duration = Duration::from_secs(1);
pub(super) const MAX_ATTEMPTS: u32 = 5;
const WINDOW: Duration = Duration::from_secs(60);

/// Delay applied when a restart is due but its dependencies are not ready.
const RESCHEDULE_DELAY: Duration = Duration::from_secs(1);

// Signals that terminate a non-oneshot service cleanly, as systemd classifies them.
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGPIPE: i32 = 13;
const SIGTERM: i32 = 15;

/// A pending restart entry with a scheduled time.
struct Scheduled {
    name: String,
    due_at: Instant,
}

/// Manages restarts scheduling and policy decisions.
pub(super) struct Queue {
    pending: Vec<Scheduled>,
}

impl Queue {
    pub(super) const fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    /// Determines whether a service should be restarted based on its
    /// restart count and the restart window.
    pub(super) fn should_restart(state: &Instance) -> bool {
        if let Some(last) = state.last_restart
            && last.elapsed() > WINDOW
        {
            return true;
        }

        state.restart_count < MAX_ATTEMPTS
    }

    /// Schedules a service for restart after the configured delay.
    pub(super) fn schedule(&mut self, state: &mut Instance) {
        Self::begin_attempt(state);
        Self::log_retry(state);
        self.enqueue(&state.service.name);
    }

    /// Counts a failed spawn attempt and either queues a delayed retry or marks
    /// the service failed once the attempt budget is exhausted.
    pub(super) fn record_spawn_failure(&mut self, state: &mut Instance, error: &str) {
        Self::begin_attempt(state);
        kmsg::error!(
            "Failed to spawn service {} (attempt {}/{}): {error}",
            state.service.name,
            state.restart_count,
            MAX_ATTEMPTS
        );

        if state.restart_count >= MAX_ATTEMPTS {
            self.cancel(&state.service.name);
            Self::mark_failed(state);
            kmsg::error!(
                "Service {} stays failed, last spawn error: {error}",
                state.service.name
            );
            return;
        }

        Self::log_retry(state);
        self.enqueue(&state.service.name);
    }

    /// Returns whether the service already has a restart scheduled.
    pub(super) fn is_queued(&self, name: &str) -> bool {
        self.pending.iter().any(|restart| restart.name == name)
    }

    /// Marks a service as permanently failed.
    pub(super) fn mark_failed(state: &mut Instance) {
        state.status = Status::Failed;
        kmsg::error!(
            "Service {} failed permanently after {} restarts",
            state.service.name,
            state.restart_count
        );
    }

    /// Returns the names of services whose restart delay has elapsed.
    pub(super) fn take_due<F>(&mut self, deps_ready: F) -> Vec<String>
    where
        F: Fn(&str) -> bool,
    {
        let now = Instant::now();
        let prev = core::mem::take(&mut self.pending);
        let mut ready = Vec::new();

        for restart in prev {
            self.resolve_pending(restart, now, &deps_ready, &mut ready);
        }

        ready
    }

    /// Returns the earliest scheduled restart time, if any restart is pending.
    pub(super) fn next_due(&self) -> Option<Instant> {
        self.pending.iter().map(|restart| restart.due_at).min()
    }

    // Increments the attempt counter and returns the service to `Pending`.
    fn begin_attempt(state: &mut Instance) {
        state.status = Status::Pending;
        state.restart_count = state.restart_count.saturating_add(1);
        state.last_restart = Some(Instant::now());
    }

    // Logs the scheduled retry and the delay applied before it runs.
    fn log_retry(state: &Instance) {
        kmsg::info!(
            "Will restart {} (attempt {}/{}) after {:?}",
            state.service.name,
            state.restart_count,
            MAX_ATTEMPTS,
            DELAY
        );
    }

    // Queues a restart for the named service, due after the restart delay.
    fn enqueue(&mut self, name: &str) {
        self.pending.push(Scheduled {
            name: name.to_owned(),
            due_at: Instant::now()
                .checked_add(DELAY)
                .unwrap_or_else(Instant::now),
        });
    }

    // Drops every pending restart for the named service.
    fn cancel(&mut self, name: &str) {
        self.pending.retain(|restart| restart.name != name);
    }

    // Either re-queues a pending restart or collects it as ready to run.
    fn resolve_pending<G>(
        &mut self,
        restart: Scheduled,
        now: Instant,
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

/// Waits until the given restart deadline, or forever when no restart is pending.
pub(super) async fn wait(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline.into()).await;
    }
}

/// Returns whether an exit cause counts as clean: exit code 0, or termination by
/// SIGHUP, SIGINT, SIGPIPE or SIGTERM. Anything else is unclean and restarts.
pub(super) fn is_clean(exit_code: Option<i32>, signal: Option<i32>) -> bool {
    if exit_code == Some(0_i32) {
        return true;
    }

    matches!(signal, Some(SIGHUP | SIGINT | SIGPIPE | SIGTERM))
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::Instant;

    use super::*;
    use crate::supervisor::service::{Instance, Service};

    fn make_state(status: Status) -> Instance {
        let svc = Service {
            name: "test-svc".to_owned(),
            command: String::new(),
            depends_on: vec![],
            sandbox: None,
        };
        let mut state = Instance::new(svc);
        state.status = status;
        state
    }

    #[test]
    fn stopping_status_does_not_suppress_restart() {
        // ARRANGE
        let state = make_state(Status::Stopping);

        // ACT
        let restart = Queue::should_restart(&state);

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn fresh_service_restarts_on_failure() {
        // ARRANGE
        let state = make_state(Status::Failed);

        // ACT
        let restart = Queue::should_restart(&state);

        // ASSERT
        assert!(restart);
    }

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
    fn at_max_attempts_does_not_restart() {
        // ARRANGE
        let mut state = make_state(Status::Failed);
        state.restart_count = MAX_ATTEMPTS;
        state.last_restart = Some(Instant::now());

        // ACT
        let restart = Queue::should_restart(&state);

        // ASSERT
        assert!(!restart);
    }

    #[test]
    fn below_max_attempts_restarts() {
        // ARRANGE
        let mut state = make_state(Status::Failed);
        state.restart_count = MAX_ATTEMPTS - 1;
        state.last_restart = Some(Instant::now());

        // ACT
        let restart = Queue::should_restart(&state);

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn restart_allowed_after_window_expires() {
        // ARRANGE
        let mut state = make_state(Status::Failed);
        state.restart_count = MAX_ATTEMPTS;
        let long_ago = Instant::now()
            .checked_sub(WINDOW)
            .and_then(|instant| instant.checked_sub(Duration::from_secs(1)));
        state.last_restart = long_ago;

        // ACT
        let restart = Queue::should_restart(&state);

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn schedule_increments_count_and_sets_pending() {
        // ARRANGE
        let mut queue = Queue::new();
        let mut state = make_state(Status::Failed);

        // ASSERT (initial state)
        assert_eq!(state.restart_count, 0);

        // ACT
        queue.schedule(&mut state);

        // ASSERT
        assert_eq!(state.restart_count, 1);
        assert_eq!(state.status, Status::Pending);
        assert!(state.last_restart.is_some());
    }

    #[test]
    fn schedule_adds_to_pending_queue() {
        // ARRANGE
        let mut queue = Queue::new();
        let mut state = make_state(Status::Failed);

        // ACT
        queue.schedule(&mut state);

        // ASSERT
        assert_eq!(queue.pending.len(), 1);
        assert_eq!(
            queue.pending.first().map(|entry| entry.name.as_str()),
            Some("test-svc")
        );
    }

    #[test]
    fn mark_failed_sets_status() {
        // ARRANGE
        let mut state = make_state(Status::Failed);
        state.restart_count = 5;

        // ACT
        Queue::mark_failed(&mut state);

        // ASSERT
        assert_eq!(state.status, Status::Failed);
    }

    #[test]
    fn spawn_failure_below_max_attempts_is_queued() {
        // ARRANGE
        let mut queue = Queue::new();
        let mut state = make_state(Status::Pending);

        // ACT
        queue.record_spawn_failure(&mut state, "Binary not found");
        let due = queue.take_due(|_| true);

        // ASSERT
        assert!(due.is_empty(), "retry must not be due immediately");
        assert_eq!(state.status, Status::Pending);
        assert_eq!(state.restart_count, 1);
        assert!(queue.is_queued("test-svc"));
    }

    #[test]
    fn spawn_failure_at_max_attempts_marks_failed() {
        // ARRANGE
        let mut queue = Queue::new();
        let mut state = make_state(Status::Pending);
        state.restart_count = MAX_ATTEMPTS - 1;

        // ACT
        queue.record_spawn_failure(&mut state, "Binary not found");

        // ASSERT
        assert_eq!(state.status, Status::Failed);
        assert_eq!(state.restart_count, MAX_ATTEMPTS);
        assert!(!queue.is_queued("test-svc"));
    }

    #[test]
    fn take_due_empty_queue_returns_empty() {
        // ARRANGE
        let mut queue = Queue::new();

        // ACT
        let due = queue.take_due(|_| true);

        // ASSERT
        assert_eq!(due, Vec::<String>::new());
    }

    #[test]
    fn take_due_not_yet_due_stays_pending() {
        // ARRANGE
        let mut queue = Queue::new();
        let mut state = make_state(Status::Failed);
        queue.schedule(&mut state);

        // ACT
        let due = queue.take_due(|_| true);

        // ASSERT
        assert_eq!(due, Vec::<String>::new());
        assert_eq!(queue.pending.len(), 1);
    }

    #[test]
    fn take_due_elapsed_with_deps_ready_returns_name() {
        // ARRANGE
        let mut queue = Queue::new();
        queue.pending.push(Scheduled {
            name: "test-svc".to_owned(),
            due_at: Instant::now()
                .checked_sub(Duration::from_millis(1))
                .expect("valid instant"),
        });

        // ACT
        let due = queue.take_due(|_| true);

        // ASSERT
        assert_eq!(due, vec!["test-svc".to_owned()]);
        assert!(queue.pending.is_empty());
    }

    #[test]
    fn take_due_elapsed_but_deps_not_ready_re_queues() {
        // ARRANGE
        let mut queue = Queue::new();
        queue.pending.push(Scheduled {
            name: "test-svc".to_owned(),
            due_at: Instant::now()
                .checked_sub(Duration::from_millis(1))
                .expect("valid instant"),
        });

        // ACT
        let due = queue.take_due(|_| false);

        // ASSERT
        assert_eq!(due, Vec::<String>::new());
        assert_eq!(queue.pending.len(), 1);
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
        let now = Instant::now();
        let earliest = now.checked_add(Duration::from_millis(1)).expect("instant");
        let latest = now.checked_add(Duration::from_secs(5)).expect("instant");
        queue.pending.push(Scheduled {
            name: "late".to_owned(),
            due_at: latest,
        });
        queue.pending.push(Scheduled {
            name: "early".to_owned(),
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
        let mut queue = Queue::new();
        let elapsed = Instant::now()
            .checked_sub(Duration::from_millis(1))
            .expect("valid instant");
        queue.pending.push(Scheduled {
            name: "test-svc".to_owned(),
            due_at: elapsed,
        });
        queue.take_due(|_| false);

        // ACT
        let next = queue.next_due();

        // ASSERT
        assert!(
            next.is_some_and(|deadline| deadline > elapsed),
            "a dependency reschedule must move the next wake into the future"
        );
    }
}
