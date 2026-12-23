//! Pure OCI image data model: references, manifests, digests, and media types.

#![warn(missing_docs)]

extern crate alloc;

pub mod arch;
pub mod digest;
pub mod error;
pub mod manifest;
pub mod media;
pub mod model;
pub mod reference;
