//! Error types for TOML conversion, file formats, and snapshot persistence.

use core::fmt;
use std::path::Path;

use reconcile_core::failure::{ValidationError, ValidationErrors};
use reconcile_core::text::{FieldPath, Reason};

/// Failure converting values to or from TOML or validating snapshot structures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError {
    /// Value path or file context; empty for document-root failures.
    pub context: String,
    /// Human readable failure description.
    pub message: String,
}

impl CodecError {
    /// Builds a codec error from its context and message.
    #[must_use = "the error must be returned to the caller"]
    pub fn new<C: Into<String>, M: Into<String>>(context: C, message: M) -> Self {
        Self {
            context: context.into(),
            message: message.into(),
        }
    }

    /// Builds a codec error pointing at a value path.
    #[must_use = "the error must be returned to the caller"]
    pub fn at<M: Into<String>>(path: &str, message: M) -> Self {
        Self::new(String::from(path), message)
    }

    /// Prefixes the error context with a file path.
    pub(crate) fn in_file(self, path: &Path) -> Self {
        let prefix = path.display().to_string();
        let context = if self.context.is_empty() {
            prefix
        } else {
            format!("{prefix}: {}", self.context)
        };

        Self {
            context,
            message: self.message,
        }
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.context.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.context, self.message)
        }
    }
}

impl core::error::Error for CodecError {}

/// Failure parsing a resource instance TOML file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceFileError {
    /// Malformed TOML or invalid document shape mapped to a bad request.
    BadRequest(CodecError),
    /// Invalid resource request with optional document identity and validation failures.
    Invalid {
        /// Resource document identity formatted as `"{kind} {name}"` when known.
        document: Option<String>,
        /// Validation failures mapped from reconcile core.
        errors: ValidationErrors,
    },
}

impl ResourceFileError {
    /// Builds an invalid failure from one field path and reason.
    #[must_use = "the error must be returned to the caller"]
    pub(crate) fn invalid(document: Option<String>, field: &'static str, reason: Reason) -> Self {
        let error = ValidationError::new(FieldPath::new(field), reason);

        Self::Invalid {
            document,
            errors: ValidationErrors::from(error),
        }
    }
}

impl From<CodecError> for ResourceFileError {
    fn from(error: CodecError) -> Self {
        Self::BadRequest(error)
    }
}

impl fmt::Display for ResourceFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::BadRequest(ref error) => write!(f, "{error}"),
            Self::Invalid {
                ref document,
                ref errors,
            } => match *document {
                Some(ref document) => write!(f, "{document}: {errors}"),
                None => write!(f, "{errors}"),
            },
        }
    }
}

impl core::error::Error for ResourceFileError {}

/// Failure parsing or validating a definition or extension metadata file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileError {
    /// File and entry context.
    pub context: String,
    /// Field path inside the parsed document.
    pub field: String,
    /// Human readable failure description.
    pub message: String,
}

impl FileError {
    /// Builds a file error from its context, field path, and message.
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

    /// Wraps a codec error with a file context.
    pub(crate) fn from_codec(context: &str, error: CodecError) -> Self {
        Self::new(context, error.context, error.message)
    }
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.field.is_empty() {
            write!(f, "{}: {}", self.context, self.message)
        } else {
            write!(f, "{}: {}: {}", self.context, self.field, self.message)
        }
    }
}

impl core::error::Error for FileError {}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use reconcile_core::failure::ValidationErrors;
    use reconcile_core::text::{FieldPath, Reason};

    use super::{CodecError, FileError, ResourceFileError};

    #[test]
    fn codec_error_renders_context_and_file_prefix() {
        // ARRANGE
        let plain = CodecError::at("", "root failure");
        let field = CodecError::at("spec.mtu", "out of range");
        let file = field
            .clone()
            .in_file(Path::new("/run/state/resources.toml"));

        // ACT
        let plain_rendered = format!("{plain}");
        let field_rendered = format!("{field}");
        let file_rendered = format!("{file}");

        // ASSERT
        assert_eq!(plain_rendered, "root failure");
        assert_eq!(field_rendered, "spec.mtu: out of range");
        assert_eq!(
            file_rendered,
            "/run/state/resources.toml: spec.mtu: out of range"
        );
        assert_eq!(file.message, "out of range");
        assert!(format!("{file:?}").contains("resources.toml"));
    }

    #[test]
    fn file_error_renders_field_and_wraps_codec_errors() {
        // ARRANGE
        let without_field = FileError::new("definition.toml", "", "malformed");
        let with_field = FileError::new("extension.toml", "name", "missing field");
        let from_codec =
            FileError::from_codec("snapshot.toml", CodecError::at("resource[0]", "bad"));

        // ACT
        let plain = format!("{without_field}");
        let field = format!("{with_field}");
        let wrapped = format!("{from_codec}");

        // ASSERT
        assert_eq!(plain, "definition.toml: malformed");
        assert_eq!(field, "extension.toml: name: missing field");
        assert_eq!(wrapped, "snapshot.toml: resource[0]: bad");
    }

    #[test]
    fn resource_file_error_displays_bad_request_and_invalid_failures() {
        // ARRANGE
        let bad_request: ResourceFileError = CodecError::at("links", "expected table").into();
        let with_document = ResourceFileError::invalid(
            Some(String::from("Link one")),
            "name",
            Reason::new("Duplicate"),
        );
        let without_document = ResourceFileError::invalid(None, "kind", Reason::new("UnknownKind"));
        let mut multiple = ValidationErrors::new();
        multiple.push_error(FieldPath::new("name"), Reason::new("first"));
        multiple.push_error(FieldPath::new("name"), Reason::new("second"));
        let multi = ResourceFileError::Invalid {
            document: None,
            errors: multiple,
        };

        // ACT
        let bad_rendered = format!("{bad_request}");
        let document_rendered = format!("{with_document}");
        let kind_rendered = format!("{without_document}");
        let multi_rendered = format!("{multi}");

        // ASSERT
        assert_eq!(bad_rendered, "links: expected table");
        assert_eq!(document_rendered, "Link one: name: Duplicate");
        assert_eq!(kind_rendered, "kind: UnknownKind");
        assert_eq!(multi_rendered, "name: first, name: second");
    }
}
