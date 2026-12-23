//! No std, safe, sans-io, allocation-free GPT partition table codec.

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
mod units;
