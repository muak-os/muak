//! No std, sans-io supervisor state machine for granola services.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

mod actions;

pub mod dependency;
pub mod error;
pub mod log;
pub mod notify;
pub mod observation;
pub mod recovery;
pub mod restart;
pub mod runtime;
pub mod service;
pub mod status;
pub mod time;

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;

use actions::Action;
use granola_api::notify as api_notify;
use granola_api::service::State as ApiState;

use crate::error::SupervisorError;
use crate::observation::Observation;
use crate::recovery::Exit;
use crate::runtime::{Input, Step};
use crate::time::Time;

/// Deterministic supervisor managing the lifecycle of supervised services.
#[derive(Debug)]
pub struct Supervisor {
    services: BTreeMap<String, service::State>,
    restart_queue: restart::Queue,
    actions: VecDeque<Action>,
    observations: VecDeque<Observation>,
    spawning: BTreeSet<String>,
    current: Option<Action>,
}

impl Supervisor {
    /// Creates a supervisor from service definitions.
    ///
    /// # Errors
    ///
    /// Returns [`SupervisorError::DuplicateService`] when two definitions share a name.
    pub fn new(definitions: Vec<service::Service>) -> Result<Self, SupervisorError> {
        let mut services = BTreeMap::new();
        for definition in definitions {
            insert_service(&mut services, definition)?;
        }

        Ok(Self {
            services,
            restart_queue: restart::Queue::new(),
            actions: VecDeque::new(),
            observations: VecDeque::new(),
            spawning: BTreeSet::new(),
            current: None,
        })
    }

    /// Performs one supervisor step and returns the next queued effect.
    pub fn step(&mut self, now: Time, input: Input<'_>) -> Step<'_> {
        self.current = None;
        self.apply(now, input);
        self.current = self.pop_action();

        actions::render(&self.services, self.current.as_ref())
    }

    /// Earliest restart deadline at which the supervisor must be stepped again.
    #[must_use = "the caller needs the deadline to schedule the next wake"]
    pub fn next_wake(&self) -> Option<Time> {
        self.restart_queue.next_due()
    }

    /// Returns name-sorted borrowed status rows for all services.
    #[must_use = "the status rows are the supervisor read model"]
    pub fn states(&self) -> impl Iterator<Item = ApiState<'_>> + '_ {
        status::rows(&self.services)
    }

    /// Removes and returns recorded observations in recording order.
    #[must_use = "unconsumed observations accumulate in the queue"]
    pub fn drain_observations(&mut self) -> impl Iterator<Item = Observation> + '_ {
        self.observations.drain(..)
    }

    fn pop_action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    fn queue_spawn(&mut self, name: &str) {
        let owned = String::from(name);
        if !self.spawning.insert(owned.clone()) {
            return;
        }

        self.actions.push_back(Action::Spawn(owned));
    }

    fn queue_publish(&mut self) {
        if self
            .actions
            .iter()
            .any(|action| matches!(action, Action::PublishStatus))
        {
            return;
        }

        self.actions.push_back(Action::PublishStatus);
    }

    fn apply(&mut self, now: Time, input: Input<'_>) {
        match input {
            Input::Start => {
                self.start_ready_services();
                self.queue_publish();
            }
            Input::Poll => {}
            Input::Timer => self.process_timers(now),
            Input::Spawned { name, pid } => self.handle_spawned(name, pid),
            Input::SpawnFailed { name, error } => {
                self.handle_spawn_failed(now, name, error);
            }
            Input::Exited {
                name,
                pid,
                exit_code,
                signal,
            } => self.handle_exited(now, name, pid, exit_code, signal),
            Input::Notification { sender, message } => self.handle_notification(sender, message),
        }
    }

    fn handle_spawned(&mut self, name: &str, pid: i32) {
        self.spawning.remove(name);
        if self
            .services
            .get_mut(name)
            .is_some_and(|state| state.mark_started(pid))
        {
            self.queue_publish();
        }
    }

    fn handle_spawn_failed(&mut self, now: Time, name: &str, error: &str) {
        self.spawning.remove(name);
        recovery::handle_spawn_failure(
            &mut self.services,
            &mut self.restart_queue,
            now,
            name,
            error,
            &mut self.observations,
        );
        self.queue_publish();
    }

