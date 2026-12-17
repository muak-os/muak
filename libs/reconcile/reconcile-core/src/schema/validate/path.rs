//! Stack-only validation path rendering for error reporting.

use alloc::string::String;
use core::fmt::Write as _;

use crate::failure::ValidationErrors;
use crate::text::{FieldPath, Reason};

pub(super) enum Segment<'a> {
    Key(&'a str),
    Index(usize),
}

pub(super) struct Path<'a> {
    parent: Option<&'a Path<'a>>,
    segment: Option<Segment<'a>>,
}

impl Path<'_> {
    pub(super) const fn root() -> Self {
        Self {
            parent: None,
            segment: None,
        }
    }

    pub(super) const fn child<'b>(&'b self, segment: Segment<'b>) -> Path<'b> {
        Path {
            parent: Some(self),
            segment: Some(segment),
        }
    }

    fn render(&self) -> String {
        let mut output = String::new();
        self.render_into(&mut output);

        output
    }

    fn render_into(&self, output: &mut String) {
        if let Some(parent) = self.parent {
            parent.render_into(output);
        }

        match self.segment {
            None => {}
            Some(Segment::Key(key)) => push_key(output, key),
            Some(Segment::Index(index)) => push_index(output, index),
        }
    }
}

pub(super) fn push_error(
    path: &Path<'_>,
    root_field: &'static str,
    reason: &'static str,
    errors: &mut ValidationErrors,
) {
    let field = if path.segment.is_none() {
        FieldPath::new(root_field)
    } else {
        FieldPath::owned(path.render())
    };

    errors.push_error(field, Reason::new(reason));
}

fn push_key(output: &mut String, key: &str) {
    if !output.is_empty() {
        output.push('.');
    }

    output.push_str(key);
}

fn push_index(output: &mut String, index: usize) {
    output.push('[');
    if write!(output, "{index}").is_err() {
        return;
    }

    output.push(']');
}
