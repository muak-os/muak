//! Transport-neutral API contract for Muak.
//!
//! This crate owns the JSON wire types, the error model, and the static
//! route and access metadata shared by the HTTP/2 JSON API server and its
//! clients.

#![warn(missing_docs)]
#![expect(
    clippy::pub_use,
    reason = "the API contract requires re-exporting Code and Error at the crate root"
)]

pub mod auth;
pub mod error;
pub mod log;
pub mod provision;
pub mod route;
pub mod security;
pub mod service;
pub mod version;
pub mod vm;

pub use error::{Code, Error};
