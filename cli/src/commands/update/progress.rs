//! Renders prepare-update events on the live step display.

use api::provision::update::{NodeState, PrepareEvent};
use tui::live::steps::Steps;
use tui::live::tracker::Tracked;

/// Live step adapter for structured prepare-update progress events.
pub(super) struct Progress {
    tracked: Tracked,
}

impl Progress {
    /// Creates an adapter over `steps` that shows details only when `verbose`.
    pub(super) fn new(steps: &Steps, verbose: bool) -> Self {
        Self {
            tracked: Tracked::new(steps.handle(), verbose),
        }
    }

    /// Renders one structured progress event.
    pub(super) fn report(&self, event: PrepareEvent) {
        match event {
            PrepareEvent::StageStarted { label } => self.tracked.start(label),
            PrepareEvent::StageCompleted { label } => self.tracked.complete(label),
            PrepareEvent::Sized { artifacts, bytes } => self
                .tracked
                .sized_artifacts(usize::try_from(artifacts).unwrap_or(usize::MAX), bytes),
            PrepareEvent::Node { node, state } => {
                self.tracked
                    .note_state(&node, node_title(state), state == NodeState::Failed);
            }
            PrepareEvent::Note {
                node,
                message,
                detail,
            } => {
                self.tracked.note_detail(node.as_deref(), &message, detail);
            }
            PrepareEvent::ArtifactBytes {
                artifact_index: index,
                current,
            } => {
                self.tracked
                    .bytes(Some(artifact_index(index)), current, current);
            }
            PrepareEvent::Message { .. }
            | PrepareEvent::AlreadyCurrent { .. }
            | PrepareEvent::Prepared { .. }
            | PrepareEvent::Failed { .. } => {}
        }
    }
}

// Wire indexes are 0-based, display indexes are 1-based.
fn artifact_index(index: u32) -> usize {
    usize::try_from(index).unwrap_or(0).saturating_add(1)
}

const fn node_title(state: NodeState) -> &'static str {
    match state {
        NodeState::Started => "started",
        NodeState::Completed => "done",
        NodeState::Failed => "failed",
        NodeState::Unspecified => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use api::provision::update::{NodeState, PrepareEvent};
    use tui::glyphs::Glyphs;
    use tui::live::steps::Steps;
    use tui::output::{Mode, Output};
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;

    use super::{Progress, artifact_index, node_title};

    fn rendered(verbose: bool, report: impl FnOnce(&Progress)) -> String {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("steps");
        let file = fs::File::create(&path).expect("steps output file");
        let steps = Steps::new(
            Ansi::new(file, Size::new(80, 24)),
            Output {
                mode: Mode::Plain,
                theme: Theme::plain(),
                glyphs: Glyphs::plain(),
                size: Size::default(),
                verbose: false,
            },
        )
        .expect("steps");
        let progress = Progress::new(&steps, verbose);

        report(&progress);
        steps.finish().expect("finish");

        fs::read_to_string(&path).expect("read steps output")
    }

    #[test]
    fn stages_freeze_once_and_failed_nodes_show_without_verbose() {
        // ARRANGE
        let started = PrepareEvent::StageStarted {
            label: "Preparing artifacts".to_owned(),
        };
        let completed = PrepareEvent::StageCompleted {
            label: "Prepared".to_owned(),
        };
        let failed = PrepareEvent::Node {
            node: "kernel".to_owned(),
            state: NodeState::Failed,
        };

        // ACT
        let text = rendered(false, |progress| {
            progress.report(started);
            progress.report(completed);
            progress.report(failed);
        });

        // ASSERT
        assert_eq!(
            text.matches("Preparing artifacts").count(),
            1,
            "a stage must freeze once: {text}"
        );
        assert_eq!(
            text.matches("Prepared").count(),
            1,
            "a completion must freeze once: {text}"
        );
        assert!(text.contains("kernel: failed"), "output: {text}");
    }

    fn detail_note() -> PrepareEvent {
        PrepareEvent::Note {
            node: Some("kernel".to_owned()),
            message: "sha256:abc 2048 bytes".to_owned(),
            detail: true,
        }
    }

    #[test]
    fn detail_notes_are_shown_only_when_verbose() {
        // ARRANGE
        let plain = PrepareEvent::Note {
            node: None,
            message: "resolved sources".to_owned(),
            detail: false,
        };

        // ACT
        let quiet = rendered(false, |progress| {
            progress.report(detail_note());
            progress.report(plain);
        });
        let verbose = rendered(true, |progress| progress.report(detail_note()));

        // ASSERT
        assert!(!quiet.contains("sha256:abc"), "output: {quiet}");
        assert!(quiet.contains("resolved sources"), "output: {quiet}");
        assert!(verbose.contains("kernel: sha256:abc"), "output: {verbose}");
    }

    #[test]
    fn artifact_bytes_and_sized_events_render() {
        // ARRANGE
        let sized = PrepareEvent::Sized {
            artifacts: 2,
            bytes: Some(4096),
        };
        let bytes = PrepareEvent::ArtifactBytes {
            artifact_index: 0,
            current: 1024,
        };

        // ACT
        let text = rendered(true, |progress| {
            progress.report(sized);
            progress.report(bytes);
        });

        // ASSERT
        assert_ne!(text, "");
        assert_eq!(artifact_index(0), 1);
        assert_eq!(artifact_index(4), 5);
    }

    #[test]
    fn node_titles_name_each_state() {
        // ARRANGE
        let states = [
            (NodeState::Started, "started"),
            (NodeState::Completed, "done"),
            (NodeState::Failed, "failed"),
            (NodeState::Unspecified, "unknown"),
        ];

        // ACT & ASSERT
        for (state, title) in states {
            assert_eq!(node_title(state), title);
        }
    }
}
