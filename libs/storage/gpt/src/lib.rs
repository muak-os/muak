//! No std, safe, sans-io, allocation-free GPT partition table codec.
//!
//! Parsing and encoding work over caller-provided buffers. The `std` feature
//! adds the streaming helpers in the `io` module and the header codec they use.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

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
