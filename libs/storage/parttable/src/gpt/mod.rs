//! GPT partition table support.

mod header;
// Gated so an alloc-only GPT build can omit the streaming helpers.
#[cfg(feature = "std")]
pub mod io;
pub mod layout;
pub mod partition;
pub mod plan;
pub mod protective;
pub mod table;
