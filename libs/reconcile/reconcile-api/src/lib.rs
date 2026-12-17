//! Resource API wire format, JSON codecs and synchronous service for reconcile resources.
//!
//! The crate defines the JSON wire contract for the catalog, resources, columns, write
//! results, watch events and errors, the per-kind [`codec::KindJson`] seam, and the
//! synchronous [`api::Api`] service that the HTTP/2 Unix-socket transport wraps.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod api;
pub mod codec;
pub mod errors;
mod request;
pub mod transport;
pub mod wire;
