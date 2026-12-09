//! Shared MBR and GPT partition table helpers.
//!
//! The crate builds `no_std` when the `std` feature is off. GPT support still
//! requires `std` (and alloc) until its allocation removal lands, so `gpt`
//! implies `std`. The streaming I/O helpers require `mbr` or `gpt` and the
//! `std` feature.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "gpt")]
extern crate alloc;

#[cfg(feature = "gpt")]
pub mod gpt;
#[cfg(feature = "mbr")]
pub mod mbr;
