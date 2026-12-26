//! Live status snapshot publishing over a watch channel.

use granola_api::service::State as ApiState;
use granola_api_io::{Snapshot, State as OwnedState};
use tokio::sync::watch;

/// Creates the watch channel that carries the live snapshot.
pub(crate) fn channel() -> (watch::Sender<Snapshot>, watch::Receiver<Snapshot>) {
    watch::channel(Snapshot::new())
}

/// Publishes a name-sorted snapshot, but only when it differs from the stored one.
pub(crate) fn publish<'a>(
    rows: impl IntoIterator<Item = ApiState<'a>>,
    tx: &watch::Sender<Snapshot>,
) {
    let mut snapshot: Snapshot = rows.into_iter().map(OwnedState::from_api).collect();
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
    use granola_api_io::State;

    use super::*;

    fn make_rows() -> Vec<ApiState<'static>> {
        vec![
            ApiState {
                name: "beta",
                status: Status::Ready,
                restarts: 2,
                pid: Some(42_i32),
                health: Some(Health::Healthy),
                last_message: Some("ready to serve"),
            },
            ApiState {
                name: "alpha",
                status: Status::Failed,
                restarts: 0,
                pid: None,
                health: None,
                last_message: None,
            },
        ]
    }

    #[test]
    fn publish_sorts_by_name_and_reports_state() {
        // ARRANGE
        let rows = make_rows();
        let (tx, rx) = channel();

        // ACT
        publish(rows, &tx);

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
        let (tx, mut rx) = channel();
        publish(make_rows(), &tx);
        rx.borrow_and_update();

        // ACT
        publish(make_rows(), &tx);

        // ASSERT
        assert!(!rx.has_changed().expect("sender alive"));
    }

    #[test]
    fn publish_detects_a_changed_health_and_message() {
        // ARRANGE
        let (tx, mut rx) = channel();
        publish(make_rows(), &tx);
        rx.borrow_and_update();
        let changed = vec![
            ApiState {
                name: "alpha",
                status: Status::Failed,
                restarts: 0,
                pid: None,
                health: None,
                last_message: None,
            },
            ApiState {
                name: "beta",
                status: Status::Ready,
                restarts: 2,
                pid: Some(42_i32),
                health: Some(Health::Degraded),
                last_message: Some("syncing"),
            },
        ];

        // ACT
        publish(changed, &tx);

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

    #[test]
    fn publish_preserves_present_empty_last_message() {
        // ARRANGE
        let rows = vec![
            ApiState {
                name: "beta",
                status: Status::Ready,
                restarts: 0,
                pid: None,
                health: Some(Health::Healthy),
                last_message: Some(""),
            },
            ApiState {
                name: "alpha",
                status: Status::Ready,
                restarts: 0,
                pid: None,
                health: Some(Health::Healthy),
                last_message: None,
            },
        ];
        let (tx, rx) = channel();

        // ACT
        publish(rows, &tx);

        // ASSERT
        let snapshot = rx.borrow();
        assert_eq!(snapshot[0].last_message, None);
        assert_eq!(snapshot[1].last_message, Some(String::new()));
    }
}
