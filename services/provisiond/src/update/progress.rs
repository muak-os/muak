//! Forwards wizard build progress to the update preparation stream.

use api::provision::update::{NodeState, PrepareEvent};
use tokio::sync::mpsc;
use wizard::progress::{Event, NodeState as WizardNodeState, Reporter};

/// Reporter that turns wizard events into structured update preparation events.
pub(crate) struct Forwarder {
    sender: mpsc::Sender<PrepareEvent>,
}

impl Forwarder {
    /// Creates a reporter writing to `sender`.
    pub(crate) const fn new(sender: mpsc::Sender<PrepareEvent>) -> Self {
        Self { sender }
    }
}

impl Reporter for Forwarder {
    fn report(&self, event: Event<'_>) {
        let _sent = self.sender.try_send(convert(event));
    }
}

fn convert(event: Event<'_>) -> PrepareEvent {
    match event {
        Event::Started { label } => PrepareEvent::StageStarted {
            label: label.to_owned(),
        },
        Event::Completed { label } => PrepareEvent::StageCompleted {
            label: label.to_owned(),
        },
        Event::Sized { artifacts, bytes } => PrepareEvent::Sized {
            artifacts: u32::try_from(artifacts).unwrap_or(u32::MAX),
            bytes,
        },
        Event::ArtifactBytes { artifact, current } => PrepareEvent::ArtifactBytes {
            artifact_index: u32::try_from(artifact.to_index()).unwrap_or(u32::MAX),
            current,
        },
        Event::Node { node, state } => PrepareEvent::Node {
            node: node.to_owned(),
            state: node_state(state),
        },
        Event::Note {
            node,
            message,
            detail,
        } => PrepareEvent::Note {
            node: node.map(str::to_owned),
            message: message.to_owned(),
            detail,
        },
    }
}

const fn node_state(state: WizardNodeState) -> NodeState {
    match state {
        WizardNodeState::Started => NodeState::Started,
        WizardNodeState::Completed => NodeState::Completed,
        WizardNodeState::Failed => NodeState::Failed,
    }
}

#[cfg(test)]
mod tests {
    use api::provision::update::{NodeState, PrepareEvent};
    use tokio::sync::mpsc;
    use wizard::artifact::Artifact;
    use wizard::progress::{Event, NodeState as WizardNodeState, Reporter as _};

    use super::Forwarder;

    fn channel() -> (mpsc::Sender<PrepareEvent>, mpsc::Receiver<PrepareEvent>) {
        mpsc::channel(4)
    }

    fn next_event(receiver: &mut mpsc::Receiver<PrepareEvent>) -> Option<PrepareEvent> {
        receiver.try_recv().ok()
    }