    fn handle_exited(
        &mut self,
        now: Time,
        name: &str,
        pid: i32,
        exit_code: Option<i32>,
        signal: Option<i32>,
    ) {
        self.actions
            .push_back(Action::ReleaseCgroup(String::from(name)));
        recovery::handle_exit(
            &mut self.services,
            &mut self.restart_queue,
            now,
            Exit {
                service: name,
                pid,
                exit_code,
                signal,
            },
            &mut self.observations,
        );
        self.queue_publish();
    }

    fn handle_notification(&mut self, sender: i32, message: api_notify::Message<'_>) {
        if matches!(message.kind, api_notify::Kind::Watchdog) {
            return;
        }

        notify::apply(&mut self.services, sender, message, &mut self.observations);
        self.start_ready_services();
        self.queue_publish();
    }

    fn process_timers(&mut self, now: Time) {
        let services = &self.services;
        let due = self
            .restart_queue
            .take_due(now, |name| dependencies_ready(services, name));
        for name in due {
            self.queue_spawn(&name);
        }
    }

    fn start_ready_services(&mut self) {
        let mut startable = dependency::collect_startable(&self.services);
        startable.retain(|name| !self.restart_queue.is_queued(name));
        for name in startable {
            self.queue_spawn(&name);
        }
    }
}

fn insert_service(
    services: &mut BTreeMap<String, service::State>,
    definition: service::Service,
) -> Result<(), SupervisorError> {
    let name = definition.name.clone();
    let state = service::State::new(definition);
    if services.insert(name.clone(), state).is_some() {
        return Err(SupervisorError::DuplicateService(name));
    }

    Ok(())
}

