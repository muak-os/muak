//! Raw and typed Unix-socket client for the reconcile API.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod error;
pub mod events;
pub mod raw;
pub mod transport;
