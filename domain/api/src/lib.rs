//! Transport-neutral API contract for Muak.

#![warn(missing_docs)]

pub mod auth;
pub mod endpoint;
pub mod error;
pub mod log;
pub mod provision;
pub mod route;
pub mod security;
pub mod service;
pub mod version;
pub mod vm;

/// Machine-readable API error code.
pub type Code = error::Code;
