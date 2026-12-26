//! Service definitions and runtime lifecycle state.

pub mod argv;
mod transition;

use alloc::string::String;
use alloc::vec::Vec;

use granola_api::Health;
use granola_api::service::Status;

use crate::time::Time;

/// Maximum restart attempts inside the restart window.
pub const MAX_ATTEMPTS: u32 = 5;

const WINDOW_MILLIS: u64 = 60_000;

/// Blueprint for a supervised service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// Unique service name.
    pub name: String,
    /// Command line executed to start the service.
    pub command: String,
    /// Names of services that must be ready before this one starts.
    pub depends_on: Vec<String>,
}

impl Service {
    /// Splits the command line into arguments, respecting single and double quotes.
    #[must_use = "the parsed argv is the spawn input"]
    pub fn argv(&self) -> Vec<String> {
        argv::parse(&self.command)
    }
}

/// Runtime state for a single supervised service.
#[derive(Debug)]
pub struct State {
    pub(crate) service: Service,
    pub(crate) pid: Option<i32>,
    status: Status,
    pub(crate) restart_count: u32,
    pub(crate) last_restart: Option<Time>,
    pub(crate) last_status: Option<(String, Health)>,
}

impl State {
    /// Creates pending state for a service definition.
    #[must_use = "the state owns the service lifecycle"]
    pub const fn new(service: Service) -> Self {
        Self {
            service,
            pid: None,
            status: Status::Pending,
            restart_count: 0,
            last_restart: None,
            last_status: None,
        }
    }

    /// Returns the current lifecycle status.
    #[must_use = "callers need the lifecycle status to report or decide"]
    pub const fn status(&self) -> Status {
        self.status
    }

    /// Returns the tracked process identifier while the service runs.
    #[must_use = "callers need the tracked PID to attribute notifications"]
    pub const fn pid(&self) -> Option<i32> {
        self.pid
    }

    /// Returns the number of restarts attempted for the service.
    #[must_use = "callers need the restart count to report status"]
    pub const fn restart_count(&self) -> u32 {
        self.restart_count
    }

    /// Returns the time of the last restart attempt.
    #[must_use = "callers need the last restart time to inspect policy"]
    pub const fn last_restart(&self) -> Option<Time> {
        self.last_restart
    }

    /// Returns the last reported status text and health.
    #[must_use = "callers need the reported status to build the status view"]
    pub fn last_status(&self) -> Option<(&str, Health)> {
        self.last_status
            .as_ref()
            .map(|pair| (pair.0.as_str(), pair.1))
    }

    /// Returns the immutable service definition owned by this state.
    #[must_use = "callers need the service definition to resolve dependencies"]
    pub const fn service(&self) -> &Service {
        &self.service
    }

    /// Records that the service process started with `pid`.
    pub fn mark_started(&mut self, pid: i32) -> bool {
        if !self.apply(transition::Event::Started) {
            return false;
        }

        self.pid = Some(pid);

        true
    }

    /// Marks the service ready and resets its restart counter.
    pub fn mark_ready(&mut self) -> bool {
        if !self.apply(transition::Event::Ready) {
            return false;
        }

        self.restart_count = 0;

        true
    }

    /// Marks the service degraded after a degraded or unhealthy health report.
    pub fn mark_degraded(&mut self) -> bool {
        self.apply(transition::Event::Degraded)
    }

    /// Restores a degraded service to ready without changing other lifecycle statuses.
    pub fn mark_healthy(&mut self) -> bool {
        self.apply(transition::Event::Healthy)
    }

    /// Marks the service stopping.
    pub fn mark_stopping(&mut self) -> bool {
        self.apply(transition::Event::Stopping)
    }

    /// Marks the service permanently failed.
    pub fn fail(&mut self) -> bool {
        self.apply(transition::Event::Failed)
    }

    /// Starts a new restart attempt, returning the service to pending.
    pub fn begin_restart_attempt(&mut self, now: Time) -> bool {
        if !self.apply(transition::Event::RestartAttempt) {
            return false;
        }

        self.restart_count = self.restart_count.saturating_add(1);
        self.last_restart = Some(now);

        true
    }

    /// Determines whether the service may be restarted under the restart policy.
    #[must_use = "callers must decide whether to schedule or fail the service"]
    pub const fn should_restart(&self, now: Time) -> bool {
        if let Some(last) = self.last_restart
            && now.as_millis().saturating_sub(last.as_millis()) > WINDOW_MILLIS
        {
            return true;
        }

        self.restart_count < MAX_ATTEMPTS
    }

