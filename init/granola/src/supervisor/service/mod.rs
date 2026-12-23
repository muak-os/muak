mod transition;

use core::time::Duration;
use std::os::fd::OwnedFd;
use std::time::Instant;

use granola_api::Health;
use granola_api::service::Status;
use serde::Deserialize;

use crate::confinement::Sandbox;

const WINDOW: Duration = Duration::from_secs(60);
pub(super) const MAX_ATTEMPTS: u32 = 5;

/// Blueprint for a supervised service.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Service {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub sandbox: Option<Sandbox>,
}

impl Service {
    /// Splits `command` into an argv vector, respecting single and double quotes.
    pub(crate) fn argv(&self) -> Vec<String> {
        let mut builder = ArgvBuilder::default();
        for ch in self.command.chars() {
            builder.accept(ch);
        }
        builder.flush();
        builder.args
    }
}

// Incremental argv builder that tracks quote state.
#[derive(Default)]
struct ArgvBuilder {
    args: Vec<String>,
    current: String,
    quote: Option<char>,
}

impl ArgvBuilder {
    // Accumulates one command character into the builder.
    fn accept(&mut self, ch: char) {
        match self.quote {
            Some(opening) if ch == opening => self.quote = None,
            Some(_) => self.current.push(ch),
            None => self.accept_unquoted(ch),
        }
    }

    // Accumulates one character while outside of a quoted section.
    fn accept_unquoted(&mut self, ch: char) {
        if ch == '"' || ch == '\'' {
            self.quote = Some(ch);
        } else if ch == ' ' || ch == '\t' {
            self.flush();
        } else {
            self.current.push(ch);
        }
    }

    // Pushes the current word onto the argument list, if any.
    fn flush(&mut self) {
        if self.current.is_empty() {
            return;
        }
        self.args.push(core::mem::take(&mut self.current));
    }
}

/// Runtime state for a single supervised service.
pub(crate) struct ServiceState {
    pub(crate) service: Service,
    pub(crate) pid: Option<i32>,
    status: Status,
    pub(crate) listener_fd: Option<OwnedFd>,
    pub(crate) restart_count: u32,
    pub(crate) last_restart: Option<Instant>,
    pub(crate) last_status: Option<(String, Health)>,
}

impl ServiceState {
    pub(crate) const fn new(service: Service) -> Self {
        Self {
            service,
            pid: None,
            status: Status::Pending,
            listener_fd: None,
            restart_count: 0,
            last_restart: None,
            last_status: None,
        }
    }

    /// Returns the current lifecycle status.
    pub(crate) const fn status(&self) -> &Status {
        &self.status
    }

    /// Records that the service process started with `pid`.
    pub(crate) fn mark_started(&mut self, pid: i32) -> bool {
        if !self.apply(transition::Event::Started) {
            return false;
        }
        self.pid = Some(pid);
        true
    }

    /// Marks the service ready and resets its restart counter.
    pub(crate) fn mark_ready(&mut self) -> bool {
        if !self.apply(transition::Event::Ready) {
            return false;
        }
        self.restart_count = 0;
        true
    }

    /// Marks the service degraded after a degraded or unhealthy health report.
    pub(crate) fn mark_degraded(&mut self) -> bool {
        self.apply(transition::Event::Degraded)
    }

    /// Restores a degraded service to ready without changing other lifecycle statuses.
    pub(crate) fn mark_healthy(&mut self) -> bool {
        self.apply(transition::Event::Healthy)
    }

    /// Marks the service stopping.
    pub(crate) fn mark_stopping(&mut self) -> bool {
        self.apply(transition::Event::Stopping)
    }

    /// Marks the service permanently failed.
    pub(crate) fn fail(&mut self) -> bool {
        if !self.apply(transition::Event::Failed) {
            return false;
        }
        kmsg::error!(
            "Service {} failed permanently after {} restarts",
            self.service.name,
            self.restart_count
        );
        true
    }

    /// Starts a new restart attempt, returning the service to pending.
    pub(crate) fn begin_restart_attempt(&mut self) -> bool {
        if !self.apply(transition::Event::RestartAttempt) {
            return false;
        }
        self.restart_count = self.restart_count.saturating_add(1);
        self.last_restart = Some(Instant::now());
        true
    }

    /// Determines whether the service may be restarted under the restart policy.
    pub(crate) fn should_restart(&self) -> bool {
        if let Some(last) = self.last_restart
            && last.elapsed() > WINDOW
        {
            return true;
        }
        self.restart_count < MAX_ATTEMPTS
    }

