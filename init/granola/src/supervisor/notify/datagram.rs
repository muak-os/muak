use granola_api::Health;

use super::ServiceNotification;

/// Parses one notification datagram into a borrowed notification, if it is recognized.
pub(super) fn parse(text: &str) -> Option<ServiceNotification<'_>> {
    let mut service_name: Option<&str> = None;
    let mut ready_pid: Option<u32> = None;
    let mut status_msg: Option<&str> = None;
    let mut health: Option<Health> = None;
    let mut stopping_reason: Option<&str> = None;
    let mut is_watchdog = false;

    for line in text.lines() {
        if let Some(name) = line.strip_prefix("SERVICE_NAME=") {
            service_name = Some(name);
        } else if let Some(pid_text) = line.strip_prefix("READY=") {
            ready_pid = pid_text.parse().ok();
        } else if let Some(status_text) = line.strip_prefix("STATUS=") {
            status_msg = Some(status_text);
        } else if let Some(health_text) = line.strip_prefix("HEALTH=") {
            health = health_text.parse().ok();
        } else if let Some(reason) = line.strip_prefix("STOPPING=") {
            stopping_reason = Some(reason);
        } else if line == "WATCHDOG=1" {
            is_watchdog = true;
        } else {
            // Unknown fields are ignored for forward compatibility.
        }
    }

    let name = service_name?;

    if ready_pid.is_some() {
        kmsg::info!("Service {} ready", name);
        return Some(ServiceNotification::Ready { service_name: name });
    }

    if let Some(msg) = status_msg {
        let health = health.unwrap_or(Health::Healthy);
        return Some(ServiceNotification::StatusUpdate {
            service_name: name,
            status_text: msg,
            health,
        });
    }

    if let Some(reason) = stopping_reason {
        kmsg::info!("Service {} stopping: {}", name, reason);
        return Some(ServiceNotification::Stopping { service_name: name });
    }

    if is_watchdog {
        return None;
    }

    None
}
