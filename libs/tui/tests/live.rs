#![cfg(feature = "live")]

//! Integration tests for live widgets.

pub mod common;

use tui::glyphs::Glyphs;
use tui::output::{Mode, Output};
use tui::size::Size;
use tui::style::Theme;

use crate::common::recording::{Recorder, collect};

fn make_output(tty: bool) -> Output {
    if tty {
        Output {
            mode: Mode::Rich,
            theme: Theme::plain(),
            glyphs: Glyphs::rich(),
            size: Size::default(),
            verbose: false,
        }
    } else {
        Output {
            mode: Mode::Plain,
            theme: Theme::plain(),
            glyphs: Glyphs::plain(),
            size: Size::default(),
            verbose: false,
        }
    }
}

fn quiet_output() -> Output {
    Output {
        mode: Mode::Quiet,
        theme: Theme::plain(),
        glyphs: Glyphs::plain(),
        size: Size::default(),
        verbose: false,
    }
}

#[cfg(test)]
mod tests {
    use tui::live::spinner::Spinner;
    use tui::live::steps::Steps;

    use super::*;

    #[test]
    fn spinner_renders_updates_and_success() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(60, 10));
        let spinner = Spinner::start(screen, "working", make_output(true)).unwrap();

        // ACT
        spinner.update("still working");
        spinner.success("done").unwrap();
        let output = collect(&rx);

        // ASSERT
        assert!(output.contains("still working"), "output: {output}");
        assert!(output.contains("done"), "output: {output}");
        assert!(output.contains('\u{2713}'), "output: {output}");
    }

    #[test]
    fn spinner_renders_failure() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(60, 10));
        let spinner = Spinner::start(screen, "working", make_output(true)).unwrap();

        // ACT
        spinner.fail("broken").unwrap();
        let output = collect(&rx);

        // ASSERT
        assert!(output.contains("broken"), "output: {output}");
        assert!(output.contains('\u{2717}'), "output: {output}");
    }

    #[test]
    fn spinner_plain_output_ignores_later_updates() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(60, 10));
        let spinner = Spinner::start(screen, "waiting", make_output(false)).unwrap();

        // ACT
        spinner.update("ignored");
        spinner.success("ready").unwrap();
        let output = collect(&rx);

        // ASSERT
        assert!(output.contains("waiting"), "output: {output}");
        assert!(output.contains("ready"), "output: {output}");
        assert!(!output.contains("ignored"), "output: {output}");
    }

    #[test]
    fn steps_render_ordered_phases() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(80, 24));
        let steps = Steps::new(screen, make_output(true)).unwrap();

        // ACT
        steps.start("first");
        steps.start("second");
        steps.start_progress("download", 10);
        steps.progress(5);
        steps.set_label("downloading");
        steps.complete("downloaded");
        steps.start("third");
        steps.fail("broken");
        steps.finish().unwrap();
        let output = collect(&rx);

        // ASSERT
        assert!(output.contains("first"), "output: {output}");
        assert!(output.contains("second"), "output: {output}");
        assert!(output.contains("downloading"), "output: {output}");
        assert!(output.contains("50%"), "output: {output}");
        assert!(output.contains("downloaded"), "output: {output}");
        assert!(output.contains("third"), "output: {output}");
        assert!(output.contains("broken"), "output: {output}");
        assert!(output.contains('\u{2713}'), "output: {output}");
        assert!(output.contains('\u{2717}'), "output: {output}");
    }

    #[test]
    fn steps_plain_output_prints_only_phases() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(80, 24));
        let steps = Steps::new(screen, make_output(false)).unwrap();

        // ACT
        steps.start("first");
        steps.set_label("ignored");
        steps.progress(5);
        steps.complete("done");
        steps.fail("broken");
        steps.finish().unwrap();
        let output = collect(&rx);

        // ASSERT
        assert_eq!(output.lines().count(), 3, "output: {output}");
        assert!(output.contains("first"), "output: {output}");
        assert!(output.contains("done"), "output: {output}");
        assert!(output.contains("broken"), "output: {output}");
        assert!(!output.contains("ignored"), "output: {output}");
    }

    #[test]
    fn steps_render_item_counts_as_items() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(80, 24));
        let steps = Steps::new(screen, make_output(true)).unwrap();

        // ACT
        steps.start_items("download", 7);
        steps.progress(5);
        steps.complete("downloaded");
        steps.finish().unwrap();
        let output = collect(&rx);

        // ASSERT
        assert!(output.contains("5/7"), "output: {output}");
        assert!(!output.contains("5 B / 7 B"), "output: {output}");
    }

    #[test]
    fn steps_render_byte_counts_as_bytes() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(80, 24));
        let steps = Steps::new(screen, make_output(true)).unwrap();

        // ACT
        steps.start_bytes("download", 2048);
        steps.progress(1024);
        steps.complete("downloaded");
        steps.finish().unwrap();
        let output = collect(&rx);

        // ASSERT
        assert!(output.contains("1 KiB / 2 KiB"), "output: {output}");
    }

    #[test]
    fn notes_are_frozen_above_the_active_step() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(80, 24));
        let steps = Steps::new(screen, make_output(true)).unwrap();

        // ACT
        steps.start("work");
        steps.note("layer a");
        steps.complete("done");
        steps.finish().unwrap();
        let output = collect(&rx);

        // ASSERT
        let note = output.find("layer a").expect("note is rendered");
        let done = output.find("done").expect("completion is rendered");
        assert!(note < done, "output: {output}");
        assert!(output.contains('\u{b7}'), "output: {output}");
    }

    #[test]
    fn quiet_steps_suppress_notes_and_progress_but_keep_failures() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(80, 24));
        let steps = Steps::new(screen, quiet_output()).unwrap();

        // ACT
        steps.start("work");
        steps.note("hidden note");
        steps.progress(1);
        steps.fail("broken");
        steps.finish().unwrap();
        let output = collect(&rx);

        // ASSERT
        assert!(!output.contains("work"), "output: {output}");
        assert!(!output.contains("hidden note"), "output: {output}");
        assert!(output.contains("broken"), "output: {output}");
    }

    #[test]
    fn dropping_steps_freezes_the_active_step() {
        // ARRANGE
        let (screen, rx) = Recorder::new(Size::new(80, 24));
        let steps = Steps::new(screen, make_output(true)).unwrap();

        // ACT
        steps.start("orphan");
        drop(steps);
        let output = collect(&rx);

        // ASSERT
        assert!(output.contains("orphan"), "output: {output}");
        assert!(output.contains('\u{2713}'), "output: {output}");
    }
}
