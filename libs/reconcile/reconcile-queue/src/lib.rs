//! Per controller work queue with rate limiting and backoff.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod backoff;
pub mod errors;
pub mod jobs;
mod state;
pub mod throttle;
pub mod ticket;
