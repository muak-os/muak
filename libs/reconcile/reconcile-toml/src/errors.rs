//! Errors returned by the TOML codec.

use core::fmt;

use reconcile_core::key::{Kind, Name};

/// Failure returned while parsing resource documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    /// The same kind and name were supplied more than once.
    Duplicate {
        /// Kind of the duplicated document.
        kind: Kind,
        /// Name of the duplicated document.
        name: Name,
    },
    /// A document field is missing or invalid.
    Invalid {
        /// Identity of the document the failure belongs to.
        document: String,
        /// Field the failure points at.
        field: String,
        /// Human readable reason for the failure.
        reason: String,
    },
    /// The document set has no `api_version`.
    MissingApiVersion,
    /// A required document field is missing.
    MissingField {
        /// Name of the document the field is missing from.
        document: String,
        /// Name of the missing field.
        field: &'static str,
    },
    /// No decoder is registered for the resource spec type.
    NoDecoder {
        /// Kind of the resource without a decoder.
        kind: Kind,
    },
    /// The TOML source could not be parsed.
    Parse {
        /// Parser message including line and column.
        message: String,
    },
    /// A top-level table does not match any registered kind.
    UnknownTable {
        /// Table name that was not found.
        table: String,
    },
    /// A table was written against an unregistered API version.
    UnknownVersion {
        /// Table name that was written.
        table: String,
        /// API version the table declared.
        api_version: String,
    },
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Duplicate { kind, name } => write!(f, "duplicate {kind} {name}"),
            Self::Invalid {
                ref document,
                ref field,
                ref reason,
            } => write!(f, "{document}: {field}: {reason}"),
            Self::MissingApiVersion => f.write_str("missing api_version"),
            Self::MissingField {
                ref document,
                field,
            } => {
                write!(f, "{document}: missing field {field}")
            }
            Self::NoDecoder { kind } => write!(f, "no decoder for {kind}"),
            Self::Parse { ref message } => write!(f, "parse error: {message}"),
            Self::UnknownTable { ref table } => write!(f, "unknown table {table}"),
            Self::UnknownVersion {
                ref table,
                ref api_version,
            } => {
                write!(f, "{table}: unknown api version {api_version}")
            }
        }
    }
}

impl core::error::Error for CodecError {}
