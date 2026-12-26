//! Exit and spawn failure recovery policy.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;

use crate::observation::Observation;
use crate::restart;
use crate::service::{self, State};
use crate::time::Time;

/// Exit details for a reaped service process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit<'a> {
    /// Name of the exited service.
    pub service: &'a str,
    /// Process identifier reported by the reaper.
    pub pid: i32,
    /// Exit code when the process exited normally.
    pub exit_code: Option<i32>,
    /// Terminating signal when the process was killed.
    pub signal: Option<i32>,
}

/// Applies the exit policy for a reaped service process.
pub fn handle_exit(
    services: &mut BTreeMap<String, State>,
    restart_queue: &mut restart::Queue,
    now: Time,
    exit: Exit<'_>,
    observations: &mut VecDeque<Observation>,
) {
    observations.push_back(Observation::ServiceExited {
        service: String::from(exit.service),
        pid: exit.pid,
        exit_code: exit.exit_code,
        signal: exit.signal,
    });

    let Some(state) = services.get_mut(exit.service) else {
        return;
    };

    state.clear_process();

    if restart::is_clean(exit.exit_code, exit.signal) {
        state.mark_stopping();
        observations.push_back(Observation::ServiceExitedCleanly {
            service: String::from(exit.service),
        });

        return;
    }

    if state.should_restart(now) {
        state.begin_restart_attempt(now);
        observations.push_back(Observation::RetryScheduled {
            service: String::from(state.service().name.as_str()),
            attempt: state.restart_count(),
            max_attempts: service::MAX_ATTEMPTS,
            delay: restart::DELAY,
        });
        restart_queue.schedule(exit.service, now);

        return;
    }

    if state.fail() {
        observations.push_back(Observation::ServiceFailedPermanently {
            service: String::from(state.service().name.as_str()),
            restarts: state.restart_count(),
        });
    }
}

/// Applies the spawn failure policy for a service.
pub fn handle_spawn_failure(
    services: &mut BTreeMap<String, State>,
    restart_queue: &mut restart::Queue,
    now: Time,
    name: &str,
    error: &str,
    observations: &mut VecDeque<Observation>,
) {
    let Some(state) = services.get_mut(name) else {
        observations.push_back(Observation::SpawnFailedUnknown {
            service: String::from(name),
            error: String::from(error),
        });
        restart_queue.cancel(name);

        return;
    };

    state.begin_restart_attempt(now);
    observations.push_back(Observation::SpawnFailed {
        service: String::from(state.service().name.as_str()),
        attempt: state.restart_count(),
        max_attempts: service::MAX_ATTEMPTS,
        error: String::from(error),
    });

    if state.restart_count() >= service::MAX_ATTEMPTS {
        if state.fail() {
            observations.push_back(Observation::ServiceFailedPermanently {
                service: String::from(state.service().name.as_str()),
                restarts: state.restart_count(),
            });
        }
        observations.push_back(Observation::SpawnStaysFailed {
            service: String::from(state.service().name.as_str()),
            error: String::from(error),
        });
        restart_queue.cancel(name);
    } else {
        observations.push_back(Observation::RetryScheduled {
            service: String::from(state.service().name.as_str()),
            attempt: state.restart_count(),
            max_attempts: service::MAX_ATTEMPTS,
            delay: restart::DELAY,
        });
        restart_queue.schedule(name, now);
    }
}
