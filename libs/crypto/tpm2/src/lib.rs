//! No std, safe, sans-io, allocation-free TPM2 core for PCR-sealed blobs, with an optional Linux transport behind the `linux` feature, enabled by default.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(test)]
extern crate alloc;
#[cfg(any(feature = "linux", test))]
extern crate std;

#[cfg(all(feature = "linux", not(target_os = "linux")))]
compile_error!("the `linux` tpm2 feature requires a Linux target");

mod auth;
pub mod blob;
mod buffer;
mod commands;
pub mod error;
mod handles;
pub mod operations;
pub mod pcr;
mod response;
mod tags;
pub mod transport;

#[cfg(all(feature = "linux", target_os = "linux"))]
pub mod linux;

/// A TPM2 transport whose Storage Root Key has been verified present.
pub type Prepared<'a> = operations::Prepared<'a>;
