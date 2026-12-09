//! Shared MBR and GPT partition table helpers.
//!
//! The crate is `no_std` and allocation-free. The `mbr` and `gpt` features are
//! sans-io codecs over caller-provided buffers; GPT parsing and encoding stay
//! allocation-free by borrowing the caller's partition entries array. The
//! streaming helpers (`mbr::read`/`mbr::write` and `gpt::io`) additionally
//! require the `std` feature.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "gpt")]
pub mod gpt;
#[cfg(feature = "mbr")]
pub mod mbr;
