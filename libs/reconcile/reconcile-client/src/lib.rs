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

/// Default Unix socket path serving the reconcile API.
pub const DEFAULT_SOCKET_PATH: &str = reconcile_api_unix::DEFAULT_SOCKET_PATH;

/// Environment variable overriding the reconcile API Unix socket path.
pub const SOCKET_ENV: &str = reconcile_api_unix::SOCKET_ENV;

/// Public alias for the client error type.
pub type ClientError = failure::ClientError;