    pub(crate) fn clear_process(&mut self) {
        self.pid = None;
        self.last_status = None;
    }

    pub(crate) fn set_last_status(&mut self, text: String, health: Health) {
        self.last_status = Some((text, health));
    }

    fn apply(&mut self, event: transition::Event) -> bool {
        let Some(status) = transition::target(self.status, event) else {
            return false;
        };

        self.status = status;

        true
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    fn make_state() -> State {
        State::new(Service {
            name: String::from("test-svc"),
            command: String::new(),
            depends_on: Vec::new(),
        })
    }

    fn state_with(status: Status) -> State {
        let mut state = make_state();
        match status {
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
    fn service_argv_parses_command() {
        // ARRANGE
        let service = Service {
            name: String::from("svc"),
            command: String::from("/sbin/svc --name \"hello world\""),
            depends_on: Vec::new(),
        };

        // ACT
        let argv = service.argv();

        // ASSERT
        assert_eq!(
            argv,
            vec![
                String::from("/sbin/svc"),
                String::from("--name"),
                String::from("hello world"),
            ]
        );
    }

    #[test]
    fn stopping_status_does_not_suppress_restart() {
        // ARRANGE
        let mut state = make_state();
        state.mark_stopping();

        // ACT
        let restart = state.should_restart(Time::ZERO);

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn fresh_service_restarts_on_failure() {
        // ARRANGE
        let mut state = make_state();
        state.fail();

        // ACT
        let restart = state.should_restart(Time::ZERO);

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn at_max_attempts_does_not_restart() {
        // ARRANGE
        let now = Time::from_millis(1_000);
        let mut state = make_state();
        state.fail();
        state.restart_count = MAX_ATTEMPTS;
        state.last_restart = Some(now);

        // ACT
        let restart = state.should_restart(now);

        // ASSERT
        assert!(!restart);
    }

    #[test]
    fn below_max_attempts_restarts() {
        // ARRANGE
        let now = Time::from_millis(1_000);
        let mut state = make_state();
        state.fail();
        state.restart_count = MAX_ATTEMPTS - 1;
        state.last_restart = Some(now);

        // ACT
        let restart = state.should_restart(now);

        // ASSERT
        assert!(restart);
    }

    #[test]
    fn restart_allowed_after_window_expires() {
        // ARRANGE
        let now = Time::from_millis(100_000);
        let mut state = make_state();
        state.fail();
        state.restart_count = MAX_ATTEMPTS;
        state.last_restart = Some(Time::from_millis(100_000 - WINDOW_MILLIS - 1_000));

        // ACT
        let restart = state.should_restart(now);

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
        assert_eq!(state.status(), Status::Starting);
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
        assert_eq!(state.status(), Status::Ready);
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
        assert_eq!(state.status(), Status::Ready);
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
        assert_eq!(state.status(), Status::Stopping);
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
        assert_eq!(state.status(), Status::Stopping);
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
        assert_eq!(state.status(), Status::Failed);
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
        assert_eq!(state.status(), Status::Failed);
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
        assert_eq!(state.status(), Status::Failed);
    }

    #[test]
    fn begin_restart_attempt_sets_pending_and_counts_attempt() {
        // ARRANGE
        let now = Time::from_millis(5_000);
        let mut state = make_state();
        state.fail();

        // ASSERT (initial state)
        assert_eq!(state.restart_count, 0);

        // ACT
        let applied = state.begin_restart_attempt(now);

        // ASSERT
        assert!(applied);
        assert_eq!(state.status(), Status::Pending);
        assert_eq!(state.restart_count, 1);
        assert_eq!(state.last_restart, Some(now));
    }

    #[test]
    fn begin_restart_attempt_saturates_restart_count() {
        // ARRANGE
        let mut state = make_state();
        state.restart_count = u32::MAX;

        // ACT
        state.begin_restart_attempt(Time::ZERO);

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
        assert_eq!(state.status(), Status::Degraded);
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
        assert_eq!(state.status(), Status::Failed);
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
        assert_eq!(state.status(), Status::Ready);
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
            let mut state = state_with(status);

            // ACT
            let applied = state.mark_healthy();

            // ASSERT
            assert!(!applied, "unexpected healthy transition from {status:?}");
            assert_eq!(state.status(), status);
        }
    }
}
