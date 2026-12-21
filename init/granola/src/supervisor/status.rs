use std::collections::HashMap;

use granola_api::service::{Snapshot, State};
use tokio::sync::watch;

use super::service::ServiceState;

/// Creates the watch channel that carries the live snapshot.
pub(crate) fn channel() -> (watch::Sender<Snapshot>, watch::Receiver<Snapshot>) {
    watch::channel(Snapshot::new())
}

/// Publishes a name-sorted snapshot, but only when it differs from the stored one.
pub(crate) fn publish(services: &HashMap<String, ServiceState>, tx: &watch::Sender<Snapshot>) {
    let mut snapshot: Snapshot = services
        .iter()
        .map(|(name, service)| State {
            name: name.clone(),
            status: service.status.clone(),
            restarts: service.restart_count,
            pid: service.pid,
            health: service.last_status.as_ref().map(|status| status.1),
            last_message: service.last_status.as_ref().map(|status| status.0.clone()),
        })
        .collect();
    snapshot.sort_by(|left, right| left.name.cmp(&right.name));

    let unchanged = *tx.borrow() == snapshot;
    if unchanged {
        return;
    }

    tx.send_replace(snapshot);
}

#[cfg(test)]
mod tests {
    use granola_api::Health;
    use granola_api::service::Status;

    use super::super::service::Service;
    use super::*;

    fn make_service(name: &str) -> Service {
        Service {
            name: name.to_owned(),
            command: String::new(),
            depends_on: Vec::new(),
            sandbox: None,
        }
    }

    fn make_services() -> HashMap<String, ServiceState> {
        let mut beta = ServiceState::new(make_service("beta"));
        beta.status = Status::Ready;
        beta.restart_count = 2;
        beta.pid = Some(42_i32);
        beta.last_status = Some(("ready to serve".to_owned(), Health::Healthy));

        let mut alpha = ServiceState::new(make_service("alpha"));
        alpha.status = Status::Failed;

        let mut services = HashMap::new();
        services.insert("beta".to_owned(), beta);
        services.insert("alpha".to_owned(), alpha);
        services
    }

    #[test]
    fn publish_sorts_by_name_and_reports_state() {
        // ARRANGE
        let services = make_services();
        let (tx, rx) = channel();

        // ACT
        publish(&services, &tx);

        // ASSERT
        assert_eq!(
            *rx.borrow(),
            vec![
                State {
                    name: "alpha".to_owned(),
                    status: Status::Failed,
                    restarts: 0,
                    pid: None,
                    health: None,
                    last_message: None,
                },
                State {
                    name: "beta".to_owned(),
                    status: Status::Ready,
                    restarts: 2,
                    pid: Some(42_i32),
                    health: Some(Health::Healthy),
                    last_message: Some("ready to serve".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn publish_skips_unchanged_snapshot() {
        // ARRANGE
        let services = make_services();
        let (tx, mut rx) = channel();
        publish(&services, &tx);
        rx.borrow_and_update();

        // ACT
        publish(&services, &tx);

        // ASSERT
        assert!(!rx.has_changed().expect("sender alive"));
    }

    #[test]
    fn publish_detects_a_changed_health_and_message() {
        // ARRANGE
        let mut services = make_services();
        let (tx, mut rx) = channel();
        publish(&services, &tx);
        rx.borrow_and_update();
        services.get_mut("beta").expect("beta exists").last_status =
            Some(("syncing".to_owned(), Health::Degraded));

        // ACT
        publish(&services, &tx);

        // ASSERT
        assert!(rx.has_changed().expect("sender alive"));
        assert_eq!(
            rx.borrow_and_update()[1],
            State {
                name: "beta".to_owned(),
                status: Status::Ready,
                restarts: 2,
                pid: Some(42_i32),
                health: Some(Health::Degraded),
                last_message: Some("syncing".to_owned()),
            }
        );
    }
}
