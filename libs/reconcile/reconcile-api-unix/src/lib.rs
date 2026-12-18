//! HTTP/2 Unix socket server and client for the reconcile API.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod client;

/// Default Unix socket path serving the reconcile API.
pub const DEFAULT_SOCKET_PATH: &str = "/run/reconcile/reconciled.sock";

/// Environment variable overriding the reconcile API Unix socket path.
pub const SOCKET_ENV: &str = "MUAK_RECONCILE_SOCKET";
