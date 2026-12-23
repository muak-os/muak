use granola_api::service::Status;

// Explicit transition table: event, allowed source statuses, target status.
const RULES: &[(Event, &[Status], Status)] = &[
    (Event::Started, &[Status::Pending], Status::Starting),
    (
        Event::Ready,
        &[
            Status::Pending,
            Status::Starting,
            Status::Ready,
            Status::Degraded,
        ],
        Status::Ready,
    ),
    (
        Event::Degraded,
        &[
            Status::Pending,
            Status::Starting,
            Status::Ready,
            Status::Degraded,
            Status::Stopping,
        ],
        Status::Degraded,
    ),
    (Event::Healthy, &[Status::Degraded], Status::Ready),
    (
        Event::Stopping,
        &[
            Status::Pending,
            Status::Starting,
            Status::Ready,
            Status::Degraded,
            Status::Stopping,
        ],
        Status::Stopping,
    ),
    (
        Event::Failed,
        &[
            Status::Pending,
            Status::Starting,
            Status::Ready,
            Status::Degraded,
            Status::Stopping,
            Status::Failed,
        ],
        Status::Failed,
    ),
    (
        Event::RestartAttempt,
        &[
            Status::Pending,
            Status::Starting,
            Status::Ready,
            Status::Degraded,
            Status::Stopping,
            Status::Failed,
        ],
        Status::Pending,
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Started,
    Ready,
    Degraded,
    Healthy,
    Stopping,
    Failed,
    RestartAttempt,
}

// Returns the target status when the event is allowed from the current status.
pub(super) fn target(current: &Status, event: Event) -> Option<Status> {
    let rule = RULES.iter().find(|rule| rule.0 == event)?;
    if !rule.1.contains(current) {
        return None;
    }
    Some(rule.2.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_covers_every_event() {
        // ARRANGE
        let events = [
            Event::Started,
            Event::Ready,
            Event::Degraded,
            Event::Healthy,
            Event::Stopping,
            Event::Failed,
            Event::RestartAttempt,
        ];

        // ACT
        let covered = events
            .iter()
            .all(|event| RULES.iter().any(|rule| rule.0 == *event));

        // ASSERT
        assert!(covered, "every event must have a transition table row");
    }

    #[test]
    fn target_allows_only_table_cells() {
        // ARRANGE
        let cases: &[(Event, Status, Option<Status>)] = &[
            (Event::Started, Status::Pending, Some(Status::Starting)),
            (Event::Started, Status::Starting, None),
            (Event::Started, Status::Ready, None),
            (Event::Started, Status::Degraded, None),
            (Event::Started, Status::Stopping, None),
            (Event::Started, Status::Failed, None),
            (Event::Ready, Status::Pending, Some(Status::Ready)),
            (Event::Ready, Status::Starting, Some(Status::Ready)),
            (Event::Ready, Status::Ready, Some(Status::Ready)),
            (Event::Ready, Status::Degraded, Some(Status::Ready)),
            (Event::Ready, Status::Stopping, None),
            (Event::Ready, Status::Failed, None),
            (Event::Degraded, Status::Pending, Some(Status::Degraded)),
            (Event::Degraded, Status::Starting, Some(Status::Degraded)),
            (Event::Degraded, Status::Ready, Some(Status::Degraded)),
            (Event::Degraded, Status::Degraded, Some(Status::Degraded)),
            (Event::Degraded, Status::Stopping, Some(Status::Degraded)),
            (Event::Degraded, Status::Failed, None),
            (Event::Healthy, Status::Pending, None),
            (Event::Healthy, Status::Starting, None),
            (Event::Healthy, Status::Ready, None),
            (Event::Healthy, Status::Degraded, Some(Status::Ready)),
            (Event::Healthy, Status::Stopping, None),
            (Event::Healthy, Status::Failed, None),
            (Event::Stopping, Status::Pending, Some(Status::Stopping)),
            (Event::Stopping, Status::Starting, Some(Status::Stopping)),
            (Event::Stopping, Status::Ready, Some(Status::Stopping)),
            (Event::Stopping, Status::Degraded, Some(Status::Stopping)),
            (Event::Stopping, Status::Stopping, Some(Status::Stopping)),
            (Event::Stopping, Status::Failed, None),
            (Event::Failed, Status::Pending, Some(Status::Failed)),
            (Event::Failed, Status::Starting, Some(Status::Failed)),
            (Event::Failed, Status::Ready, Some(Status::Failed)),
            (Event::Failed, Status::Degraded, Some(Status::Failed)),
            (Event::Failed, Status::Stopping, Some(Status::Failed)),
            (Event::Failed, Status::Failed, Some(Status::Failed)),
            (
                Event::RestartAttempt,
                Status::Pending,
                Some(Status::Pending),
            ),
            (
                Event::RestartAttempt,
                Status::Starting,
                Some(Status::Pending),
            ),
            (Event::RestartAttempt, Status::Ready, Some(Status::Pending)),
            (
                Event::RestartAttempt,
                Status::Degraded,
                Some(Status::Pending),
            ),
            (
                Event::RestartAttempt,
                Status::Stopping,
                Some(Status::Pending),
            ),
            (Event::RestartAttempt, Status::Failed, Some(Status::Pending)),
        ];

        for &(event, ref status, ref expected) in cases {
            // ACT
            let result = target(status, event);

            // ASSERT
            assert_eq!(
                result.as_ref(),
                expected.as_ref(),
                "unexpected transition for {event:?} from {status:?}"
            );
        }
    }

    #[test]
    fn table_rules_have_allowed_sources() {
        // ARRANGE
        let rules = RULES;

        // ACT
        let all_allowed = rules.iter().all(|rule| !rule.1.is_empty());

        // ASSERT
        assert!(
            all_allowed,
            "every transition must allow at least one source"
        );
    }
}
