//! Resource API wire format, JSON codecs and synchronous service for reconcile resources.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod api;
pub mod codec;
pub mod errors;
mod request;
pub mod transport;
pub mod wire;
