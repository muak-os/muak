//! Typed Unix-socket client and wire vocabulary for the reconcile API.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod catalog;
mod envelope;
pub mod failure;
mod path;
pub mod transport;
pub mod wire;

/// Public alias for the client error type.
pub type ClientError = failure::ClientError;
