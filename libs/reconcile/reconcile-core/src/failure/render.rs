//! Display and conversion implementations for failure types.

use alloc::vec::Vec;
use core::fmt;

use super::{
    DefinitionError, NameError, PrintPathError, RegistryError, SchemaError, ValidationError,
    ValidationErrors,
};

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.field.as_str().is_empty() {
            f.write_str(self.reason.as_str())
        } else {
            write!(f, "{}: {}", self.field, self.reason)
        }
    }
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut separator = "";
        for error in &self.errors {
            f.write_str(separator)?;
            write!(f, "{error}")?;
            separator = ", ";
        }

        Ok(())
    }
}

impl core::error::Error for ValidationErrors {}

impl From<ValidationError> for ValidationErrors {
    fn from(error: ValidationError) -> Self {
        let mut errors = Self::new();
        errors.push(error);

        errors
    }
}

impl From<Vec<ValidationError>> for ValidationErrors {
    fn from(errors: Vec<ValidationError>) -> Self {
        Self { errors }
    }
}

impl FromIterator<ValidationError> for ValidationErrors {
    fn from_iter<T: IntoIterator<Item = ValidationError>>(iter: T) -> Self {
        Self {
            errors: iter.into_iter().collect(),
        }
    }
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

impl core::error::Error for SchemaError {}

impl fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.field.is_empty() {
            write!(f, "{}: {}", self.context, self.message)
        } else {
            write!(f, "{}: {}: {}", self.context, self.field, self.message)
        }
    }
}

impl core::error::Error for DefinitionError {}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::DuplicateApiVersionKind {
                ref api_version,
                ref kind,
                ref first,
                ref second,
            } => write!(
                f,
                "duplicate definition {api_version}/{kind}: {first} conflicts with {second}"
            ),
            Self::DuplicateKind {
                ref kind,
                ref first,
                ref second,
            } => write!(f, "duplicate kind {kind}: {first} conflicts with {second}"),
            Self::AliasConflict {
                ref api_version,
                ref alias,
                ref first,
                ref second,
            } => write!(
                f,
                "alias {alias} collision in {api_version}: {first} conflicts with {second}"
            ),
        }
    }
}

impl core::error::Error for RegistryError {}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Empty => f.write_str("name is empty"),
            Self::TooLong => f.write_str("name is too long"),
        }
    }
}

impl core::error::Error for NameError {}

impl fmt::Display for PrintPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

impl core::error::Error for PrintPathError {}
