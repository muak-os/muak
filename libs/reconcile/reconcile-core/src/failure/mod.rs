//! Validation, schema, definition, registry and name failure types.

mod render;

use alloc::string::String;
use alloc::vec::Vec;

use crate::text::{FieldPath, Reason};

/// One validation failure with its field path and deterministic reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    /// Field the failure points at.
    pub field: FieldPath,
    /// Short reason code.
    pub reason: Reason,
}

impl ValidationError {
    /// Builds a validation error from its parts.
    #[must_use = "the error must be returned to the caller"]
    pub const fn new(field: FieldPath, reason: Reason) -> Self {
        Self { field, reason }
    }
}

/// Every validation failure reported in one pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationErrors {
    /// Recorded failures in deterministic report order.
    pub errors: Vec<ValidationError>,
}

impl ValidationErrors {
    /// Builds an empty failure collection.
    #[must_use = "the collection must be populated or checked"]
    pub const fn new() -> Self {
        Self { errors: Vec::new() }
    }

    /// Appends a failure to the collection.
    pub fn push(&mut self, error: ValidationError) {
        self.errors.push(error);
    }

    /// Appends a failure built from a field path and reason.
    pub fn push_error(&mut self, field: FieldPath, reason: Reason) {
        self.push(ValidationError::new(field, reason));
    }

    /// Returns whether no failure has been recorded.
    #[must_use = "callers need to know whether validation failed"]
    pub const fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// Returns the number of recorded failures.
    #[must_use = "callers need the failure count"]
    pub const fn len(&self) -> usize {
        self.errors.len()
    }

    /// Iterates over recorded failures in report order.
    pub fn iter(&self) -> impl Iterator<Item = &ValidationError> {
        self.errors.iter()
    }

    /// Returns `Ok(())` when empty and `Err(self)` otherwise.
    ///
    /// # Errors
    ///
    /// Returns the collection when it holds at least one failure.
    pub fn finish(self) -> Result<(), Self> {
        if self.is_empty() { Ok(()) } else { Err(self) }
    }
}

/// Failure encountered while parsing a schema document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaError {
    /// Path of the offending schema keyword relative to the schema root.
    pub path: String,
    /// Human readable failure description.
    pub message: String,
}

impl SchemaError {
    /// Builds a schema error from its path and message.
    #[must_use = "the error must be returned to the caller"]
    pub fn new<P: Into<String>, M: Into<String>>(path: P, message: M) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// Failure encountered while parsing or validating a definition document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionError {
    /// Document or definition entry context.
    pub context: String,
    /// Field path inside the document or entry.
    pub field: String,
    /// Human readable failure description.
    pub message: String,
}

impl DefinitionError {
    /// Builds a definition error from context, field path and message.
    #[must_use = "the error must be returned to the caller"]
    pub fn new<C: Into<String>, F: Into<String>, M: Into<String>>(
        context: C,
        field: F,
        message: M,
    ) -> Self {
        Self {
            context: context.into(),
            field: field.into(),
            message: message.into(),
        }
    }
}

/// Conflict discovered while building a registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// Two definitions share an API version and kind.
    DuplicateApiVersionKind {
        /// Shared API version.
        api_version: String,
        /// Shared kind.
        kind: String,
        /// First definition identity.
        first: String,
        /// Second definition identity.
        second: String,
    },
    /// Two definitions share a kind across API versions.
    DuplicateKind {
        /// Shared kind.
        kind: String,
        /// First definition identity.
        first: String,
        /// Second definition identity.
        second: String,
    },
    /// Two aliases collide inside one API version.
    AliasConflict {
        /// API version of the colliding aliases.
        api_version: String,
        /// Colliding alias.
        alias: String,
        /// First definition identity.
        first: String,
        /// Second definition identity.
        second: String,
    },
}

/// Failure of the base resource name rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    /// The name is empty.
    Empty,
    /// The name is longer than the base limit in UTF-8 bytes.
    TooLong,
}

/// Failure encountered while parsing a print column path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintPathError {
    /// Offending path text.
    pub path: String,
    /// Human readable failure description.
    pub message: String,
}

impl PrintPathError {
    /// Builds a print path error from the path and message.
    #[must_use = "the error must be returned to the caller"]
    pub fn new<P: Into<String>, M: Into<String>>(path: P, message: M) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_errors_push_and_finish() {
        // ARRANGE
        let mut errors = ValidationErrors::new();
        let error = ValidationError::new(FieldPath::new("spec"), Reason::new("missing field"));

        // ACT
        errors.push(error.clone());
        let rendered = alloc::format!("{errors}");
        let finished = errors.finish();

        // ASSERT
        assert_eq!(rendered, "spec: missing field");
        assert!(finished.is_err());
        assert_eq!(ValidationErrors::from(error).len(), 1);
        assert_eq!(ValidationErrors::from(Vec::new()).len(), 0);
        ValidationErrors::new().finish().unwrap();
    }

    #[test]
    fn failure_types_render_context() {
        // ARRANGE
        let schema = SchemaError::new("properties.mtu.type", "unsupported");
        let definition = DefinitionError::new("definition[0]", "kind", "missing field");
        let path = PrintPathError::new("bad[", "unclosed selector");
        let name = NameError::Empty;

        // ACT
        let rendered = alloc::format!("{schema} | {definition} | {path} | {name}");

        // ASSERT
        assert_eq!(
            rendered,
            "properties.mtu.type: unsupported | definition[0]: kind: missing field | bad[: unclosed selector | name is empty"
        );
        assert_eq!(alloc::format!("{}", NameError::TooLong), "name is too long");
        assert_eq!(alloc::format!("{}", SchemaError::new("", "plain")), "plain");
        assert_eq!(
            alloc::format!("{}", DefinitionError::new("context", "", "plain")),
            "context: plain"
        );
        assert_eq!(
            alloc::format!(
                "{}",
                ValidationError::new(FieldPath::new(""), Reason::new("reason"))
            ),
            "reason"
        );
        assert_eq!(alloc::format!("{}", ValidationErrors::default()), "");
        let collected: ValidationErrors = [
            ValidationError::new(FieldPath::new("a"), Reason::new("b")),
            ValidationError::new(FieldPath::new("c"), Reason::new("d")),
        ]
        .into_iter()
        .collect();
        assert_eq!(alloc::format!("{collected}"), "a: b, c: d");
    }

    #[test]
    fn registry_errors_name_both_definitions() {
        // ARRANGE
        let error = RegistryError::AliasConflict {
            api_version: String::from("a/v1"),
            alias: String::from("links"),
            first: String::from("definition[0] a/v1/A"),
            second: String::from("definition[1] a/v1/B"),
        };
        let duplicate_kind = RegistryError::DuplicateKind {
            kind: String::from("Link"),
            first: String::from("first"),
            second: String::from("second"),
        };
        let duplicate_pair = RegistryError::DuplicateApiVersionKind {
            api_version: String::from("a/v1"),
            kind: String::from("Link"),
            first: String::from("first"),
            second: String::from("second"),
        };

        // ACT
        let rendered = alloc::format!("{error}");
        let kind_rendered = alloc::format!("{duplicate_kind}");
        let pair_rendered = alloc::format!("{duplicate_pair}");

        // ASSERT
        assert!(rendered.contains("definition[0] a/v1/A"));
        assert!(rendered.contains("definition[1] a/v1/B"));
        assert!(rendered.contains("links"));
        assert!(kind_rendered.contains("Link"));
        assert!(pair_rendered.contains("a/v1/Link"));
    }
}
