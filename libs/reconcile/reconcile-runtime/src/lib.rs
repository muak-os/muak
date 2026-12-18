//! Generic watcher, controller, and executor loops for extensions.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod clock;
pub mod controller;
pub mod discovery;
pub mod executor;
pub mod failure;
pub mod feed;
mod scheduler;
pub mod transport;
pub mod wire;