    fn apply(&mut self, event: transition::Event) -> bool {
        let Some(status) = transition::target(&self.status, event) else {
            return false;
        };
        self.status = status;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn make_state() -> ServiceState {
        let service = Service {
            name: "test-svc".to_owned(),
            command: String::new(),
            depends_on: vec![],
            sandbox: None,
        };
        ServiceState::new(service)
    }

    fn state_with(status: &Status) -> ServiceState {
        let mut state = make_state();
        match *status {
            Status::Pending => {}
            Status::Starting => {
                state.mark_started(42);
            }
            Status::Ready => {
                state.mark_ready();
            }
            Status::Degraded => {
                state.mark_degraded();
            }
            Status::Stopping => {
                state.mark_stopping();
            }
            Status::Failed => {
                state.fail();
            }
        }
        state
    }

    #[test]
    fn stopping_status_does_not_suppress_restart() {
        // ARRANGE
        let mut state = make_state();
        state.mark_stopping();

        // ACT
        let restart = state.should_restart();

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn fresh_service_restarts_on_failure() {
        // ARRANGE
        let mut state = make_state();
        state.fail();

        // ACT
        let restart = state.should_restart();

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn at_max_attempts_does_not_restart() {
        // ARRANGE
        let mut state = make_state();
        state.fail();
        state.restart_count = MAX_ATTEMPTS;
        state.last_restart = Some(Instant::now());

        // ACT
        let restart = state.should_restart();

        // ASSERT
        assert!(!restart);
    }

    #[test]
    fn below_max_attempts_restarts() {
        // ARRANGE
        let mut state = make_state();
        state.fail();
        state.restart_count = MAX_ATTEMPTS - 1;
        state.last_restart = Some(Instant::now());

        // ACT
        let restart = state.should_restart();

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn restart_allowed_after_window_expires() {
        // ARRANGE
        let mut state = make_state();
        state.fail();
        state.restart_count = MAX_ATTEMPTS;
        let long_ago = Instant::now()
            .checked_sub(WINDOW)
            .and_then(|instant| instant.checked_sub(Duration::from_secs(1)));
        state.last_restart = long_ago;

        // ACT
        let restart = state.should_restart();

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn mark_started_sets_pid_and_starting() {
        // ARRANGE
        let mut state = make_state();

        // ACT
        let applied = state.mark_started(42);

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Starting);
        assert_eq!(state.pid, Some(42_i32));
    }

    #[test]
    fn mark_started_is_rejected_when_not_pending() {
        // ARRANGE
        let mut state = make_state();
        state.mark_ready();

        // ACT
        let applied = state.mark_started(42);

        // ASSERT
        assert!(!applied);
        assert_eq!(state.status, Status::Ready);
        assert_eq!(state.pid, None);
    }

    #[test]
    fn mark_ready_sets_ready_and_resets_restart_count() {
        // ARRANGE
        let mut state = make_state();
        state.mark_started(42);
        state.restart_count = 3;

        // ACT
        let applied = state.mark_ready();

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Ready);
        assert_eq!(state.restart_count, 0);
        assert_eq!(state.pid, Some(42_i32));
    }

    #[test]
    fn mark_ready_is_rejected_from_stopping() {
        // ARRANGE
        let mut state = make_state();
        state.mark_stopping();
        state.restart_count = 3;

        // ACT
        let applied = state.mark_ready();

        // ASSERT
        assert!(!applied);
        assert_eq!(state.status, Status::Stopping);
        assert_eq!(state.restart_count, 3);
    }

    #[test]
    fn mark_stopping_sets_stopping() {
        // ARRANGE
        let mut state = make_state();
        state.mark_started(42);

        // ACT
        let applied = state.mark_stopping();

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Stopping);
    }

    #[test]
    fn mark_stopping_is_rejected_from_failed() {
        // ARRANGE
        let mut state = make_state();
        state.fail();

        // ACT
        let applied = state.mark_stopping();

        // ASSERT
        assert!(!applied);
        assert_eq!(state.status, Status::Failed);
    }

    #[test]
    fn fail_sets_failed_from_running_statuses() {
        // ARRANGE
        let mut state = make_state();
        state.mark_started(42);
        state.mark_ready();

        // ACT
        let applied = state.fail();

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Failed);
    }

    #[test]
    fn fail_is_accepted_when_already_failed() {
        // ARRANGE
        let mut state = make_state();
        state.fail();

        // ACT
        let applied = state.fail();

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Failed);
    }

    #[test]
    fn begin_restart_attempt_sets_pending_and_counts_attempt() {
        // ARRANGE
        let mut state = make_state();
        state.fail();

        // ASSERT (initial state)
        assert_eq!(state.restart_count, 0);

        // ACT
        let applied = state.begin_restart_attempt();

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Pending);
        assert_eq!(state.restart_count, 1);
        assert!(state.last_restart.is_some());
    }

    #[test]
    fn begin_restart_attempt_saturates_restart_count() {
        // ARRANGE
        let mut state = make_state();
        state.restart_count = u32::MAX;

        // ACT
        state.begin_restart_attempt();

        // ASSERT
        assert_eq!(state.restart_count, u32::MAX);
    }

    #[test]
    fn mark_degraded_sets_degraded() {
        // ARRANGE
        let mut state = make_state();
        state.mark_started(42);
        state.mark_ready();

        // ACT
        let applied = state.mark_degraded();

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Degraded);
    }

    #[test]
    fn mark_degraded_is_rejected_from_failed() {
        // ARRANGE
        let mut state = make_state();
        state.fail();

        // ACT
        let applied = state.mark_degraded();

        // ASSERT
        assert!(!applied);
        assert_eq!(state.status, Status::Failed);
    }

    #[test]
    fn mark_healthy_restores_ready_from_degraded() {
        // ARRANGE
        let mut state = make_state();
        state.mark_degraded();

        // ACT
        let applied = state.mark_healthy();

        // ASSERT
        assert!(applied);
        assert_eq!(state.status, Status::Ready);
    }

    #[test]
    fn mark_healthy_preserves_non_degraded_statuses() {
        // ARRANGE
        let statuses = [
            Status::Pending,
            Status::Starting,
            Status::Ready,
            Status::Stopping,
        ];

        for status in statuses {
            let mut state = state_with(&status);

            // ACT
            let applied = state.mark_healthy();

            // ASSERT
            assert!(!applied, "unexpected healthy transition from {status:?}");
            assert_eq!(state.status, status);
        }
    }
}
