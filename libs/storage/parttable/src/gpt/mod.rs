//! GPT partition table support.

pub mod error;
// The header codec is only used by the streaming I/O helpers.
#[cfg(feature = "std")]
mod header;
#[cfg(feature = "std")]
pub mod io;
pub mod layout;
pub mod name;
pub mod partition;
pub mod plan;
pub mod protective;
pub mod table;