    #[test]
    fn wizard_events_map_to_prepare_events() {
        // ARRANGE
        let (sender, mut receiver) = channel();
        let forwarder = Forwarder::new(sender);
        let cases = [
            (
                Event::Started {
                    label: "Resolving sources",
                },
                PrepareEvent::StageStarted {
                    label: "Resolving sources".to_owned(),
                },
            ),
            (
                Event::Completed {
                    label: "Preparing artifacts",
                },
                PrepareEvent::StageCompleted {
                    label: "Preparing artifacts".to_owned(),
                },
            ),
            (
                Event::Sized {
                    artifacts: 3,
                    bytes: Some(2048),
                },
                PrepareEvent::Sized {
                    artifacts: 3,
                    bytes: Some(2048),
                },
            ),
            (
                Event::Sized {
                    artifacts: 2,
                    bytes: None,
                },
                PrepareEvent::Sized {
                    artifacts: 2,
                    bytes: None,
                },
            ),
            (
                Event::Node {
                    node: "kernel",
                    state: WizardNodeState::Failed,
                },
                PrepareEvent::Node {
                    node: "kernel".to_owned(),
                    state: NodeState::Failed,
                },
            ),
            (
                Event::Note {
                    node: Some("kernel"),
                    message: "sha256:abc 2048 bytes",
                    detail: true,
                },
                PrepareEvent::Note {
                    node: Some("kernel".to_owned()),
                    message: "sha256:abc 2048 bytes".to_owned(),
                    detail: true,
                },
            ),
        ];

        // ACT
        forwarder.report(Event::Started {
            label: "Resolving sources",
        });
        let started = next_event(&mut receiver);
        forwarder.report(Event::Completed {
            label: "Preparing artifacts",
        });
        let completed = next_event(&mut receiver);
        forwarder.report(Event::Sized {
            artifacts: 3,
            bytes: Some(2048),
        });
        let sized = next_event(&mut receiver);
        forwarder.report(Event::Sized {
            artifacts: 2,
            bytes: None,
        });
        let unsized_event = next_event(&mut receiver);
        forwarder.report(Event::Node {
            node: "kernel",
            state: WizardNodeState::Failed,
        });
        let node = next_event(&mut receiver);
        forwarder.report(Event::Note {
            node: Some("kernel"),
            message: "sha256:abc 2048 bytes",
            detail: true,
        });
        let note_event = next_event(&mut receiver);

        // ASSERT
        let actual: Vec<Option<PrepareEvent>> =
            vec![started, completed, sized, unsized_event, node, note_event];
        let expected: Vec<Option<PrepareEvent>> =
            cases.into_iter().map(|(_, event)| Some(event)).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn node_states_and_artifact_bytes_use_wire_values() {
        // ARRANGE
        let (sender, mut receiver) = channel();
        let forwarder = Forwarder::new(sender);
        let all_states = [
            (WizardNodeState::Started, NodeState::Started),
            (WizardNodeState::Completed, NodeState::Completed),
            (WizardNodeState::Failed, NodeState::Failed),
        ];

        // ACT
        for (wizard, _) in all_states {
            forwarder.report(Event::Node {
                node: "kernel",
                state: wizard,
            });
        }
        forwarder.report(Event::ArtifactBytes {
            artifact: Artifact::Iso,
            current: 1024,
        });
        let nodes: Vec<PrepareEvent> = (0_u8..3)
            .filter_map(|_| next_event(&mut receiver))
            .collect();
        let bytes = next_event(&mut receiver);

        // ASSERT
        for ((_, expected_state), actual) in all_states.into_iter().zip(&nodes) {
            assert_eq!(
                actual,
                &PrepareEvent::Node {
                    node: "kernel".to_owned(),
                    state: expected_state,
                }
            );
        }
        let index = u32::try_from(Artifact::Iso.to_index()).expect("index fits in u32");
        assert_eq!(
            bytes,
            Some(PrepareEvent::ArtifactBytes {
                artifact_index: index,
                current: 1024,
            })
        );
    }

    #[test]
    fn full_channel_drops_message_instead_of_waiting() {
        // ARRANGE
        let (sender, mut receiver) = mpsc::channel(1);
        let forwarder = Forwarder::new(sender);

        // ACT
        forwarder.report(Event::Node {
            node: "kernel",
            state: WizardNodeState::Started,
        });
        forwarder.report(Event::Node {
            node: "kernel",
            state: WizardNodeState::Completed,
        });

        // ASSERT
        assert_eq!(
            next_event(&mut receiver),
            Some(PrepareEvent::Node {
                node: "kernel".to_owned(),
                state: NodeState::Started,
            })
        );
        assert_eq!(next_event(&mut receiver), None);
    }

    #[test]
    fn dropped_receiver_is_ignored() {
        // ARRANGE
        let (sender, receiver) = channel();
        let forwarder = Forwarder::new(sender);
        drop(receiver);

        // ACT
        forwarder.report(Event::Started {
            label: "Pulling update for release: v2",
        });
        forwarder.report(Event::Sized {
            artifacts: 3,
            bytes: None,
        });

        // ASSERT
        forwarder.report(Event::Node {
            node: "kernel",
            state: WizardNodeState::Started,
        });
    }
}
