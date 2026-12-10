//! No std, safe, sans-io, allocation-free GPT partition table codec.
//!
//! The sans-io core builds and queries partition entries over caller-provided
//! buffers and writes a complete GPT with only [`core::io::Write`]. The `alloc`
//! feature adds the streaming `read` helper because the `Read` trait lives in
//! `alloc`. The `std` feature only affects dependency features (crc32fast's
//! runtime CPU detection and thiserror's std support).
//!
//! Requires a nightly toolchain: the I/O traits come from the unstable
//! `core::io`/`alloc::io` modules.

#![no_std]
#![cfg_attr(feature = "alloc", feature(alloc_io))]
#![feature(core_io)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod error;
pub mod io;
pub mod layout;
pub mod name;
pub mod partition;
pub mod plan;
pub mod protective;
pub mod table;

mod header;
