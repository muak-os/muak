//! No std, safe, sans-io, allocation-free GPT partition table codec.
//!
//! The sans-io core builds and queries partition entries over caller-provided
//! buffers. The `std` feature adds the streaming helpers in the `io` module, the
//! GPT header codec they use, and the std-backed `Io` error variant.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "std")]
extern crate std;

pub mod error;
// The header codec is only used by the streaming I/O helpers.
#[cfg(feature = "std")]
mod header;
#[cfg(feature = "std")]
pub mod io;
pub mod layout;
pub mod name;
pub mod partition;
pub mod plan;
pub mod protective;
pub mod table;
