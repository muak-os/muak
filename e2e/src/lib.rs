//! End-to-end test harness for Muak.

#![expect(
    clippy::print_stderr,
    reason = "the panic-time Drop that dumps the VM serial log cannot return an error"
)]
#![warn(missing_docs)]

pub mod artifacts;
pub mod cli;
pub mod port;
pub mod vm;
