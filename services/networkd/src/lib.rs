//! Network daemon library.

#![expect(
    clippy::print_stdout,
    reason = "service output is captured per service by PID 1; the logging facade is pending"
)]

pub mod config;
pub mod dns;
#[cfg(feature = "link-resource")]
pub mod link;
mod logging;
pub mod service;
