//! Codegen failure implementation and schema location context.

use core::fmt;
use std::path::Path;

pub(crate) use crate::CodegenError;

/// Schema location within one definition section.
#[derive(Clone, Copy)]
pub(crate) struct Location<'a> {
    /// Definition schema field name such as `spec_schema`.
    pub(crate) section: &'a str,
    /// Relative path within the schema.
    pub(crate) path: &'a str,
}

impl CodegenError {
    /// Builds an error from a TOML codec failure.
    pub(crate) fn codec(error: reconcile_toml::failure::CodecError) -> Self {
        Self {
            file: None,
            kind: None,
            field: error.context,
            path: String::new(),
            message: error.message,
        }
    }

    /// Builds an error from a definition document failure.
    pub(crate) fn definition(error: reconcile_core::failure::DefinitionError) -> Self {
        Self {
            file: None,
            kind: None,
            field: error.context,
            path: error.field,
            message: error.message,
        }
    }

    /// Builds an error for an unsupported schema construct.
    pub(crate) fn unsupported<M: Into<String>>(
        kind: &str,
        location: &Location<'_>,
        message: M,
    ) -> Self {
        Self {
            file: None,
            kind: Some(kind.to_owned()),
            field: location.section.to_owned(),
            path: location.path.to_owned(),
            message: message.into(),
        }
    }

    /// Builds an error for a document shape failure.
    pub(crate) fn document<M: Into<String>>(message: M) -> Self {
        Self {
            file: None,
            kind: None,
            field: String::from("document"),
            path: String::new(),
            message: message.into(),
        }
    }

    /// Builds an error for an unknown or ambiguous selector.
    pub(crate) fn selector<M: Into<String>>(selector: &str, message: M) -> Self {
        Self {
            file: None,
            kind: None,
            field: String::from("selector"),
            path: selector.to_owned(),
            message: message.into(),
        }
    }

    /// Builds an error for a failed file read.
    pub(crate) fn io(path: &Path, error: &std::io::Error) -> Self {
        Self {
            file: Some(path.display().to_string()),
            kind: None,
            field: String::new(),
            path: String::new(),
            message: format!("failed to read definition file: {error}"),
        }
    }

    /// Attaches a source file path when none is present.
    #[must_use = "the error must be returned"]
    pub(crate) fn with_file(mut self, path: &Path) -> Self {
        if self.file.is_none() {
            self.file = Some(path.display().to_string());
        }

        self
    }
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut prefixes = 0_usize;
        if let Some(file) = self.file.as_deref() {
            write_prefix(f, file, &mut prefixes)?;
        }
        if let Some(kind) = self.kind.as_deref() {
            write_prefix(f, kind, &mut prefixes)?;
        }
        write_prefix(f, &self.field, &mut prefixes)?;
        write_prefix(f, &self.path, &mut prefixes)?;
        if prefixes > 0 {
            f.write_str(": ")?;
        }
        f.write_str(&self.message)
    }
}

impl core::error::Error for CodegenError {}

fn write_prefix(
    formatter: &mut fmt::Formatter<'_>,
    value: &str,
    prefixes: &mut usize,
) -> fmt::Result {
    if value.is_empty() {
        return Ok(());
    }
    if *prefixes > 0 {
        formatter.write_str(": ")?;
    }
    formatter.write_str(value)?;
    *prefixes = prefixes.saturating_add(1);

    Ok(())
}
