use super::reaper::{ChildExit, Reap};
use super::service::{MAX_ATTEMPTS, ServiceState};
use super::spawner::Spawn;
use super::{Supervisor, cgroup, restart, status};

// Processes a batch of child exits and publishes the resulting state.
pub(super) async fn process_exits<S: Spawn, R: Reap>(
    sup: &mut Supervisor<S, R>,
    exits: Vec<(String, ChildExit)>,
) {
    for (name, exit) in exits {
        handle_service_exit(sup, &name, exit.pid, exit.exit_code, exit.signal).await;
    }
    status::publish(&sup.services, &sup.status);
}

// Records a service exit, releases its cgroup and schedules a restart or failure as needed.
pub(super) async fn handle_service_exit<S: Spawn, R: Reap>(
    sup: &mut Supervisor<S, R>,
    name: &str,
    pid: i32,
    exit_code: Option<i32>,
    signal: Option<i32>,
) {
    match (exit_code, signal) {
        (Some(code), _) => {
            kmsg::warn!("Service {} (PID {}) exited with code {}", name, pid, code);
        }
        (_, Some(sig)) => {
            kmsg::warn!("Service {} (PID {}) killed by signal {}", name, pid, sig);
        }
        _ => kmsg::warn!("Service {} (PID {}) exited", name, pid),
    }

    cgroup::release(name).await;

    let Some(state) = sup.services.get_mut(name) else {
        return;
    };

    state.pid = None;
    state.last_status = None;

    if restart::is_clean(exit_code, signal) {
        state.mark_stopping();
        kmsg::info!("Service {} exited cleanly, will not restart", name);
    } else if state.should_restart() {
        state.begin_restart_attempt();
        log_retry(state);
        sup.restart_queue.schedule(name);
    } else {
        state.fail();
    }
}

// Spawns a service and records a retry or permanent failure when spawning fails.
pub(super) fn spawn_or_log<S: Spawn, R: Reap>(sup: &mut Supervisor<S, R>, name: &str) {
    let Err(error) = sup.spawn_service(name) else {
        return;
    };
    let message = error.to_string();
    let retry = if let Some(state) = sup.services.get_mut(name) {
        record_spawn_failure(state, &message)
    } else {
        kmsg::error!("Failed to spawn unknown service {name}: {message}");
        false
    };
    if retry {
        sup.restart_queue.schedule(name);
    } else {
        sup.restart_queue.cancel(name);
    }
    status::publish(&sup.services, &sup.status);
}

// Counts a failed spawn attempt and reports whether a retry should be queued.
fn record_spawn_failure(state: &mut ServiceState, error: &str) -> bool {
    state.begin_restart_attempt();
    kmsg::error!(
        "Failed to spawn service {} (attempt {}/{}): {error}",
        state.service.name,
        state.restart_count,
        MAX_ATTEMPTS
    );

    if state.restart_count >= MAX_ATTEMPTS {
        state.fail();
        kmsg::error!(
            "Service {} stays failed, last spawn error: {error}",
            state.service.name
        );
        return false;
    }

    log_retry(state);
    true
}

// Logs the scheduled retry and the delay applied before it runs.
fn log_retry(state: &ServiceState) {
    kmsg::info!(
        "Will restart {} (attempt {}/{}) after {:?}",
        state.service.name,
        state.restart_count,
        MAX_ATTEMPTS,
        restart::DELAY
    );
}
