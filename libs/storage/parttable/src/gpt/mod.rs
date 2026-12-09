//! GPT partition table support.

pub mod error;
mod header;
// Gated so a future alloc-only GPT build can omit the streaming helpers.
#[cfg(feature = "std")]
pub mod io;
pub mod layout;
pub mod name;
pub mod partition;
pub mod plan;
pub mod protective;
pub mod table;