fn dependencies_ready(services: &BTreeMap<String, service::State>, name: &str) -> bool {
    let Some(state) = services.get(name) else {
        return false;
    };

    dependency::are_satisfied(state.service(), services)
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use granola_api::service::Status;
    use granola_api::{Health, notify};

    use super::*;
    use crate::runtime::Effect;

    const NOW: Time = Time::from_millis(1_000);

    #[derive(Debug, PartialEq, Eq)]
    enum Seen {
        Spawn(String, String),
        Release(String),
        Publish,
    }

    type OwnedRow = (
        String,
        Status,
        u32,
        Option<i32>,
        Option<Health>,
        Option<String>,
    );

    fn make_service(name: &str, depends_on: &[&str]) -> service::Service {
        service::Service {
            name: String::from(name),
            command: String::new(),
            depends_on: depends_on.iter().map(|dep| String::from(*dep)).collect(),
        }
    }

    fn make_supervisor(services: Vec<service::Service>) -> Supervisor {
        Supervisor::new(services).expect("supervisor")
    }

    fn state<'a>(supervisor: &'a Supervisor, name: &str) -> Option<&'a service::State> {
        supervisor.services.get(name)
    }

    fn snapshot(effect: Effect<'_>) -> Seen {
        match effect {
            Effect::Spawn { name, command } => {
                Seen::Spawn(String::from(name), String::from(command))
            }
            Effect::ReleaseCgroup { name } => Seen::Release(String::from(name)),
            Effect::PublishStatus => Seen::Publish,
        }
    }

    fn drain_effects(supervisor: &mut Supervisor, now: Time) -> Vec<Seen> {
        let mut seen = Vec::new();
        loop {
            let next = match supervisor.step(now, Input::Poll) {
                Step::Wait => break,
                Step::Effect(effect) => snapshot(effect),
            };
            seen.push(next);
        }

        seen
    }

    fn apply_input(supervisor: &mut Supervisor, now: Time, input: Input<'_>) -> Vec<Seen> {
        let first = match supervisor.step(now, input) {
            Step::Wait => return Vec::new(),
            Step::Effect(effect) => snapshot(effect),
        };
        let mut seen = vec![first];
        seen.extend(drain_effects(supervisor, now));

        seen
    }

    fn take_observations(supervisor: &mut Supervisor) -> Vec<Observation> {
        supervisor.drain_observations().collect()
    }

    fn owned_rows(supervisor: &Supervisor) -> Vec<OwnedRow> {
        supervisor
            .states()
            .map(|row| {
                (
                    String::from(row.name),
                    row.status,
                    row.restarts,
                    row.pid,
                    row.health,
                    row.last_message.map(String::from),
                )
            })
            .collect()
    }

    #[test]
    fn services_with_no_deps_spawn_on_start() {
        // ARRANGE
        let mut supervisor =
            make_supervisor(vec![make_service("alpha", &[]), make_service("beta", &[])]);

        // ACT
        let effects = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "alpha",
                pid: 1_000_i32,
            },
        );
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "beta",
                pid: 1_001_i32,
            },
        );

        // ASSERT
        assert_eq!(
            effects,
            vec![
                Seen::Spawn(String::from("alpha"), String::new()),
                Seen::Spawn(String::from("beta"), String::new()),
                Seen::Publish,
            ]
        );
        assert_eq!(
            state(&supervisor, "alpha").map(service::State::status),
            Some(Status::Starting)
        );
        assert_eq!(
            state(&supervisor, "beta").map(service::State::status),
            Some(Status::Starting)
        );
        assert_eq!(
            state(&supervisor, "alpha").map(service::State::pid),
            Some(Some(1_000_i32))
        );
        assert_eq!(
            state(&supervisor, "beta").map(service::State::pid),
            Some(Some(1_001_i32))
        );
    }

    #[test]
    fn service_with_unmet_dep_stays_pending() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![
            make_service("dep", &[]),
            make_service("child", &["dep"]),
        ]);

        // ACT
        let effects = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "dep",
                pid: 1_000_i32,
            },
        );

        // ASSERT
        assert_eq!(
            effects,
            vec![
                Seen::Spawn(String::from("dep"), String::new()),
                Seen::Publish,
            ]
        );
        assert_eq!(
            state(&supervisor, "dep").map(service::State::status),
            Some(Status::Starting)
        );
        assert_eq!(
            state(&supervisor, "child").map(service::State::status),
            Some(Status::Pending)
        );
        assert_eq!(
            state(&supervisor, "dep").map(service::State::pid),
            Some(Some(1_000_i32))
        );
        assert_eq!(
            state(&supervisor, "child").map(service::State::pid),
            Some(None)
        );
    }

    #[test]
    fn failed_service_is_scheduled_for_restart() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "svc",
                pid: 1_000_i32,
            },
        );

        // ACT
        let effects = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_000_i32,
                exit_code: Some(1_i32),
                signal: None,
            },
        );

        // ASSERT
        assert_eq!(
            effects,
            vec![Seen::Release(String::from("svc")), Seen::Publish]
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Pending)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(1_u32)
        );
        assert_eq!(supervisor.next_wake(), NOW.checked_add(restart::DELAY));
    }

    #[test]
    fn clean_exit_does_not_restart() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "svc",
                pid: 1_000_i32,
            },
        );

        // ACT
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_000_i32,
                exit_code: Some(0_i32),
                signal: None,
            },
        );

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Stopping)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(0_u32)
        );
        assert!(!supervisor.restart_queue.is_queued("svc"));
        assert!(
            take_observations(&mut supervisor).contains(&Observation::ServiceExitedCleanly {
                service: String::from("svc"),
            })
        );
    }

    #[test]
    fn service_marked_failed_after_max_restarts() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "svc",
                pid: 42_i32,
            },
        );

        // ACT
        for _ in 0_u32..service::MAX_ATTEMPTS {
            let _: Vec<Seen> = apply_input(
                &mut supervisor,
                NOW,
                Input::Exited {
                    name: "svc",
                    pid: 42_i32,
                    exit_code: Some(1_i32),
                    signal: None,
                },
            );
        }
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 42_i32,
                exit_code: Some(1_i32),
                signal: None,
            },
        );

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Failed)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(service::MAX_ATTEMPTS)
        );
        assert!(take_observations(&mut supervisor).contains(
            &Observation::ServiceFailedPermanently {
                service: String::from("svc"),
                restarts: service::MAX_ATTEMPTS,
            }
        ));
    }

    #[test]
    fn spawn_failure_queues_retry_instead_of_respawning() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let effects = apply_input(&mut supervisor, NOW, Input::Start);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Seen::Spawn(..)))
        );

        // ACT
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::SpawnFailed {
                name: "svc",
                error: "Binary not found: /nonexistent",
            },
        );
        let second = apply_input(&mut supervisor, NOW, Input::Start);

        // ASSERT
        assert!(
            !second
                .iter()
                .any(|effect| matches!(effect, Seen::Spawn(..)))
        );
        assert!(supervisor.restart_queue.is_queued("svc"));
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Pending)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(1_u32)
        );
        let observations = take_observations(&mut supervisor);
        assert!(observations.contains(&Observation::SpawnFailed {
            service: String::from("svc"),
            attempt: 1_u32,
            max_attempts: service::MAX_ATTEMPTS,
            error: String::from("Binary not found: /nonexistent"),
        }));
        assert!(observations.contains(&Observation::RetryScheduled {
            service: String::from("svc"),
            attempt: 1_u32,
            max_attempts: service::MAX_ATTEMPTS,
            delay: restart::DELAY,
        }));
    }

    #[test]
    fn spawn_failure_fails_service_after_max_attempts() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let mut now = NOW;
        let _: Vec<Seen> = apply_input(&mut supervisor, now, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            now,
            Input::SpawnFailed {
                name: "svc",
                error: "missing",
            },
        );

        // ACT
        for _ in 2_u32..=service::MAX_ATTEMPTS {
            now = now.saturating_add(restart::DELAY);
            let effects = apply_input(&mut supervisor, now, Input::Timer);
            assert!(
                effects
                    .iter()
                    .any(|effect| matches!(effect, Seen::Spawn(..)))
            );
            let _: Vec<Seen> = apply_input(
                &mut supervisor,
                now,
                Input::SpawnFailed {
                    name: "svc",
                    error: "missing",
                },
            );
        }

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(service::MAX_ATTEMPTS)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Failed)
        );
        assert!(!supervisor.restart_queue.is_queued("svc"));
        let later = now.saturating_add(restart::DELAY);
        assert_eq!(
            apply_input(&mut supervisor, later, Input::Timer),
            Vec::<Seen>::new()
        );
    }

    #[test]
    fn dep_becoming_ready_triggers_child_spawn() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![
            make_service("dep", &[]),
            make_service("child", &["dep"]),
        ]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "dep",
                pid: 1_000_i32,
            },
        );

        // ACT
        let effects = apply_input(
            &mut supervisor,
            NOW,
            Input::Notification {
                sender: 1_000_i32,
                message: notify::Message {
                    service_name: "dep",
                    kind: notify::Kind::Ready { pid: 1_000_u32 },
                },
            },
        );
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "child",
                pid: 1_001_i32,
            },
        );

        // ASSERT
        assert_eq!(
            effects,
            vec![
                Seen::Spawn(String::from("child"), String::new()),
                Seen::Publish,
            ]
        );
        assert_eq!(
            state(&supervisor, "dep").map(service::State::status),
            Some(Status::Ready)
        );
        assert_eq!(
            state(&supervisor, "child").map(service::State::status),
            Some(Status::Starting)
        );
        assert!(
            take_observations(&mut supervisor).contains(&Observation::ServiceReady {
                service: String::from("dep"),
            })
        );
    }

    #[test]
    fn stopping_service_exit_does_not_prevent_restart() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        supervisor
            .services
            .get_mut("svc")
            .expect("svc exists")
            .mark_stopping();

        // ACT
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_000_i32,
                exit_code: Some(1_i32),
                signal: None,
            },
        );

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Pending)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(1_u32)
        );
        assert!(supervisor.restart_queue.is_queued("svc"));
    }

    #[test]
    fn sigterm_exit_does_not_restart() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);

        // ACT
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_234_i32,
                exit_code: None,
                signal: Some(15_i32),
            },
        );

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Stopping)
        );
        assert!(!supervisor.restart_queue.is_queued("svc"));
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(0_u32)
        );
    }

    #[test]
    fn signal_only_exit_schedules_restart() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);

        // ACT
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_234_i32,
                exit_code: None,
                signal: Some(9_i32),
            },
        );

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Pending)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(1_u32)
        );
    }

    #[test]
    fn no_exit_code_no_signal_schedules_restart() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);

        // ACT
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_234_i32,
                exit_code: None,
                signal: None,
            },
        );

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Pending)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(1_u32)
        );
    }

    #[test]
    fn exit_for_unknown_service_does_not_panic() {
        // ARRANGE
        let mut supervisor = make_supervisor(Vec::new());

        // ACT
        let effects = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "ghost",
                pid: 9_999_i32,
                exit_code: Some(1_i32),
                signal: None,
            },
        );

        // ASSERT
        assert!(
            state(&supervisor, "ghost").is_none(),
            "an unknown service must not be created"
        );
        assert!(
            !supervisor.restart_queue.is_queued("ghost"),
            "an unknown service must not be queued for restart"
        );
        assert_eq!(
            effects,
            vec![Seen::Release(String::from("ghost")), Seen::Publish]
        );
    }

    #[test]
    fn exit_of_a_service_whose_spawn_failed_is_harmless() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::SpawnFailed {
                name: "svc",
                error: "missing",
            },
        );

        // ACT
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_234_i32,
                exit_code: Some(1_i32),
                signal: None,
            },
        );

        // ASSERT
        assert_eq!(
            state(&supervisor, "svc").map(service::State::pid),
            Some(None)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Pending)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::restart_count),
            Some(2_u32)
        );
        assert!(supervisor.restart_queue.is_queued("svc"));
    }

    #[test]
    fn process_pending_restarts_respawns_due_service() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "svc",
                pid: 1_000_i32,
            },
        );
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_000_i32,
                exit_code: Some(1_i32),
                signal: None,
            },
        );
        assert_eq!(
            apply_input(&mut supervisor, NOW, Input::Timer),
            Vec::<Seen>::new()
        );

        // ACT
        let due_now = NOW.saturating_add(restart::DELAY);
        let effects = apply_input(&mut supervisor, due_now, Input::Timer);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            due_now,
            Input::Spawned {
                name: "svc",
                pid: 1_001_i32,
            },
        );

        // ASSERT
        assert_eq!(
            effects,
            vec![Seen::Spawn(String::from("svc"), String::new())]
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::status),
            Some(Status::Starting)
        );
        assert_eq!(
            state(&supervisor, "svc").map(service::State::pid),
            Some(Some(1_001_i32))
        );
    }

    #[test]
    fn poll_after_start_produces_no_effect() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);

        // ACT
        let effects = apply_input(&mut supervisor, NOW, Input::Poll);

        // ASSERT
        assert_eq!(effects, Vec::<Seen>::new());
        assert!(matches!(supervisor.step(NOW, Input::Poll), Step::Wait));
    }

    #[test]
    fn snapshot_reports_start_and_restart_count() {
        // ARRANGE
        let mut supervisor = make_supervisor(vec![make_service("svc", &[])]);
        let _: Vec<Seen> = apply_input(&mut supervisor, NOW, Input::Start);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Spawned {
                name: "svc",
                pid: 1_000_i32,
            },
        );

        // ACT
        let after_start = owned_rows(&supervisor);
        let _: Vec<Seen> = apply_input(
            &mut supervisor,
            NOW,
            Input::Exited {
                name: "svc",
                pid: 1_000_i32,
                exit_code: Some(1_i32),
                signal: None,
            },
        );
        let after_exit = owned_rows(&supervisor);

        // ASSERT
        assert_eq!(
            after_start,
            vec![(
                String::from("svc"),
                Status::Starting,
                0_u32,
                Some(1_000_i32),
                None,
                None
            )]
        );
        assert_eq!(
            after_exit,
            vec![(
                String::from("svc"),
                Status::Pending,
                1_u32,
                None,
                None,
                None
            )]
        );
    }

    #[test]
    fn duplicate_service_name_is_rejected() {
        // ARRANGE
        let services = vec![make_service("svc", &[]), make_service("svc", &[])];

        // ACT
        let result = Supervisor::new(services);

        // ASSERT
        assert_eq!(
            result.err(),
            Some(SupervisorError::DuplicateService(String::from("svc")))
        );
    }
}
