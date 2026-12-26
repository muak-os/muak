//! Notify message application and PID attribution.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;

use granola_api::Health;
use granola_api::notify::{Kind, Message};

use crate::observation::Observation;
use crate::service::State;

/// Applies a decoded notification attributed to the kernel-verified sender.
pub fn apply(
    services: &mut BTreeMap<String, State>,
    sender: i32,
    message: Message<'_>,
    observations: &mut VecDeque<Observation>,
) {
    match message.kind {
        Kind::Watchdog => return,
        Kind::Ready { .. } => observations.push_back(Observation::ServiceReady {
            service: String::from(message.service_name),
        }),
        Kind::Stopping { reason } => observations.push_back(Observation::ServiceStopping {
            service: String::from(message.service_name),
            reason: String::from(reason),
        }),
        Kind::StatusUpdate { .. } => {}
    }

    let Some(state) = attributed(services, message.service_name, sender, observations) else {
        return;
    };

    match message.kind {
        Kind::Ready { .. } => {
            state.mark_ready();
        }
        Kind::StatusUpdate {
            status_text,
            health,
        } => apply_status(state, status_text, health, observations),
        Kind::Stopping { .. } => {
            state.mark_stopping();
        }
        Kind::Watchdog => {}
    }
}

fn attributed<'a>(
    services: &'a mut BTreeMap<String, State>,
    service_name: &str,
    sender: i32,
    observations: &mut VecDeque<Observation>,
) -> Option<&'a mut State> {
    let Some(state) = services.get_mut(service_name) else {
        observations.push_back(Observation::UnknownNotificationService {
            service: String::from(service_name),
        });

        return None;
    };

    if state.pid() == Some(sender) {
        return Some(state);
    }

    observations.push_back(Observation::ForeignNotification {
        service: String::from(service_name),
        sender,
        tracked_pid: state.pid(),
    });

    None
}

fn apply_status(
    state: &mut State,
    status_text: &str,
    health: Health,
    observations: &mut VecDeque<Observation>,
) {
    if state
        .last_status()
        .is_some_and(|(last_text, last_health)| last_text == status_text && last_health == health)
    {
        return;
    }

    observations.push_back(Observation::ServiceStatus {
        service: String::from(state.service().name.as_str()),
        text: String::from(status_text),
        health,
    });
    state.set_last_status(String::from(status_text), health);
    if health == Health::Healthy {
        state.mark_healthy();
    } else {
        state.mark_degraded();
    }
}

#[cfg(test)]
mod tests {
    use alloc::collections::{BTreeMap, VecDeque};
    use alloc::string::String;
    use alloc::vec::Vec;

    use granola_api::Health;
    use granola_api::service::Status;

    use super::*;
    use crate::service::Service;

    const TRACKED_PID: i32 = 4242;

    fn state(name: &str, pid: Option<i32>) -> State {
        let mut state = State::new(Service {
            name: String::from(name),
            command: String::new(),
            depends_on: Vec::new(),
        });
        state.pid = pid;

        state
    }

    fn services(names: &[&str], pid: Option<i32>) -> BTreeMap<String, State> {
        names
            .iter()
            .map(|name| (String::from(*name), state(name, pid)))
            .collect()
    }

    const fn pid_u32(pid: i32) -> u32 {
        pid.cast_unsigned()
    }

    #[test]
    fn apply_notification_ready_sets_status_and_resets_count() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        services.get_mut("svc").expect("svc exists").restart_count = 3;
        let mut observations = VecDeque::new();

        // ACT
        apply(
            &mut services,
            TRACKED_PID,
            Message {
                service_name: "svc",
                kind: Kind::Ready {
                    pid: pid_u32(TRACKED_PID),
                },
            },
            &mut observations,
        );

