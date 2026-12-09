//! Shared GPT partition table helpers.
//!
//! The crate is `no_std` and allocation-free. The `gpt` feature is a sans-io
//! codec over caller-provided buffers; GPT parsing and encoding stay
//! allocation-free by borrowing the caller's partition entries array. The
//! streaming helpers (`gpt::io`) additionally require the `std` feature.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "gpt")]
pub mod gpt;
