//! No std, sans-io supervisor state machine for granola services.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod dependency;
pub mod error;
pub mod log;
pub mod notify;
pub mod observation;
pub mod recovery;
pub mod restart;
pub mod runtime;
pub mod service;
pub mod status;
pub mod supervisor;
pub mod time;