        // ASSERT
        let state = services.get("svc").expect("svc exists");
        assert_eq!(state.status(), Status::Ready);
        assert_eq!(state.restart_count, 0);
        assert_eq!(
            observations.front(),
            Some(&Observation::ServiceReady {
                service: String::from("svc"),
            })
        );
    }

    #[test]
    fn apply_notification_ready_unknown_service_does_not_panic() {
        // ARRANGE
        let mut services = BTreeMap::new();
        let mut observations = VecDeque::new();

        // ACT
        apply(
            &mut services,
            1,
            Message {
                service_name: "ghost",
                kind: Kind::Ready { pid: 1 },
            },
            &mut observations,
        );

        // ASSERT
        assert!(
            !services.contains_key("ghost"),
            "an unknown service must not be created"
        );
        assert!(
            observations.contains(&Observation::UnknownNotificationService {
                service: String::from("ghost"),
            })
        );
    }

    #[test]
    fn stale_ready_notification_is_ignored() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        services.get_mut("svc").expect("svc exists").restart_count = 3;
        let mut observations = VecDeque::new();
        let stale = Message {
            service_name: "svc",
            kind: Kind::Ready {
                pid: pid_u32(TRACKED_PID),
            },
        };

        // ACT
        apply(&mut services, TRACKED_PID + 1_i32, stale, &mut observations);
        let after_stale = services
            .get("svc")
            .map(|state| (state.status(), state.restart_count));
        apply(&mut services, TRACKED_PID, stale, &mut observations);

        // ASSERT
        assert_eq!(after_stale, Some((Status::Pending, 3)));
        let ready_state = services.get("svc").expect("svc exists");
        assert_eq!(ready_state.status(), Status::Ready);
        assert_eq!(ready_state.restart_count, 0);
        assert!(observations.contains(&Observation::ForeignNotification {
            service: String::from("svc"),
            sender: TRACKED_PID + 1_i32,
            tracked_pid: Some(TRACKED_PID),
        }));
    }

    #[test]
    fn apply_notification_status_update_sets_degraded() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();

        // ACT
        apply(
            &mut services,
            TRACKED_PID,
            Message {
                service_name: "svc",
                kind: Kind::StatusUpdate {
                    status_text: "Sync failed",
                    health: Health::Degraded,
                },
            },
            &mut observations,
        );

        // ASSERT
        assert_eq!(
            services.get("svc").expect("svc exists").status(),
            Status::Degraded
        );
        assert_eq!(
            observations.front().map(Observation::level),
            Some(granola_api::log::Level::Warn)
        );
    }

    #[test]
    fn apply_healthy_status_update_preserves_lifecycle_status() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();

        // ACT
        apply(
            &mut services,
            TRACKED_PID,
            Message {
                service_name: "svc",
                kind: Kind::StatusUpdate {
                    status_text: "Synchronized",
                    health: Health::Healthy,
                },
            },
            &mut observations,
        );

        // ASSERT
        let state = services.get("svc").expect("svc exists");
        assert_eq!(state.status(), Status::Pending);
        assert_eq!(
            state.last_status,
            Some((String::from("Synchronized"), Health::Healthy))
        );
    }

    #[test]
    fn apply_identical_status_update_deduplicates_last_status() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();
        let status_update = Message {
            service_name: "svc",
            kind: Kind::StatusUpdate {
                status_text: "Synchronized",
                health: Health::Healthy,
            },
        };

        // ACT
        apply(&mut services, TRACKED_PID, status_update, &mut observations);
        let first = services.get("svc").expect("svc exists").last_status.clone();
        let first_count = observations.len();
        apply(&mut services, TRACKED_PID, status_update, &mut observations);

        // ASSERT
        let state = services.get("svc").expect("svc exists");
        assert_eq!(first, Some((String::from("Synchronized"), Health::Healthy)));
        assert_eq!(state.last_status, first);
        assert_eq!(observations.len(), first_count);
    }

    #[test]
    fn apply_healthy_status_after_degraded_restores_ready() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();
        apply(
            &mut services,
            TRACKED_PID,
            Message {
                service_name: "svc",
                kind: Kind::StatusUpdate {
                    status_text: "Sync failed",
                    health: Health::Degraded,
                },
            },
            &mut observations,
        );

        // ACT
        apply(
            &mut services,
            TRACKED_PID,
            Message {
                service_name: "svc",
                kind: Kind::StatusUpdate {
                    status_text: "Synchronized",
                    health: Health::Healthy,
                },
            },
            &mut observations,
        );

        // ASSERT
        assert_eq!(
            services.get("svc").expect("svc exists").status(),
            Status::Ready
        );
    }

    #[test]
    fn apply_notification_stopping_sets_stopping() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();

        // ACT
        apply(
            &mut services,
            TRACKED_PID,
            Message {
                service_name: "svc",
                kind: Kind::Stopping { reason: "shutdown" },
            },
            &mut observations,
        );

        // ASSERT
        assert_eq!(
            services.get("svc").expect("svc exists").status(),
            Status::Stopping
        );
        assert!(observations.contains(&Observation::ServiceStopping {
            service: String::from("svc"),
            reason: String::from("shutdown"),
        }));
    }

    #[test]
    fn watchdog_notification_is_ignored() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();

        // ACT
        apply(
            &mut services,
            TRACKED_PID,
            Message {
                service_name: "svc",
                kind: Kind::Watchdog,
            },
            &mut observations,
        );

        // ASSERT
        assert_eq!(
            services.get("svc").expect("svc exists").status(),
            Status::Pending
        );
        assert!(observations.is_empty());
    }

    #[test]
    fn attributed_accepts_the_tracked_pid() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();

        // ACT
        let state = attributed(&mut services, "svc", TRACKED_PID, &mut observations);

        // ASSERT
        assert_eq!(state.map(|state| state.service.name.as_str()), Some("svc"));
    }

    #[test]
    fn attributed_rejects_a_foreign_pid() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let mut observations = VecDeque::new();

        // ACT
        let state = attributed(&mut services, "svc", TRACKED_PID + 1, &mut observations);

        // ASSERT
        assert!(state.is_none());
        assert_eq!(observations.len(), 1);
    }

    #[test]
    fn attributed_rejects_an_untracked_service() {
        // ARRANGE
        let mut services = services(&["svc"], None);
        let mut observations = VecDeque::new();

        // ACT
        let state = attributed(&mut services, "svc", TRACKED_PID, &mut observations);

        // ASSERT
        assert!(state.is_none());
        assert_eq!(
            observations.front(),
            Some(&Observation::ForeignNotification {
                service: String::from("svc"),
                sender: TRACKED_PID,
                tracked_pid: None,
            })
        );
    }

    #[test]
    fn attributed_rejects_an_unknown_service() {
        // ARRANGE
        let mut services = BTreeMap::new();
        let mut observations = VecDeque::new();

        // ACT
        let state = attributed(&mut services, "ghost", TRACKED_PID, &mut observations);

        // ASSERT
        assert!(state.is_none());
        assert!(!services.contains_key("ghost"));
        assert_eq!(observations.len(), 1);
    }
}
